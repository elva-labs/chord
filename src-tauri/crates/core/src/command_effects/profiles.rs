use super::*;
// GNU Make can chain its built-in suffix rules to regenerate an input.
fn makefile_source(entry: &fs::DirEntry, platform: Platform) -> bool {
    let name = entry.file_name();
    let file = name.to_string_lossy();
    const SUFFIXES: &[&str] = &[
        "out", "a", "ln", "o", "c", "cc", "C", "cpp", "cxx", "p", "f", "F", "m", "r", "y", "l",
        "ym", "yl", "lm", "s", "S", "mod", "sym", "def", "h", "info", "dvi", "tex", "texinfo",
        "texi", "txinfo", "w", "ch", "web", "sh", "elc", "el",
    ];
    let folded;
    let file = if platform == Platform::Gnu {
        file.as_ref()
    } else {
        folded = file.to_ascii_lowercase();
        &folded
    };
    if matches!(file, "RCS" | "SCCS") || platform != Platform::Gnu && matches!(file, "rcs" | "sccs")
    {
        return !entry.file_type().is_ok_and(|t| t.is_file());
    }
    if file.ends_with(",v") || file.starts_with("s.") {
        return true;
    }
    file.split_once('.').is_some_and(|(stem, suffix)| {
        (matches!(stem, "Makefile" | "makefile" | "GNUmakefile")
            || platform != Platform::Gnu && stem == "gnumakefile")
            && SUFFIXES.contains(&suffix)
    })
}
impl Scan<'_> {
    // macOS sort, grep and diff permute options. Other BSD utilities
    // consume every word after the first operand as another operand.
    pub(super) fn trailing_operand(&mut self, s: &State, name: &str, arg: &str) -> bool {
        if !arg.starts_with('-') || arg == "-" || matches!(name, "echo" | "printf" | "write") {
            return false;
        }
        if s.env.contains_key("POSIXLY_CORRECT") {
            self.opaque("option ordering depends on POSIXLY_CORRECT");
            return true;
        }
        self.host.platform == Platform::Bsd && !matches!(name, "sort" | "grep" | "diff")
    }

    pub(super) fn profile(&mut self, s: &State, name: &str, args: &[String], d: usize) {
        let ps = s.shell == Shell::PowerShell;
        let cmd = s.shell == Shell::Cmd;
        let name = match name {
            "get-content" | "gc" if ps => "cat",
            "set-content" | "add-content" | "out-file" | "new-item" if ps => "write",
            "copy-item" if ps => "cp",
            "move-item" if ps => "mv",
            "remove-item" if ps => "rm",
            "get-childitem" if ps => "ls",
            "dir" if cmd || ps => "ls",
            "del" | "erase" if cmd || ps => "rm",
            "type" if cmd || ps => "cat",
            "move" if cmd => "mv",
            "copy" if cmd => "cp",
            x => x,
        };
        let flags = match name {
            "du" if !ps
                && !cmd
                && self.host.platform != Platform::Windows
                && matches!(args, [flag, path] if flag == "-sh" && !path.starts_with('-') && s.cwd.join(path).is_dir()) =>
            {
                // Both GNU and BSD summarize metadata without following nested links.
                self.list_tree(s, &args[1], true);
                return;
            }
            "ls" => "laAh1dtSrR",
            "head" | "tail" => "qv",
            "wc" => "clmwL",
            "sort" => "nruf",
            "uniq" => "cdui",
            "diff" => "uqiws",
            "test" | "[" if !ps && !cmd => {
                let operands = if name == "[" {
                    args.strip_suffix(&["]".to_owned()]).unwrap_or_default()
                } else {
                    args
                };
                if let [op, file] = operands {
                    if matches!(op.as_str(), "-f" | "-d" | "-e") {
                        self.path(s, Read, file);
                        return;
                    }
                }
                self.opaque("unsupported file test");
                return;
            }
            "cut" => {
                let mut it = args.iter();
                let mut file_seen = false;
                while let Some(a) = it.next() {
                    if file_seen && self.trailing_operand(s, name, a) {
                        self.path(s, Read, a);
                    } else if let Some(range) = a
                        .strip_prefix("-c")
                        .or_else(|| a.strip_prefix("-f"))
                        .or_else(|| a.strip_prefix("-b"))
                    {
                        let range = if range.is_empty() {
                            it.next().map(String::as_str).unwrap_or_default()
                        } else {
                            range
                        };
                        if range.is_empty()
                            || !range
                                .bytes()
                                .all(|b| b.is_ascii_digit() || matches!(b, b',' | b'-'))
                        {
                            self.opaque("invalid cut range");
                        }
                    } else if a.starts_with('-') {
                        self.opaque("unsupported cut option");
                    } else {
                        file_seen = true;
                        self.path(s, Read, a);
                    }
                }
                return;
            }
            "pwd" if args.is_empty() => {
                self.path(s, List, ".");
                return;
            }
            "which"
                if !args.is_empty()
                    && args.iter().all(|v| {
                        !v.is_empty()
                            && !v.starts_with('-')
                            && v.bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                    }) =>
            {
                return
            }
            "jq" => {
                let mut it = args.iter().peekable();
                while it
                    .next_if(|v| matches!(v.as_str(), "-r" | "-c" | "-e" | "-M"))
                    .is_some()
                {}
                static FIELD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                    regex::Regex::new(
                        r"^\.(?:[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*)?$",
                    )
                    .unwrap()
                });
                if !it.next().is_some_and(|v| FIELD.is_match(v)) {
                    self.opaque("unsupported jq filter or option");
                }
                for file in it {
                    if file.starts_with('-') {
                        self.opaque("jq option");
                    } else {
                        self.path(s, Read, file);
                    }
                }
                return;
            }
            "grep" | "rg" | "ag" => {
                // In a byte locale grep's '?' can consume part of a UTF-8 character.
                if name == "grep"
                    && args.iter().enumerate().any(|(i, a)| {
                        let (flag, value) = a.split_once('=').map_or_else(
                            || (a.as_str(), args.get(i + 1).map(String::as_str)),
                            |(flag, value)| (flag, Some(value)),
                        );
                        matches!(flag, "--include" | "--exclude" | "--exclude-dir")
                            && value.is_some_and(|v| v.contains('?'))
                    })
                {
                    self.opaque("locale-dependent grep filter");
                }
                return self.search(s, name, args);
            }
            "cat" => "nbEsuvt",
            "mkdir" => "p",
            "date" if args.is_empty() => return,
            "touch" => "",
            "mv" => "finv",
            "rm" => "firRvd",
            "cp" => "finvRr",
            "echo" => "neE",
            "printf" | "write" => "",
            "find" => return self.find(s, args, d),
            "sed" => return self.sed(s, args, d),
            "cargo" | "make" => return self.build(s, name, args, d),
            "curl" | "wget" | "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" | "gh" => {
                self.effect(Network);
                if name == "gh" {
                    if matches!(args, [kind, action, ..] if kind == "pr" && action == "create") {
                        self.record_effect(Publish);
                    }
                    let read = match args {
                        [kind, action] => {
                            kind == "pr" && action == "checks" || kind == "run" && action == "view"
                        }
                        [kind, action, id, tail @ ..]
                            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) =>
                        {
                            kind == "pr" && action == "checks" && tail.is_empty()
                                || kind == "run"
                                    && action == "view"
                                    && (tail.is_empty()
                                        || matches!(tail,[flag] if flag=="--log-failed"))
                        }
                        _ => false,
                    };
                    let create = matches!(args, [kind, action, flag] if kind == "pr" && action == "create" && flag == "--fill");
                    if !read
                        && !matches!(args, [kind, action] if kind == "pr" && matches!(action.as_str(),"view"|"list"))
                        && !matches!(args,[kind,action,id] if matches!(kind.as_str(),"issue"|"pr") && action=="view" && !id.is_empty() && id.bytes().all(|b|b.is_ascii_digit()))
                        && !create
                    {
                        self.opaque("unverified GitHub operation");
                    } else if !self.verified(s, "git") || s.package_script {
                        self.opaque("unverified GitHub CLI git lookup");
                    } else if create {
                        self.git(s, &["status".into(), "--porcelain".into()], d + 1);
                        self.git(s, &["log".into()], d + 1);
                    } else {
                        self.github_metadata(s, d + 1);
                    }
                    return;
                }
                let mut it = args.iter();
                let mut urls = 0;
                let mut remote_name = false;
                let mut url = None;
                while let Some(x) = it.next() {
                    match (name, x.as_str()) {
                        ("curl", "-o" | "--output")
                        | ("wget", "-O" | "--output-document")
                        | (
                            "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm",
                            "-OutFile" | "-outfile",
                        ) => {
                            if let Some(p) = it.next() {
                                self.path(s, Write, p);
                            } else {
                                self.opaque("missing output")
                            }
                        }
                        ("curl", "-O" | "--remote-name") => remote_name = true,
                        ("curl", "-s" | "-L" | "-f" | "--silent" | "--fail" | "--location")
                        | ("wget", "-q")
                        | (
                            "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm",
                            "-Uri" | "-uri",
                        ) => {}
                        (_, v)
                            if !v.is_empty()
                                && !v.starts_with('-')
                                && !v.contains(['{', '}', '[', ']', '@'])
                                && (v.starts_with("https://")
                                    || v.starts_with("http://")
                                    || v.bytes().all(|b| {
                                        b.is_ascii_alphanumeric() || b".-".contains(&b)
                                    })) =>
                        {
                            url = Some(v);
                            urls += 1
                        }
                        _ => self.unknown("unverified network operand"),
                    }
                }
                if remote_name {
                    if let Some(file) = url
                        .and_then(|v| v.split_once("://"))
                        .and_then(|(_, v)| v.rsplit_once('/'))
                        .map(|(_, f)| f)
                        .filter(|f| {
                            !matches!(*f, "" | "." | "..")
                                && f.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
                        })
                    {
                        self.path(s, Write, file);
                    } else {
                        self.opaque("unknown remote file name");
                    }
                }
                if urls != 1
                    || name == "wget"
                        && !args
                            .iter()
                            .any(|a| matches!(a.as_str(), "-O" | "--output-document"))
                {
                    self.opaque("unverified transfer destination")
                }
                return;
            }
            "nc" | "netcat" | "ncat" | "ssh" | "scp" | "sftp" | "ftp" | "telnet" => {
                self.effect(Network);
                self.unknown("remote operation");
                return;
            }
            "rsync" if args.iter().any(|a| a.contains(':')) => {
                self.effect(Network);
                self.unknown("remote transfer");
                return;
            }
            "npx" if args.first().is_some_and(|v| shell::project_tool(v)) => {
                self.package(s, name, args, d);
                return;
            }
            "npx" | "bunx" => {
                self.opaque("unverified package runner");
                self.effect(Network);
                self.effect(Downloaded);
                return;
            }
            "python" | "python3" | "node" | "nodejs" => {
                return self.interpreted(s, name.starts_with("python"), args);
            }
            "publish" | "deploy" => {
                self.effect(Publish);
                return;
            }
            "eval" | "iex" | "invoke-expression" => {
                self.opaque("dynamic code");
                self.effect(Downloaded);
                return;
            }
            _ => {
                if self.probe_depth == Some(d) {
                    return;
                }
                self.unknown("unknown program");
                for (interpreter, key) in [
                    ("ruby", "RUBYOPT"),
                    ("perl", "PERL5OPT"),
                    ("python", "PYTHONSTARTUP"),
                ] {
                    if name.starts_with(interpreter) {
                        self.inherits_options(s, key);
                    }
                }
                self.probe_suffixes(s, args, d);
                for a in args {
                    self.unknown(if a.starts_with('-') {
                        "unknown option"
                    } else {
                        "unknown operand"
                    });
                    self.value(s, a);
                }
                return;
            }
        };
        let mut paths = vec![];
        let mut options = true;
        let mut list_recursive = false;
        let mut list_hidden = false;
        let mut operands = args.iter();
        while let Some(arg) = operands.next() {
            if ps && options && name == "write" && matches!(arg.as_str(), "-value" | "-Value") {
                if operands.next().is_none() {
                    self.opaque("missing value")
                }
                continue;
            }
            if options && !paths.is_empty() && self.trailing_operand(s, name, arg) {
                options = false;
            }
            if options && arg == "--" {
                options = false;
                continue;
            }
            if options
                && ps
                && matches!(
                    (name, arg.as_str()),
                    (
                        "ls" | "rm" | "cat" | "write" | "cp" | "mv",
                        "-Path" | "-LiteralPath" | "-Force" | "-path" | "-literalpath" | "-force"
                    ) | ("write", "-Value" | "-FilePath" | "-value" | "-filepath")
                        | ("cp" | "mv", "-Destination" | "-destination")
                )
            {
                continue;
            }
            if options
                && cmd
                && matches!(
                    (name, arg.as_str()),
                    ("rm", "/q") | ("cp" | "mv", "/y") | ("ls", "/b")
                )
            {
                continue;
            }
            if options
                && matches!(name, "head" | "tail")
                && arg
                    .strip_prefix('-')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                continue;
            }
            if options
                && matches!(name, "head" | "tail")
                && (arg.starts_with("-n") || arg == "--lines" || arg.starts_with("--lines="))
            {
                let count = match arg.as_str() {
                    "-n" | "--lines" => operands.next().map(String::as_str),
                    _ => arg
                        .strip_prefix("-n")
                        .or_else(|| arg.strip_prefix("--lines=")),
                };
                if count.is_none_or(|value| value.parse::<i64>().is_err()) {
                    self.unknown("head line count")
                }
                continue;
            }
            if options && arg.starts_with('-') && arg != "-" {
                if name == "ls" {
                    list_recursive |= arg.contains('R');
                    list_hidden |= arg.contains(['a', 'A'])
                }
                if name == "echo" && arg.bytes().all(|c| c == b'-') {
                    continue;
                }
                if !arg[1..].chars().all(|c| flags.contains(c)) {
                    self.option(s, arg)
                }
                if name == "cp" && arg.contains(['r', 'R']) {
                    self.opaque("recursive copy set")
                }
                if name == "rm" && arg.contains(['r', 'R']) {
                    self.effect(Bulk)
                }
                continue;
            }
            if cmd && arg.starts_with('/') {
                self.option(s, arg)
            }
            paths.push(arg.as_str())
        }
        if name == "uniq" && paths.len() > 1 {
            self.opaque("uniq output operand");
        }
        if name == "diff" && (paths.len() != 2 || paths.iter().any(|p| s.cwd.join(p).is_dir())) {
            self.opaque("directory or incomplete diff");
        }
        match name {
            "echo" | "printf" => {}
            "mv" | "cp" => {
                if paths.len() > 2 {
                    self.opaque("multiple sources may change subsequent operands");
                }
                if paths.len() < 2 {
                    self.opaque("missing destination");
                    return;
                }
                let mv = name == "mv";
                let destination = paths.pop().unwrap();
                let dest = if !mv
                    && paths.len() == 1
                    && !s.cwd.join(destination).is_dir()
                    && !args.iter().any(|a| a.starts_with('-'))
                {
                    self.data_path(s, Write, destination)
                } else {
                    self.path(s, if mv { MoveTo } else { Write }, destination)
                };
                for p in paths {
                    self.path(s, if mv { MoveFrom } else { Read }, p);
                    if dest.is_dir() {
                        if let Some(file) = Path::new(p).file_name() {
                            self.path(s, Write, dest.join(file));
                        } else {
                            self.opaque("ambiguous destination")
                        }
                    }
                }
            }
            _ => {
                if paths.is_empty() && name == "ls" {
                    paths.push(".")
                }
                let k = match name {
                    "ls" => List,
                    "rm" => Delete,
                    "mkdir" | "touch" | "write" => Write,
                    _ => Read,
                };
                if paths.is_empty() && k != Read {
                    self.opaque("missing operand")
                }
                for p in paths {
                    if list_recursive {
                        self.list_tree(s, p, list_hidden);
                        continue;
                    }
                    let target = if matches!(name, "mkdir" | "touch" | "rm") {
                        self.data_path(s, k, p)
                    } else {
                        self.path(s, k, p)
                    };
                    if k == Delete && (target.is_dir() || p.contains('*')) {
                        self.effect(Bulk)
                    }
                }
            }
        }
    }
    fn cargo_settings(&mut self, s: &State) {
        let home = s.env.get("CARGO_HOME").map(PathBuf::from).or_else(|| {
            s.env
                .get("HOME")
                .or_else(|| s.env.get("USERPROFILE"))
                .map(|h| Path::new(h).join(".cargo"))
        });
        for dir in s.cwd.ancestors().map(|p| p.join(".cargo")).chain(home) {
            for file in ["config", "config.toml"] {
                // Cargo configuration can select wrappers, runners and
                // external subcommands, including through included files.
                if self.body(&s.cwd.join(&dir).join(file)).is_some() {
                    self.opaque("Cargo execution configuration");
                }
            }
        }
        for dir in s.cwd.ancestors() {
            for file in ["rust-toolchain", "rust-toolchain.toml"] {
                let config = dir.join(file);
                let Some(body) = self.body(&config) else {
                    continue;
                };
                self.path(s, Read, &config);
                let Ok(doc) = body.parse::<toml_edit::DocumentMut>() else {
                    if file != "rust-toolchain"
                        || body.trim().is_empty()
                        || !body
                            .trim()
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    {
                        self.opaque("invalid rustup toolchain");
                    }
                    continue;
                };
                let Some(toolchain) = doc.get("toolchain").and_then(|v| v.as_table_like()) else {
                    self.opaque("unknown rustup toolchain");
                    continue;
                };
                if toolchain.contains_key("path") {
                    self.opaque("explicit rustup toolchain path");
                }
            }
        }
    }
    fn build(&mut self, s: &State, name: &str, args: &[String], d: usize) {
        let mut child = s.clone();
        let mut it = args.iter();
        let mut operation = "";
        let mut offline = false;
        let mut dry_run = false;
        let mut manifest = None;
        let mut uncertain_options = false;
        if name == "cargo" {
            self.path(s, Execute, ".");
            self.cargo_settings(s);
            let selector = it.as_slice().first().and_then(|x| x.strip_prefix('+'));
            if selector.is_some() {
                it.next();
            }
            for value in selector
                .into_iter()
                .chain(s.env.get("RUSTUP_TOOLCHAIN").map(String::as_str))
            {
                if matches!(value, "" | "." | "..") || value.contains(['/', '\\', ':']) {
                    self.opaque("explicit rustup toolchain path");
                }
            }
            while let Some(x) = it.next() {
                match x.as_str() {
                    "--version" | "-V" | "--list" | "--help" | "-h" | "help" => {
                        for word in it {
                            if word.starts_with('-') && !matches!(word.as_str(), "-v" | "--verbose")
                            {
                                self.option(s, word)
                            }
                        }
                        return;
                    }
                    "--offline" | "--frozen" => offline = true,
                    "--locked" | "--verbose" | "-v" | "-vv" | "-q" | "--quiet" => {}
                    "--color" => {
                        if it.next().is_none_or(|value| {
                            !matches!(value.as_str(), "always" | "never" | "auto")
                        }) {
                            self.unknown("unknown option value")
                        }
                    }
                    "--config" | "-Z" | "-C" => {
                        self.opaque("cargo execution override");
                        it.next();
                    }
                    _ if x.starts_with("--color=") => {}
                    _ if x.starts_with('-') => self.option(s, x),
                    _ => {
                        operation = x;
                        break;
                    }
                }
            }
            match operation {
                "publish" | "add" => {}
                "yank" | "owner" => self.effect(Publish),
                "fetch" | "install" | "login" => self.effect(Network),
                "search" | "info" | "update" | "vendor" | "generate-lockfile" => {
                    self.effect(Network);
                    self.unknown("cargo registry options");
                }
                "test" | "build" | "check" | "clippy" | "fmt" | "bench" | "run" => {}
                _ => self.unknown("cargo subcommand"),
            }
        }
        let mut forwarded = false;
        let mut goals = vec![];
        while let Some(x) = it.next() {
            match (name, x.as_str()) {
                ("cargo", "--allow-dirty" | "--no-verify")
                    if !forwarded && operation == "publish" => {}
                ("cargo", "--dry-run") if !forwarded && operation == "publish" => dry_run = true,
                ("cargo", "--offline" | "--frozen") if !forwarded => offline = true,
                ("cargo", _)
                    if operation == "add" && !x.starts_with('-') && !x.contains(['/', '\\']) => {}
                ("cargo", "--dev" | "--build") if operation == "add" && !forwarded => {}
                ("cargo", "--features" | "-F") if !forwarded => {
                    if it.next().is_none_or(|v| v.is_empty() || v.starts_with('-')) {
                        uncertain_options = true;
                        self.unknown("missing cargo features")
                    }
                }
                ("cargo", _) if !forwarded && x.starts_with("--features=") && x.len() > 11 => {}
                ("cargo", "--check" | "--all") if !forwarded && operation == "fmt" => {}
                ("cargo", "--") => forwarded = true,
                ("cargo", "-D" | "-W" | "-A") if forwarded && operation == "clippy" => {
                    if it.next().is_none_or(|v| v.starts_with('-')) {
                        self.unknown("missing lint")
                    }
                }
                ("cargo", _)
                    if operation == "test" && !x.starts_with('-') && !x.contains(['/', '\\']) => {}
                (
                    "cargo",
                    "--lib"
                    | "--bins"
                    | "--tests"
                    | "--all-targets"
                    | "--quiet"
                    | "-q"
                    | "--no-default-features",
                ) if !forwarded => {}
                ("cargo", _) if !forwarded && x.starts_with("--target-dir=") => {
                    self.path(s, Write, &x[13..]);
                }
                ("cargo", _) if !forwarded && x.starts_with("--manifest-path=") => {
                    manifest = Some(self.path(s, Read, &x[16..]));
                }
                ("cargo", "--nocapture" | "--show-output") if forwarded => {}
                ("cargo", "-p" | "--package") if !forwarded => {
                    if it.next().is_none() {
                        self.unknown("missing option value")
                    }
                }
                ("cargo", "--manifest-path" | "--target-dir") => {
                    if let Some(p) = it.next() {
                        if x == "--target-dir" {
                            self.path(s, Write, p);
                        } else {
                            manifest = Some(self.path(s, Read, p));
                        }
                    } else {
                        self.unknown("missing option value")
                    }
                }
                (
                    "cargo",
                    "--release" | "--workspace" | "--locked" | "--offline" | "--all-features"
                    | "--no-run",
                ) => {}
                ("make", "-C") => {
                    if let Some(p) = it.next() {
                        child.cwd = self.path(&child, Read, p)
                    } else {
                        self.unknown("missing option value")
                    }
                }
                ("make", "-s" | "-j") => {}
                ("make", _) if !x.starts_with('-') && !x.contains('=') => goals.push(x.as_str()),
                _ => {
                    if name == "make" {
                        self.opaque("make option or variable override");
                    }
                    uncertain_options = true;
                    self.option(s, x);
                    if x.contains('/') {
                        self.path(s, Read, x.split_once('=').map_or(x.as_str(), |v| v.1));
                    }
                }
            }
        }
        if operation == "publish" && (!dry_run || uncertain_options) {
            self.effect(Publish)
        }
        if operation == "add" {
            if !offline || uncertain_options {
                self.effect(Network)
            }
            let file = manifest.unwrap_or_else(|| {
                s.cwd
                    .ancestors()
                    .map(|p| p.join("Cargo.toml"))
                    .find(|p| p.is_file())
                    .unwrap_or_else(|| s.cwd.join("Cargo.toml"))
            });
            self.path(s, Write, &file);
            if let Some(dir) = file.parent() {
                self.path(s, Write, dir.join("Cargo.lock"));
            }
            return;
        }
        if name == "cargo" {
            let start = self.paths.changes.len();
            self.path(&child, Write, "target");
            if s.build_chain && !s.package_script {
                self.paths.changes.truncate(start);
            }
        } else {
            self.path(&child, Execute, ".");
            self.path(&child, Write, ".");
            if ["MAKEFILES", "MAKEFLAGS", "GNUMAKEFLAGS", "MFLAGS"]
                .iter()
                .any(|key| s.env.contains_key(*key))
            {
                self.opaque("inherited make configuration");
            }
            // Make can regenerate its input before selecting any goal.
            let Ok(entries) = fs::read_dir(&child.cwd) else {
                self.opaque("cannot inspect makefile siblings");
                return;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    self.opaque("cannot inspect makefile sibling");
                    return;
                };
                if !self.spend(d) {
                    return;
                }
                if makefile_source(&entry, self.host.platform) {
                    self.opaque("possible implicit makefile remake");
                    return;
                }
            }
            let Some(body) = ["GNUmakefile", "makefile", "Makefile"]
                .iter()
                .find_map(|p| self.body(&child.cwd.join(p)))
            else {
                self.opaque("missing makefile");
                return;
            };
            // Only independent, literal, single-target rules are modeled.
            let literal = |word: &str| {
                !word.is_empty()
                    && !word.starts_with('.')
                    && word
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-./".contains(&b))
            };
            let mut seen = std::collections::BTreeSet::new();
            let mut active = false;
            for line in body.lines() {
                if line.contains('$') || line.ends_with('\\') || line.contains('\0') {
                    self.opaque("make expansion or continuation");
                    return;
                }
                if let Some(recipe) = line.strip_prefix('\t') {
                    if active {
                        child.shell = Shell::Posix;
                        child.globs = None;
                        self.text(
                            &mut child.clone(),
                            recipe.trim_start_matches(['@', '-', '+']),
                            d + 1,
                        );
                    } else if seen.is_empty() {
                        self.opaque("unattached make recipe");
                    }
                    continue;
                }
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some((goal, deps)) = line.split_once(':') else {
                    self.opaque("make directive");
                    return;
                };
                let goal = goal.trim();
                let makefile = |target: &str| {
                    Path::new(target).file_name().is_some_and(|f| {
                        f.to_string_lossy().eq_ignore_ascii_case("Makefile")
                            || f.to_string_lossy().eq_ignore_ascii_case("GNUmakefile")
                    })
                };
                if makefile(goal) || goal == ".PHONY" && deps.split_ascii_whitespace().any(makefile)
                {
                    self.opaque("explicit makefile remake");
                    return;
                }
                if goal == ".PHONY" && deps.split_ascii_whitespace().all(literal) {
                    active = false;
                    continue;
                }
                if !literal(goal) || !deps.trim().is_empty() || !seen.insert(goal) {
                    self.opaque("unsupported make rule");
                    return;
                }
                active = if goals.is_empty() {
                    seen.len() == 1
                } else {
                    goals.contains(&goal)
                };
            }
            if seen.is_empty() || goals.iter().any(|g| !seen.contains(g)) {
                self.opaque("missing make target")
            }
        }
    }
    fn sed(&mut self, s: &State, args: &[String], d: usize) {
        let mut backup = None;
        let mut files = vec![];
        let mut scripts = vec![];
        let mut implicit = false;
        let mut it = args.iter();
        let mut options = true;
        while let Some(a) = it.next() {
            if options && (implicit || !files.is_empty()) && self.trailing_operand(s, "sed", a) {
                if implicit && a == "-e" {
                    self.opaque("mixed implicit and explicit sed programs");
                }
                options = false;
            }
            if options && a == "--" {
                options = false
            } else if options && a.starts_with("-i") {
                backup = if a == "-i" && self.host.platform == Platform::Bsd {
                    it.next().map(String::as_str)
                } else {
                    Some(&a[2..])
                };
                if backup.is_none() {
                    self.opaque("missing suffix")
                }
            } else if options && a == "-e" {
                if implicit {
                    self.opaque("mixed implicit and explicit sed programs");
                }
                if let Some(x) = it.next() {
                    scripts.push(x)
                } else {
                    self.unknown("missing option value")
                }
            } else if options && a.starts_with('-') {
                if !matches!(a.as_str(), "-n" | "-E") {
                    self.option(s, a)
                }
            } else if scripts.is_empty() {
                implicit = true;
                scripts.push(a)
            } else {
                files.push(a);
            }
        }
        for a in files {
            self.path(s, Read, a);
            if let Some(suffix) = backup {
                self.path(s, Write, a);
                if !suffix.is_empty() {
                    if suffix.contains('*') {
                        self.opaque("backup pattern")
                    }
                    self.path(s, Write, format!("{a}{suffix}"));
                }
            }
        }
        if scripts.is_empty() {
            self.opaque("missing sed program")
        }
        for script in scripts {
            if script.contains(['[', ']', '\\', ';', '\n']) {
                self.opaque("complex sed program");
                continue;
            }

            if script
                .strip_prefix('/')
                .and_then(|v| v.strip_suffix("/p"))
                .and_then(|v| v.split_once("/,/"))
                .is_some_and(|(a, b)| [a, b].iter().all(|p| !p.is_empty() && !p.contains('/')))
            {
                continue;
            }
            for op in script.split([';', '\n']).map(str::trim) {
                let op = if let Some(sub) = op.strip_prefix("s/") {
                    if sub.matches('/').count() != 2 {
                        self.opaque("complex substitution");
                        continue;
                    }
                    let Some((_, flags)) = sub.split_once('/').and_then(|(_, v)| v.split_once('/'))
                    else {
                        self.unknown("unknown sed operation");
                        continue;
                    };
                    flags.trim_start_matches(['g', 'p', 'i', 'I'])
                } else {
                    op
                };
                if op.strip_suffix('p').is_some_and(|range| {
                    range.split(',').count() <= 2
                        && range
                            .split(',')
                            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                }) {
                    continue;
                }
                if let Some(p) = op.strip_prefix("w ") {
                    self.path(s, Write, p);
                } else if let Some(p) = op.strip_prefix("r ") {
                    self.path(s, Read, p);
                } else if let Some(cmd) = op.strip_prefix("e ") {
                    let mut child = s.clone();
                    child.shell = Shell::Posix;
                    child.globs = None;
                    self.text(&mut child, cmd, d + 1)
                } else if !matches!(op, "" | "p" | "d") {
                    self.opaque("embedded sed code")
                }
            }
        }
    }
    fn find(&mut self, s: &State, args: &[String], d: usize) {
        let mut it = args.iter().peekable();
        let mut roots = vec![];
        while let Some(p) =
            it.next_if(|p| !p.starts_with('-') && !matches!(p.as_str(), "!" | "(" | ")"))
        {
            roots.push(p.as_str())
        }
        if roots.is_empty() {
            roots.push(".")
        }
        roots.retain(|p| {
            // Walk every root whose own path counts as the project's, shared
            // tools of a linked checkout included. Others ask by themselves.
            let before = self.report.effects.len();
            self.path(s, Read, p);
            self.report.effects[before..]
                .iter()
                .filter_map(|e| e.target.as_ref())
                .any(|t| t.project.is_some())
        });
        enum Action<'a> {
            Print,
            Output(&'a str),
            Delete,
            Exec(&'a [String]),
        }
        let mut actions = Vec::new();
        let mut pattern = None;
        let mut max = None;
        let mut min = None;
        let mut kind = None;
        let mut seen = std::collections::BTreeSet::new();
        // Depth limits are global. Predicates, in contrast, only constrain
        // actions to their right. Only model a single conjunction in that order.
        while let Some(a) = it.next() {
            if !seen.insert(a) {
                self.opaque("repeated find argument");
            }
            if !actions.is_empty() {
                self.opaque("find expression after action");
            }
            match a.as_str() {
                "-name" => {
                    // fnmatch and glob disagree on escapes, character classes,
                    // recursive stars and locale-dependent character widths.
                    let candidate = it
                        .next()
                        .filter(|v| {
                            v.is_ascii()
                                && !v.contains(['[', ']', '\\', '?', '/'])
                                && !v.contains("**")
                        })
                        .and_then(|v| glob::Pattern::new(v).ok());
                    if candidate.is_none() {
                        self.opaque("unsupported find name pattern")
                    }
                    if actions.is_empty() {
                        pattern = candidate;
                    }
                }
                "-maxdepth" | "-mindepth" => {
                    let limit = it
                        .next()
                        .and_then(|v| v.parse::<u32>().ok())
                        .filter(|n| *n <= i32::MAX as u32);
                    if limit.is_none() {
                        self.opaque("invalid find depth");
                    }
                    if a == "-maxdepth" {
                        max = limit
                    } else {
                        min = limit
                    }
                }
                "-type" => {
                    let candidate = it.next().map(String::as_str);
                    if !matches!(candidate, Some("f" | "d" | "l")) {
                        self.opaque("find type")
                    }
                    if actions.is_empty() {
                        kind = candidate;
                    }
                }
                "-not" if it.next_if(|x| x.as_str() == "-path").is_some() => {
                    if it.next().is_none() {
                        self.opaque("missing find exclusion");
                    }
                }
                // Ignoring these filters only widens the checked set.
                "-iname" | "-path" => {
                    if it.next().is_none() {
                        self.opaque("missing find pattern")
                    }
                }
                "-print" | "-print0" => actions.push(Action::Print),
                "-delete" => actions.push(Action::Delete),
                "-fprint" | "-fprint0" | "-fls" | "-fprintf" => {
                    if let Some(path) = it.next() {
                        actions.push(Action::Output(path));
                    } else {
                        self.opaque("missing output")
                    }
                    if a == "-fprintf" && it.next().is_none() {
                        self.opaque("missing find format")
                    }
                }
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    if a != "-exec" {
                        self.opaque("interactive or per-directory execution")
                    }
                    let start = args.len() - it.len();
                    let mut end = start;
                    for arg in it.by_ref() {
                        if arg == ";" || arg == "+" && end > start && args[end - 1] == "{}" {
                            break;
                        }
                        end += 1;
                    }
                    if end == args.len() || end == start {
                        self.opaque("invalid find command")
                    }
                    actions.push(Action::Exec(&args[start..end]));
                }
                _ => {
                    self.option(s, a);
                    self.opaque("unsupported find expression");
                }
            }
        }
        let mut operands = Vec::new();
        for action in actions {
            match action {
                Action::Print => {}
                Action::Output(path) => {
                    self.path(s, Write, path);
                }
                Action::Delete => {
                    self.effect(Bulk);
                    self.opaque("find deletion set can change");
                    operands.push(Delete);
                }
                Action::Exec(nested) => {
                    // Judge the command independently of the current walk, even
                    // when the expression selects no entries.
                    let start = self.report.effects.len();
                    let ambiguous = self.report.ambiguous.len();
                    let unresolved = self.report.unresolved.len();
                    let dynamic = nested.iter().any(|a| a.contains("{}"));
                    let reader = match nested {
                        [tool, file] => matches!(tool.as_str(), "cat" | "ls") && file == "{}",
                        [tool, flag, file] if tool == "wc" => flag == "-l" && file == "{}",
                        [tool, flags @ .., pattern, file] => {
                            tool == "grep"
                                && file == "{}"
                                && !pattern.starts_with('-')
                                && !pattern.contains("{}")
                                && flags
                                    .iter()
                                    .all(|f| matches!(f.as_str(), "-l" | "-n" | "-i" | "-F" | "-E"))
                        }
                        _ => false,
                    };
                    self.command(&mut s.clone(), nested, d + 1);
                    if self.report.ambiguous.len() != ambiguous
                        || self.report.unresolved.len() != unresolved
                        || dynamic && !reader
                        || !matches!(
                            nested.first().map(String::as_str),
                            Some("cat" | "ls" | "grep" | "rg" | "wc" | "head" | "tail")
                        )
                        || self.report.effects[start..]
                            .iter()
                            .any(|e| !matches!(e.kind, List | Read | Secret))
                    {
                        self.effect(Bulk);
                        self.opaque("unverified find execution set");
                    }
                    if dynamic {
                        operands.push(if nested.first().is_some_and(|a| a == "rm") {
                            Delete
                        } else {
                            Read
                        });
                    }
                }
            }
        }
        let [operand] = operands.as_slice() else {
            return;
        };
        let mut pending: Vec<_> = roots.iter().map(|p| (s.cwd.join(p), 0)).collect();
        let mut remaining = 250_000;
        while let Some((p, level)) = pending.pop() {
            if remaining == 0 || self.budget == 0 {
                self.opaque("find walk limit");
                break;
            }
            remaining -= 1;
            let Ok(meta) = p.symlink_metadata() else {
                self.opaque("unavailable find entry");
                continue;
            };
            let selected = match kind {
                Some("f") => meta.is_file(),
                Some("d") => meta.is_dir(),
                Some("l") => meta.is_symlink(),
                _ => true,
            };
            if level >= min.unwrap_or(0)
                && selected
                && pattern.as_ref().is_none_or(|pat| {
                    level == 0
                        || p.file_name()
                            .and_then(|n| n.to_str())
                            .is_none_or(|n| pat.matches(n))
                })
            {
                self.budget += 1;
                self.path(s, *operand, &p);
            }
            if level < max.unwrap_or(u32::MAX) && meta.is_dir() {
                let Ok(entries) = p.read_dir() else {
                    self.opaque("unreadable find root");
                    break;
                };
                for entry in entries {
                    if pending.len() >= remaining {
                        self.opaque("find walk limit");
                        return;
                    }
                    if let Ok(entry) = entry {
                        pending.push((entry.path(), level + 1))
                    } else {
                        self.opaque("incomplete find set")
                    }
                }
            }
        }
    }
}

impl Scan<'_> {
    // Unknown wrappers can take arbitrary options before the real command.
    // Reuse dispatch so new profiles participate without a second name list.
    // Keep only risk evidence, never turn a guess into a grant.
    fn probe_suffixes(&mut self, s: &State, args: &[String], d: usize) {
        let previous = self.probe_depth.replace(d + 1);
        for (i, word) in args.iter().enumerate() {
            // An option's own value can be the command, as in --run=x.
            let word = match word.split_once('=') {
                Some((_, value)) => value,
                None if word.starts_with('-') => continue,
                None => word,
            };
            if word.is_empty() || word.starts_with('-') {
                continue;
            }
            if i >= 128 || self.budget == 0 {
                self.opaque("wrapper inspection limit");
                break;
            }
            let line = word.contains(char::is_whitespace);
            let mut suffix = args[i..].to_vec();
            suffix[0] = word.rsplit(['/', '\\']).next().unwrap_or(word).into();
            let saved = std::mem::take(&mut self.report);
            let paths = std::mem::take(&mut self.paths);
            if line {
                let mut child = s.clone();
                child.shell = Shell::Posix;
                child.globs = None;
                self.text(&mut child, word, d);
            } else {
                self.command(&mut s.clone(), &suffix, d + 1);
            }
            let mut probe = std::mem::replace(&mut self.report, saved);
            self.paths = paths;
            if probe.decide(Mode::Auto, false, true, None).verdict == Verdict::Ask {
                self.report.effects.append(&mut probe.effects);
                self.report.commands.append(&mut probe.commands);
                self.report.ambiguous.append(&mut probe.ambiguous);
            }
        }
        self.probe_depth = previous;
    }
}

impl Scan<'_> {
    /// An option no profile knows. What it is given may still say what it
    /// reaches.
    pub(super) fn option(&mut self, s: &State, arg: &str) {
        self.unknown("unknown option");
        self.value(s, arg);
    }

    /// Looks for a known risk in a word whose meaning is not known: the
    /// word whole, what follows an equals sign, and what follows a one-letter
    /// option at once.
    pub(super) fn value(&mut self, s: &State, arg: &str) {
        if brings_options(arg) {
            self.opaque("may bring options to an interpreter");
        }
        let attached = arg
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))
            .and_then(|rest| rest.char_indices().nth(1).map(|(at, _)| &rest[at..]));
        let mut parts: Vec<&str> = arg.split(['=', ',', ';']).collect();
        parts.push(arg);
        parts.extend(attached);
        parts.sort_unstable();
        parts.dedup();
        for part in parts {
            if part.is_empty() || part.starts_with('-') && part != arg {
                continue;
            }
            if part.contains("://") || remote_login(part) {
                self.effect(Network);
                continue;
            }
            if part.starts_with('-') {
                continue;
            }
            let bytes = part.as_bytes();
            let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
            if Path::new(part).is_absolute()
                || part.starts_with(['~', '\\'])
                || drive && matches!(bytes[2], b'/' | b'\\')
                || part
                    .split(['/', '\\', ':'])
                    .any(|c| c == ".." || c.starts_with(".env"))
                || part.split(':').skip(1).any(|p| p.starts_with(['/', '~']))
            {
                self.opaque("potential external or sensitive operand");
                continue;
            }
            if protected_path(Path::new(part)) {
                self.effect(Secret);
            }
            // Something of this name may be what the command runs, reads or
            // is about to make. Where a new file goes is settled by the
            // folders above it that exist, any of which can be a link.
            let nearest = Path::new(part)
                .ancestors()
                .filter(|path| !path.as_os_str().is_empty())
                .find_map(|path| {
                    let meta = fs::symlink_metadata(s.cwd.join(path)).ok()?;
                    Some((path, meta))
                });
            if nearest.is_some_and(|(path, meta)| path == Path::new(part) || !meta.is_file()) {
                let file = self.path(s, Execute, part);
                self.contents(&file);
                // Under a root it is no known effect: what becomes of it
                // is not known.
                if let Some(at) = self.report.effects.iter().rposition(|e| e.kind == Execute) {
                    let target = self.report.effects[at].target.as_ref();
                    if target.is_some_and(|t| t.project.is_some()) {
                        self.report.effects.remove(at);
                    }
                }
            }
        }
    }

    /// The session's own setting of an interpreter's options, which can name
    /// files nothing here has read.
    fn inherits_options(&mut self, s: &State, key: &str) {
        if s.env.get(key).is_some_and(|value| !value.is_empty()) {
            self.opaque("inherited interpreter options");
        }
    }

    /// Ties the analysis to what a file holds, or to its size and time where
    /// it is large.
    pub(super) fn contents(&mut self, file: &Path) {
        let Ok(meta) = fs::metadata(file) else {
            return;
        };
        if !meta.is_file() {
            return;
        }
        self.hash
            .update(format!("{file:?} {:?} {}", meta.modified(), meta.len()));
        if meta.len() <= 1 << 20 {
            match fs::read(file) {
                Ok(bytes) => self.hash.update(bytes),
                Err(_) => self.opaque("unreadable operand"),
            }
        }
    }

    /// A file an interpreter runs or loads. Its scope and content are both
    /// established, or the user is asked.
    fn runs(&mut self, s: &State, name: &str) {
        let file = self.path(s, Execute, name);
        if !file.is_file() || self.body(&file).is_none() {
            self.opaque("cannot establish the file it runs");
        }
    }

    /// Node and Python with the file they are given. The first word that is
    /// no option is the script, so every option before it has to be known.
    fn interpreted(&mut self, s: &State, python: bool, args: &[String]) {
        self.path(s, Execute, ".");
        self.unknown("interpreter arguments");
        if python {
            self.inherits_options(s, "PYTHONSTARTUP");
        }
        let mut inherited = vec![];
        if !python {
            if let Some(options) = s.env.get("NODE_OPTIONS") {
                match shell_words::split(options) {
                    Ok(words) => inherited = words,
                    Err(_) => self.opaque("inherited interpreter options"),
                }
            }
        }
        if self.interpreter_options(s, python, &inherited) != Some(inherited.len()) {
            self.opaque("inherited interpreter options");
        }
        let Some(at) = self.interpreter_options(s, python, args) else {
            return;
        };
        let options = &args[..at];
        let every = !python && options.iter().any(|a| a == "--test");
        let (scripts, rest) = args[at..].split_at(if every {
            args.len() - at
        } else {
            (args.len() - at).min(1)
        });
        if scripts.is_empty() {
            self.opaque("interpreter without a file");
        }
        for script in scripts {
            self.runs(s, script);
        }
        for arg in rest {
            self.value(s, arg);
        }
    }

    /// Reads an interpreter's own options and says where they end, or
    /// nothing where the rest of the line runs no file.
    fn interpreter_options(&mut self, s: &State, python: bool, args: &[String]) -> Option<usize> {
        let mut at = 0;
        while let Some(arg) = args.get(at).filter(|a| a.starts_with('-')) {
            at += 1;
            if arg == "--" {
                return Some(at);
            }
            let (flag, attached) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
            let letters = arg.strip_prefix('-').filter(|v| !v.starts_with('-'));
            if matches!(flag, "--version" | "--help" | "-h")
                || matches!((python, flag), (true, "-V") | (false, "-v"))
            {
                return None;
            }
            if python {
                let Some(letters) = letters.filter(|v| !v.is_empty()) else {
                    self.opaque("unknown interpreter option");
                    self.value(s, arg);
                    return None;
                };
                let known = letters.trim_start_matches([
                    'b', 'B', 'd', 'E', 'I', 'O', 'P', 'q', 's', 'S', 'u', 'v', 'x',
                ]);
                match known.chars().next() {
                    None => {}
                    Some('W') => at += usize::from(known.len() == 1),
                    Some('m') => {
                        let module = Some(&known[1..])
                            .filter(|v| !v.is_empty())
                            .or_else(|| args.get(at).map(String::as_str));
                        if matches!(module, Some("http.server" | "pip" | "pip3" | "ensurepip")) {
                            self.effect(Network)
                        }
                        self.opaque("interpreter module");
                        return None;
                    }
                    Some('c') => {
                        self.opaque("inline interpreter code");
                        return None;
                    }
                    _ => {
                        self.opaque("unknown interpreter option");
                        self.value(s, arg);
                        return None;
                    }
                }
                continue;
            }
            if letters.is_some_and(|v| v.contains(['e', 'p']))
                || flag.starts_with("--eval")
                || flag.starts_with("--print")
            {
                self.opaque("inline interpreter code");
                return None;
            }
            match flag {
                // What such a file sets can name more files to load.
                "--env-file" | "--env-file-if-exists" => {
                    self.opaque("may bring options to an interpreter");
                    at += usize::from(attached.is_none());
                }
                "-r" | "--require" | "--import" | "--loader" | "--experimental-loader" => {
                    let value = attached.map(str::to_owned).or_else(|| {
                        at += 1;
                        args.get(at - 1).cloned()
                    });
                    match value {
                        // A bare name is looked up among installed packages.
                        Some(file)
                            if file.starts_with("./")
                                || file.starts_with("../")
                                || Path::new(&file).is_absolute() =>
                        {
                            self.runs(s, &file)
                        }
                        _ => {
                            self.opaque("cannot establish the file it runs");
                            return None;
                        }
                    }
                }
                "--test"
                | "--check"
                | "-c"
                | "--no-warnings"
                | "--trace-warnings"
                | "--trace-uncaught"
                | "--enable-source-maps"
                | "--experimental-strip-types"
                | "--experimental-transform-types"
                | "--experimental-vm-modules"
                | "--preserve-symlinks"
                | "--expose-gc"
                    if attached.is_none() => {}
                "--max-old-space-size"
                | "--stack-size"
                | "--test-concurrency"
                | "--test-timeout"
                    if attached.is_some_and(|v| {
                        !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())
                    }) => {}
                _ => {
                    self.opaque("unknown interpreter option");
                    self.value(s, arg);
                    return None;
                }
            }
        }
        Some(at.min(args.len()))
    }
}

/// Whether a word names a file of variables, or sets one that an interpreter
/// or a loader takes options or code from.
fn brings_options(word: &str) -> bool {
    const LOADS: &[&str] = &[
        "NODE_OPTIONS",
        "NODE_PATH",
        "BUN_OPTIONS",
        "PYTHONSTARTUP",
        "PYTHONPATH",
        "PYTHONHOME",
        "RUBYOPT",
        "RUBYLIB",
        "PERL5OPT",
        "PERL5LIB",
        "PERL5DB",
        "BASH_ENV",
        "ZDOTDIR",
        "JAVA_TOOL_OPTIONS",
        "JDK_JAVA_OPTIONS",
        "_JAVA_OPTIONS",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "DYLD_LIBRARY_PATH",
    ];
    let option = word.split('=').next().unwrap_or(word);
    let plain: String = option
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let upper = word.to_ascii_uppercase();
    option.starts_with('-') && plain.contains("envfile")
        || LOADS.iter().any(|name| upper.contains(name))
}

/// Whether a word names another machine as a remote shell or Git would, as
/// in name@host:path.
fn remote_login(word: &str) -> bool {
    word.split_once('@').is_some_and(|(name, rest)| {
        let plain = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        plain(name) && rest.split_once(':').is_some_and(|(host, _)| plain(host))
    })
}
