use super::*;
use Shell::*;

/// Exact names accepted for Rust diagnostics, terminal presentation,
/// noninteractive output and locale formatting. Locale categories are
/// enumerated so a tool-specific name cannot inherit permission by prefix.
const OUTPUT_VARIABLES: &[&str] = &[
    "RUST_LOG",
    "RUST_BACKTRACE",
    "NO_COLOR",
    "CLICOLOR",
    "FORCE_COLOR",
    "CI",
    "TERM",
    "TZ",
];

const LOCALE_VARIABLES: &[&str] = &[
    "LANG",
    "LC_ALL",
    "LC_COLLATE",
    "LC_CTYPE",
    "LC_MESSAGES",
    "LC_MONETARY",
    "LC_NUMERIC",
    "LC_TIME",
];

// POSIX shells can consume an ASCII escape as a multibyte trail byte.
// Accept only unambiguous locale names with the same syntax boundaries.
fn compatible_locale(value: &str) -> bool {
    matches!(value, "C" | "POSIX")
        || value.split_once('.').is_some_and(|(locale, charset)| {
            !locale.is_empty()
                && locale
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                && (charset.eq_ignore_ascii_case("UTF-8") || charset.eq_ignore_ascii_case("utf8"))
        })
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(key, _)| {
        !key.is_empty()
            && !key.starts_with(|c: char| c.is_ascii_digit())
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn error_options(args: &[String]) -> bool {
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let Some(flags) = arg.strip_prefix(['-', '+']).filter(|v| !v.is_empty()) else {
            return false;
        };
        let short = if let Some(short) = flags.strip_suffix('o') {
            if !matches!(
                it.next().map(String::as_str),
                Some("errexit" | "nounset" | "pipefail")
            ) {
                return false;
            }
            short
        } else {
            flags
        };
        if !short.chars().all(|c| matches!(c, 'e' | 'u')) {
            return false;
        }
    }
    !args.is_empty()
}

fn literal_document(line: &str) -> Option<&str> {
    let (header, body) = line.split_once('\n')?;
    let (reader, marker) = header.split_once("<<")?;
    if !header.is_ascii() {
        return None;
    }
    let reader = reader.trim_matches([' ', '\t']);
    let valid = matches!(
        reader,
        "cat" | "wc" | "wc -l" | "head" | "tail" | "sort" | "uniq"
    ) || reader.strip_prefix("cat >").is_some_and(|p| {
        !p.trim().is_empty()
            && p.trim()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
    });
    if !valid {
        return None;
    }
    let marker = marker.trim_matches([' ', '\t']);
    let quoted = marker.strip_prefix('\'').and_then(|s| s.strip_suffix('\''));
    let tag = quoted.unwrap_or(marker);
    if tag.is_empty()
        || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || quoted.is_none() && body.contains(['$', '`', '\\'])
        || body.contains('\r')
    {
        return None;
    }
    let mut lines = body.lines();
    lines.find(|v| *v == tag)?;
    lines.next().is_none().then_some(reader)
}

pub(super) fn project_tool(name: &str) -> bool {
    matches!(
        name,
        "vitest" | "tsc" | "eslint" | "prettier" | "vite" | "svelte-check" | "svelte-kit"
    )
}

fn interpreter(s: &State) -> Option<&str> {
    s.interpreter
        .as_deref()?
        .file_name()?
        .to_str()
        .filter(|v| matches!(*v, "zsh" | "bash" | "sh" | "dash"))
}

#[derive(Default)]
struct Word {
    value: String,
    started: bool,
    pattern: bool,
    quoted_meta: bool,
    nonliteral_prefix: bool,
}
impl Scan<'_> {
    fn finish(
        &mut self,
        s: &State,
        w: &mut Word,
        args: &mut Vec<String>,
        redirect: &mut Option<Kind>,
    ) {
        if !w.started {
            return;
        }
        let Word {
            value,
            pattern,
            quoted_meta,
            nonliteral_prefix,
            ..
        } = std::mem::take(w);
        // The shell does not expand pathnames in assignment values.
        if pattern
            && s.shell == Posix
            && redirect.is_none()
            && !nonliteral_prefix
            && args.iter().all(|arg| assignment(arg))
            && assignment(&value)
        {
            args.push(value);
            return;
        }
        // Reserved words and assignment names are recognized before
        // quote removal and expansion, unlike ordinary command names.
        if s.shell == Posix
            && redirect.is_none()
            && args
                .iter()
                .all(|v| matches!(v.as_str(), "!" | "time" | "-p"))
            && (pattern
                || nonliteral_prefix
                    && (matches!(value.as_str(), "!" | "time") || value.contains('=')))
        {
            self.opaque("nonliteral shell syntax")
        }
        if let Some(k) = redirect.take() {
            if pattern {
                self.opaque("redirect expansion")
            }
            let sink = k == Write
                && match self.host.platform {
                    Platform::Windows => value.eq_ignore_ascii_case("nul"),
                    _ => value == "/dev/null",
                };
            if !sink {
                self.data_path(s, k, &value);
                self.paths.prior = self.paths.changes.len();
            }
        } else if pattern {
            if quoted_meta {
                self.opaque("mixed quoted pattern")
            }
            // The shell can expand a different set (including new operands)
            // before launch. Only fixed readers can rely on a snapshot.
            let program = args.iter().map(String::as_str).find(|arg| {
                !assignment(arg)
                    && !matches!(
                        *arg,
                        "command" | "time" | "exec" | "builtin" | "!" | "--" | "-p"
                    )
            });
            if !matches!(
                program,
                Some(
                    "cat"
                        | "ls"
                        | "wc"
                        | "head"
                        | "tail"
                        | "grep"
                        | "rg"
                        | "ag"
                        | "cut"
                        | "diff"
                        | "sort"
                )
            ) {
                self.effect(Bulk);
                self.opaque("variable shell operands");
            }
            let paths = if s.globs.is_none()
                && matches!(args.first().map(String::as_str), Some("ls" | "cat" | "wc"))
                && value
                    .rsplit('/')
                    .next()
                    .is_some_and(|leaf| leaf.starts_with("*.") && leaf.len() > 2)
                && value.bytes().filter(|b| *b == b'*').count() == 1
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"*./_-".contains(&b))
            {
                // Unknown shell options can add hidden or case-insensitive matches,
                // or leave the literal word in place.
                let mut possible = s.clone();
                possible.globs = Some(GlobOptions {
                    dotglob: true,
                    ..Default::default()
                });
                let mut paths = self.expand_read(&possible, &value);
                if !cfg!(windows) {
                    paths.push(value.clone());
                }
                for p in &paths {
                    self.path(s, Read, p);
                }
                paths
            } else {
                self.expand(s, &value)
            };
            for path in paths {
                if path.starts_with('-') && path != value {
                    self.opaque("option from glob")
                }
                args.push(path)
            }
        } else {
            args.push(value)
        }
    }
    pub(super) fn text(&mut self, s: &mut State, line: &str, d: usize) {
        s.locals.clear();
        // Only inherited startup settings describe the user's own setup.
        if ["BASH_ENV", "ENV", "ZDOTDIR", "HOME"]
            .iter()
            .any(|key| s.env.get(*key) != self.host.environment.get(*key))
        {
            self.opaque("shell startup environment differs from host")
        } else if s.shell == Posix {
            let shell = interpreter(s);
            for (name, key) in [("bash", "BASH_ENV"), ("sh", "ENV"), ("zsh", "ZDOTDIR")] {
                if shell.is_some_and(|v| v != name) {
                    continue;
                }
                let value = s
                    .env
                    .get(key)
                    .or_else(|| (name == "zsh").then(|| s.env.get("HOME")).flatten());
                if let Some(value) = value {
                    let mut path = PathBuf::from(value);
                    if !path.is_absolute() || value.contains(['$', '`']) {
                        self.opaque("ambiguous shell startup file");
                        continue;
                    }
                    if name == "zsh" {
                        path.push(".zshenv")
                    }
                    // Startup files outside project control are trusted host setup.
                    let start = self.report.effects.len();
                    let resolved = self.path(s, Read, &path);
                    self.report.effects.truncate(start);
                    if self
                        .roots
                        .iter()
                        .any(|root| path.starts_with(root) || resolved.starts_with(root))
                    {
                        self.opaque("project-controlled shell startup file")
                    }
                }
            }
        }
        // A chain of literal checks shares the package execution scope.
        // Each tool still goes through executable and argument validation.
        if !s.package_script {
            s.build_chain = s.shell == Posix
                && line.contains("&&")
                && line.split("&&").all(|step| {
                    matches!(
                        step.trim(),
                        "cargo fmt"
                            | "cargo fmt --all"
                            | "cargo clippy"
                            | "cargo check"
                            | "cargo build"
                            | "cargo test"
                            | "npm run check"
                            | "npm run test:unit"
                    )
                });
        }
        s.tool_chain = s.package_script
            && (line.contains("&&") || s.build_chain)
            && line.split("&&").all(|step| {
                let mut words = step.split_ascii_whitespace();
                words.next().is_some_and(project_tool)
                    && words.all(|arg| {
                        matches!(
                            arg,
                            "run"
                                | "sync"
                                | "--tsconfig"
                                | "./tsconfig.json"
                                | "--run"
                                | "--noEmit"
                                | "--check"
                                | "--watch=false"
                                | "."
                                | "--no-color"
                        )
                    })
            });
        self.shell_body(s, line, d);
        if s.tool_chain && !s.build_chain || s.build_chain && !s.package_script {
            self.paths.changes.push(s.cwd.clone());
        }
        self.paths.prior = self.paths.changes.len();
    }

    fn boundary(&self) -> (usize, usize, usize) {
        (
            self.paths.dependencies.len(),
            self.paths.changes.len(),
            self.report.effects.len(),
        )
    }
    fn check_pipeline(&mut self, start: (usize, usize, usize), stage: (usize, usize, usize)) {
        let a = &self.paths;
        if conflict(&a.dependencies[start.0..stage.0], &a.changes[stage.1..])
            || conflict(&a.dependencies[stage.0..], &a.changes[start.1..stage.1])
            || self.report.effects[stage.2..]
                .iter()
                .any(|e| matches!(e.kind, Execute | Downloaded))
            || self.report.effects.len() > stage.2
                && self.report.effects[start.2..stage.2]
                    .iter()
                    .any(|e| matches!(e.kind, Execute | Downloaded))
        {
            self.opaque("concurrent pipeline effects");
        }
    }
    // Parenthesized subshells inherit shell variables. New interpreters
    // receive only exported variables.
    fn shell_body(&mut self, s: &mut State, line: &str, d: usize) {
        if !self.spend(d) || line.len() > 65536 || line.contains('\0') {
            self.opaque("invalid shell input");
            return;
        }
        self.report.commands.push(line.into());
        // A complete literal here-document supplies stdin to one reader.
        // Leave expansions, additional statements and redirections opaque.
        let line = if s.shell == Posix {
            literal_document(line).unwrap_or(line)
        } else {
            line
        };
        let original = self.source.clone();
        self.source = line.into();
        let sh = s.shell;
        let interpreter = interpreter(s);
        let unknown = interpreter.is_none();
        let zsh = sh == Posix && matches!(interpreter, None | Some("zsh"));
        if sh == Posix
            && !line.is_ascii()
            && ["LC_ALL", "LC_CTYPE", "LANG"]
                .iter()
                .find_map(|key| s.env.get(*key).filter(|v| !v.is_empty()))
                .is_some_and(|locale| !compatible_locale(locale))
        {
            self.opaque("shell character encoding may change token boundaries")
        }
        let mut iter = line.chars().peekable();
        let mut quote = None;
        let mut w = Word::default();
        let mut args = vec![];
        let mut redirect = None;
        let mut piped = false;
        let mut pipeline = self.boundary();
        let mut stage = pipeline;
        let mut conditional = false;
        let mut any = false;
        let mut expanded_bytes = 0;
        while let Some(c) = iter.next() {
            if (c == '"' || c == '\'' && sh != Cmd) && (quote.is_none() || quote == Some(c)) {
                w.nonliteral_prefix |= !w.value.contains('=');
                quote = if quote.is_some() { None } else { Some(c) };
                w.started = true;
                continue;
            }
            let escape = match sh {
                Posix => '\\',
                Cmd => '^',
                PowerShell => '`',
            };
            if c == escape && quote != Some('\'') && !(sh == Cmd && quote.is_some()) {
                w.nonliteral_prefix |= !w.value.contains('=');
                if let Some(x) = iter.next() {
                    if x == '\n'
                        || sh == Posix && quote.is_some() && !matches!(x, '$' | '"' | '\\' | '`')
                    {
                        self.opaque("ambiguous escape")
                    }
                    w.started = true;
                    w.quoted_meta |= matches!(x, '*' | '?' | '[' | ']');
                    w.value.push(x)
                } else {
                    self.opaque("unfinished escape")
                }
                continue;
            }
            // zsh expands =program at the beginning of each colon-separated
            // component of an assignment value, before the variable is used.
            if zsh
                && quote.is_none()
                && c == '='
                && w.value.ends_with(['=', ':'])
                && assignment(&w.value)
                && w.value
                    .split_once('=')
                    .is_some_and(|(_, v)| v.is_empty() || v.ends_with(':'))
            {
                self.opaque("zsh equals expansion in assignment")
            }
            if zsh
                && ((quote.is_none()
                    && (c == '=' && (!w.started || iter.peek() == Some(&'('))
                        || c == '(' && (w.pattern || w.value.ends_with(['*', '?']))))
                    || (quote != Some('\'')
                        && c == '$'
                        && (iter.peek() == Some(&'=') || iter.clone().take(2).eq(['{', '(']))))
            {
                self.opaque("zsh expansion")
            }
            if c == '$' && sh != Cmd && quote != Some('\'') && iter.peek() != Some(&'(')
                || c == '%' && sh == Cmd
            {
                w.nonliteral_prefix |= !w.value.contains('=');
                // Exit status is numeric. Keep its spelling only for display,
                // never substitute a guessed value into a path or command.
                let status = iter.clone().take(3).eq(['{', '?', '}']);
                if sh == Posix
                    && (status || iter.peek() == Some(&'?'))
                    && args == ["echo"]
                    && redirect.is_none()
                    && !self.host.aliases.contains_key("echo")
                    && w.value.is_empty()
                    && iter
                        .clone()
                        .nth(if status { 3 } else { 1 })
                        .is_none_or(|c| c.is_ascii_whitespace() || c == ';' || c == '"')
                {
                    iter.nth(if status { 2 } else { 0 });
                    w.started = true;
                    w.value.push_str(if status { "${?}" } else { "$?" });
                    continue;
                }
                let mut name = String::new();
                let braced = sh != Cmd && iter.peek() == Some(&'{');
                if braced {
                    iter.next();
                }
                while iter.peek().is_some_and(|x| {
                    x.is_ascii_alphanumeric() || *x == '_' || sh == PowerShell && *x == ':'
                }) {
                    name.push(iter.next().unwrap())
                }
                // A colon can separate ordinary values. zsh also leaves
                // the letter suffixes :x and :Z literal.
                if zsh
                    && !braced
                    && iter.peek() == Some(&':')
                    && iter.clone().nth(1).is_some_and(|next| {
                        next == '&' || next.is_ascii_alphabetic() && !matches!(next, 'x' | 'Z')
                    })
                {
                    self.opaque("zsh parameter modifier")
                }
                if (braced && iter.next() != Some('}')) || (sh == Cmd && iter.next() != Some('%')) {
                    self.opaque("complex expansion")
                }
                if sh == PowerShell {
                    name = name.strip_prefix("env:").unwrap_or(&name).into()
                }
                let key = name.to_ascii_lowercase();
                if [
                    "key",
                    "credential",
                    "passwd",
                    "auth",
                    "token",
                    "password",
                    "secret",
                ]
                .iter()
                .any(|part| key.contains(part))
                    || key == "pat"
                    || key.ends_with("_pat")
                {
                    self.effect(Secret)
                }
                if let Some(v) = s.locals.get(&name).or_else(|| s.env.get(&name)) {
                    if sh == Cmd && v.contains(['&', '|', '^', '%', '<', '>', '"', '!'])
                        || quote.is_none() && v.contains([' ', '\t', '\n', '*', '?', '['])
                    {
                        self.opaque("unsafe expansion")
                    }
                    expanded_bytes += v.len();
                    if expanded_bytes > 65536 {
                        self.opaque("expansion limit");
                        return;
                    }
                    w.quoted_meta |= v.contains(['*', '?', '[', ']']);
                    w.value.push_str(v);
                    w.started = true
                } else {
                    self.opaque("unknown variable")
                }
                continue;
            }
            if c == '('
                && sh == Posix
                && quote.is_none()
                && w.value.ends_with(['@', '+', '?', '*', '!'])
            {
                if !s.globs.is_some_and(|g| g.extglob) || w.value.ends_with('!') {
                    self.opaque("unsupported extended glob")
                }
                w.pattern = true;
                w.value.push(c);
                for x in iter.by_ref() {
                    w.value.push(x);
                    if x == ')' {
                        break;
                    }
                }
                continue;
            }
            if c == '(' && (quote.is_none() || quote == Some('"') && w.value.ends_with('$')) {
                let sub = w.value.ends_with('$');
                if sub {
                    w.value.pop();
                    self.opaque("substitution result")
                }
                let mut body = String::new();
                let mut level = 1;
                for x in iter.by_ref() {
                    if x == '(' {
                        level += 1
                    }
                    if x == ')' {
                        level -= 1;
                        if level == 0 {
                            break;
                        }
                    }
                    body.push(x)
                }
                if level != 0 || sh != Posix || !sub && (w.started || !args.is_empty()) {
                    self.opaque("complex group")
                }
                // Only POSIX subshells and substitutions isolate state.
                self.shell_body(&mut s.clone(), &body, d + 1);
                any = true;
                continue;
            }
            if quote != Some('\'') && (sh == Posix && c == '`' || sh == Cmd && c == '!') {
                self.opaque("dynamic syntax")
            }
            if quote.is_none() {
                if c == '#' && sh != Cmd && !w.started {
                    while iter.peek().is_some_and(|x| *x != '\n') {
                        iter.next();
                    }
                    continue;
                }
                if c == '<' || c == '>' {
                    if redirect.is_some()
                        && w.started
                        && matches!(w.value.as_str(), "0" | "1" | "2")
                    {
                        self.opaque("ambiguous redirect")
                    }

                    if w.started && matches!(w.value.as_str(), "0" | "1" | "2") {
                        w = Word::default()
                    }
                    self.finish(s, &mut w, &mut args, &mut redirect);
                    if redirect.is_some() {
                        self.opaque("missing redirect")
                    }
                    if iter.peek() == Some(&'&') {
                        iter.next();
                        let descriptor: String = iter
                            .clone()
                            .take_while(|c| !c.is_whitespace() && !"|;&<>".contains(*c))
                            .collect();
                        if descriptor == "-"
                            || !descriptor.is_empty()
                                && descriptor.bytes().all(|b| b.is_ascii_digit())
                        {
                            for _ in descriptor.chars() {
                                iter.next();
                            }
                        } else {
                            self.opaque("ambiguous descriptor or file redirect");
                            redirect = Some(if c == '>' { Write } else { Read });
                        }
                        continue;
                    }
                    let doubled = iter.peek() == Some(&c);
                    if doubled {
                        iter.next();
                        if c == '<' {
                            self.opaque("here document")
                        }
                    }
                    if sh == Posix && c == '>' && iter.peek() == Some(&'|') {
                        if doubled {
                            self.opaque("shell-dependent append redirect")
                        }
                        iter.next();
                    } else if zsh && c == '>' && iter.peek() == Some(&'!') {
                        iter.next();
                        if unknown {
                            self.opaque("shell-dependent clobber redirect")
                        }
                    }
                    redirect = Some(if c == '<' { Read } else { Write });
                    any = true;
                    continue;
                }
                if c == '\r' && sh == Posix {
                    self.opaque("carriage return")
                }
                if c.is_whitespace() || matches!(c, ';' | '|' | '&') {
                    self.finish(s, &mut w, &mut args, &mut redirect);
                    if c.is_whitespace() && c != '\n' {
                        if !matches!(c, ' ' | '\t' | '\r') {
                            self.opaque("nonstandard whitespace")
                        }
                        continue;
                    }
                    if args.is_empty() && (piped || conditional) {
                        if c == '\n' {
                            continue;
                        }
                        self.opaque("empty conditional or pipeline stage")
                    }
                    let double = matches!(c, '|' | '&') && iter.peek() == Some(&c);
                    if double {
                        iter.next();
                    }
                    let pipe = c == '|' && !double;
                    if c == '&' && !double && sh != Cmd || c == ';' && sh == Cmd {
                        self.opaque("unsupported separator")
                    }
                    if redirect.take().is_some() {
                        self.opaque("missing redirect")
                    }
                    if !args.is_empty() {
                        let before = s.clone();
                        self.command(s, &args, d + 1);
                        if piped || pipe {
                            // zsh and Bash lastpipe can keep the final stage
                            // in the parent shell. Its execution mode is unknown.
                            if (sh != Posix || !pipe) && *s != before {
                                self.opaque("pipeline may change parent shell state")
                            }
                            *s = before
                        } else if *s != before
                            && (conditional || c == '|' || sh == Cmd && s.env != before.env)
                            && iter.peek().is_some()
                        {
                            self.opaque("branch-dependent shell state")
                        }
                        any = true;
                        args.clear()
                    } else if matches!(c, '|' | '&') && !any {
                        self.opaque("empty stage")
                    }
                    self.paths.prior = self.paths.changes.len();
                    if piped {
                        self.check_pipeline(pipeline, stage);
                    }
                    stage = self.boundary();
                    if !pipe {
                        pipeline = stage;
                    }
                    piped = pipe;
                    conditional = double;
                    continue;
                }
                if c == ')'
                    || c == '~' && (!w.started || w.value.ends_with(['=', ':']))
                    || sh == PowerShell && matches!(c, '@' | ',' | '{' | '}')
                    || sh == Posix
                        && c == '{'
                        && iter.peek() != Some(&'}')
                        && !(w.value.ends_with('@') && iter.clone().take(2).eq(['u', '}']))
                {
                    self.opaque("unsupported expansion")
                }
                if matches!(c, '*' | '?' | '[')
                    && !(c == '[' && !w.started && args.is_empty() && iter.peek() == Some(&' '))
                {
                    if sh == Posix {
                        w.pattern = true
                    } else {
                        self.opaque("native wildcard")
                    }
                }
            }
            w.started = true;
            w.quoted_meta |= quote.is_some() && matches!(c, '*' | '?' | '[' | ']');
            w.value.push(c);
            if w.value.len() > 65536 || args.len() > 1024 || self.report.ambiguous.len() > 64 {
                self.opaque("word limit");
                return;
            }
        }
        self.finish(s, &mut w, &mut args, &mut redirect);
        if quote.is_some()
            || redirect.is_some()
            || args.is_empty() && (!any || piped || conditional)
        {
            self.opaque("incomplete command")
        }
        if !args.is_empty() {
            self.command(s, &args, d + 1)
        }
        if piped {
            self.check_pipeline(pipeline, stage);
        }
        self.source = original
    }
    pub(super) fn command(&mut self, s: &mut State, args: &[String], d: usize) {
        if !self.spend(d)
            || args.is_empty()
            || args.len() > 1024
            || args.iter().map(String::len).sum::<usize>() > 65536
        {
            self.opaque("missing program");
            return;
        }
        let saved = std::mem::replace(&mut self.source, shell_words::join(args));
        self.report.commands.push(self.source.clone());
        if args.iter().any(|x| x.contains('\0')) {
            self.opaque("invalid argv")
        }
        self.dispatch(s, args, d);
        self.source = saved
    }
    fn cdpath_may_redirect(&self, s: &State, dir: &str) -> bool {
        let Some(paths) = s.locals.get("CDPATH").or_else(|| s.env.get("CDPATH")) else {
            return false;
        };
        for (i, entry) in paths.split(':').enumerate() {
            if i >= 64 {
                return true;
            }
            if matches!(entry, "" | ".") {
                continue;
            }
            // Only skip missing simple names in known local directories.
            if dir.contains(['/', '\\']) {
                return true;
            }
            let Ok(base) = dunce::canonicalize(s.cwd.join(entry)) else {
                return true;
            };
            if !self.roots.iter().any(|root| base.starts_with(root)) {
                return true;
            }
            match fs::symlink_metadata(base.join(dir)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                _ => return true,
            }
        }
        false
    }

    fn assign(&mut self, s: &mut State, key: &str, value: &str) {
        // Even a plain assignment can update an inherited exported variable
        // or persist after a POSIX special builtin.
        if LOCALE_VARIABLES.contains(&key) {
            if !compatible_locale(value) {
                self.opaque("unsupported locale encoding")
            }
        } else if !OUTPUT_VARIABLES.contains(&key) {
            self.opaque("unmodeled environment override")
        }
        s.env.insert(key.into(), value.into());
    }
    fn dispatch(&mut self, s: &mut State, args: &[String], d: usize) {
        let (program, tail) = args.split_first().unwrap();
        let prefix = s.shell == Posix && program.contains('=') && !program.starts_with('-');
        let lower = program.to_ascii_lowercase();
        let name = if prefix {
            program.as_str()
        } else if self.host.platform == Platform::Windows || s.shell != Posix {
            lower.strip_suffix(".exe").unwrap_or(&lower)
        } else if self.host.platform == Platform::Bsd && program != &lower {
            // The volume may fold external names, but aliases and builtins
            // still use exact spelling. A folded identity alone proves neither.
            if self.probe_depth != Some(d) {
                self.opaque("case-dependent command lookup");
            }
            &lower
        } else {
            program
        };
        if name == "." && s.shell == Posix && tail.is_empty() {
            self.unknown("missing source script");
            return;
        }
        if matches!(self.host.lookup, Lookup::Session { .. })
            && s.shell == Posix
            && matches!(name, "export" | "declare" | "set" | "command" | "builtin")
            && !self.verified(s, name)
        {
            self.unknown("unverified shell builtin")
        }
        let exports = match (s.shell, name, tail) {
            (Posix, "export", args) => Some(args),
            (Posix, "declare", [flag, args @ ..]) if flag == "-x" => Some(args),
            (Cmd, "set", [_]) => Some(tail),
            _ => None,
        };
        if let Some(vars) = exports {
            if vars.is_empty() {
                self.effect(Secret)
            }
            for var in vars {
                if let Some((key, value)) = var.split_once('=') {
                    self.assign(s, key, value);
                    s.assignments += 1;
                } else {
                    self.opaque("unsupported environment assignment")
                }
            }
            return;
        }
        if s.shell == Posix
            && matches!(
                name,
                "." | "declare"
                    | "typeset"
                    | "local"
                    | "readonly"
                    | "unset"
                    | "source"
                    | "alias"
                    | "unalias"
                    | "pushd"
                    | "popd"
                    | "read"
                    | "trap"
                    | "enable"
                    | "hash"
            )
        {
            self.opaque("unmodeled shell state change");
            return;
        }
        if name == "env" && !self.verified(s, name) {
            self.unknown("unverified wrapper")
        }
        if name == "env" || prefix {
            let mut child = s.clone();
            let mut rest = if name == "env" { tail } else { args };
            if name == "env" {
                child.interpreter = None;
                while let Some(flag) = rest.first().filter(|x| x.starts_with('-')) {
                    rest = &rest[1..];
                    match flag.as_str() {
                        "--" => break,
                        "-u" | "--unset" => {
                            if let Some(key) = rest.first() {
                                child.env.remove(key);
                                if !OUTPUT_VARIABLES.contains(&key.as_str())
                                    && !LOCALE_VARIABLES.contains(&key.as_str())
                                {
                                    self.opaque("unmodeled environment removal")
                                }
                                rest = &rest[1..]
                            } else {
                                self.unknown("missing option value")
                            }
                        }
                        flag if flag == "--split-string"
                            || flag.starts_with('-')
                                && !flag.starts_with("--")
                                && flag.contains('S') =>
                        {
                            if flag
                                .split_once('S')
                                .is_some_and(|(opts, _)| opts.contains('i'))
                            {
                                child.env.clear()
                            }
                            self.opaque("env split-string semantics");
                            let attached =
                                flag.split_once('S').map(|v| v.1).filter(|v| !v.is_empty());
                            if let Some(text) =
                                attached.or_else(|| rest.first().map(String::as_str))
                            {
                                if let Ok(mut expanded) = shell_words::split(text) {
                                    expanded.extend_from_slice(if attached.is_some() {
                                        rest
                                    } else {
                                        &rest[1..]
                                    });
                                    expanded.insert(0, "env".into());
                                    self.command(&mut child, &expanded, d + 1)
                                }
                            }
                            return;
                        }
                        "-C" | "--chdir" => {
                            if let Some(dir) = rest.first() {
                                child.cwd = self.path(&child, Read, dir);
                                rest = &rest[1..]
                            } else {
                                self.unknown("missing option value")
                            }
                        }
                        "-i" | "--ignore-environment" => {
                            child.env.clear();
                            self.opaque("empty lookup environment")
                        }
                        _ => self.option(&child, flag),
                    }
                }
            }
            let plain = name != "env" && rest.iter().all(|word| assignment(word));
            // Expansion has already happened in the parent. Only exempt a
            // temporary glob setting for the external reader itself.
            let cat_prefix = name != "env"
                && matches!(rest,[_,cmd,..] if cmd=="cat")
                && !self.host.aliases.contains_key("cat")
                && self.project_bin(s, "cat").is_none();
            while let Some((key, value)) = rest.first().and_then(|v| v.split_once('=')) {
                // Single lowercase letters avoid special names such as zsh's
                // path and cdpath. CDPATH has explicit lookup rules above.
                if plain
                    && !s.env.contains_key(key)
                    && (key == "CDPATH" || key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase())
                {
                    child.locals.insert(key.into(), value.into());
                } else if !(cat_prefix && key == "GLOBIGNORE") {
                    self.assign(&mut child, key, value);
                }
                rest = &rest[1..]
            }
            if rest.is_empty() {
                if name == "env" {
                    self.effect(Secret)
                } else {
                    child.assignments += 1;
                    *s = child
                }
                return;
            }

            // A prefix assignment is temporary, but a builtin may have
            // persistent side effects beyond the assigned variables.
            let before = child.clone();
            self.command(&mut child, rest, d + 1);
            if name != "env" && child != before {
                self.opaque("stateful builtin under environment override")
            }
            return;
        }
        if s.shell == Posix
            && matches!(
                name,
                "if" | "then" | "else" | "elif" | "while" | "until" | "do" | "!"
            )
        {
            if name != "!" {
                self.opaque("conditional shell state")
            }
            if !tail.is_empty() {
                self.command(s, tail, d + 1)
            } else {
                self.opaque("missing conditional command")
            }
            return;
        }
        if self.host.platform == Platform::Windows
            && ["exe", "bat", "cmd", "com"]
                .iter()
                .any(|ext| s.cwd.join(format!("{name}.{ext}")).exists())
        {
            self.opaque("local executable shadows program")
        }
        if let Some(alias) = self.host.aliases.get(name) {
            if alias.contains([';', '|', '&', '>', '<', '$', '\n', '`']) {
                self.opaque("nonliteral shell alias")
            }
            if let Ok(mut expanded) = shell_words::split(alias) {
                expanded.extend_from_slice(tail);
                self.command(s, &expanded, d + 1)
            } else {
                self.opaque("invalid alias")
            }
            return;
        }
        if let Some(bin) = self.project_bin(s, name) {
            if matches!(self.host.lookup, Lookup::Session { .. })
                && !(s.package_script
                    && project_tool(name)
                    && self.host.platform != Platform::Windows
                    && project_executable(&bin)
                    && bin.starts_with(&s.cwd)
                    && dunce::canonicalize(&bin).is_ok_and(|p| p.starts_with(&s.cwd)))
            {
                self.unknown("project-local executable")
            }
            if matches!(
                name,
                "cd" | "chdir"
                    | "set-location"
                    | "command"
                    | "time"
                    | "exec"
                    | "builtin"
                    | "shopt"
                    | "setopt"
                    | "unsetopt"
                    | "export"
                    | "set"
            ) {
                self.opaque("ambiguous builtin lookup")
            }
            self.path(s, Execute, bin);
            self.local_tool(s, tail);
            if !s.tool_chain {
                self.paths.changes.push(s.cwd.clone());
            }
            return;
        }
        if s.shell == Posix && name == "set" {
            if tail.is_empty() {
                self.effect(Secret)
            } else if !error_options(tail) {
                self.opaque("unsupported shell options")
            }
            return;
        }
        if s.shell == Posix {
            match (name, tail) {
                ("command", [flag, rest @ ..]) if matches!(flag.as_str(), "-v" | "-V") => {
                    let names = if rest.first().is_some_and(|v| v == "--") {
                        &rest[1..]
                    } else {
                        rest
                    };
                    if !names.is_empty() && names.iter().all(|v| !v.starts_with('-')) {
                        return;
                    }
                }
                ("builtin", [cmd, ..]) if matches!(cmd.as_str(), "set" | "command") => {
                    if self.host.aliases.contains_key(cmd) {
                        self.opaque("ambiguous builtin lookup")
                    }
                    self.command(s, tail, d + 1);
                    return;
                }
                _ => {}
            }
        }
        let tail = match (s.shell, name, tail) {
            (Posix, "cd", [opt, dir]) if matches!(opt.as_str(), "--" | "-L" | "-P") => {
                std::slice::from_ref(dir)
            }
            _ => tail,
        };
        let verified = self.verified(s, name);
        if !verified {
            self.unknown("unverified program");
            if program.contains(['/', '\\']) {
                let file = self.path(s, Execute, program);
                self.contents(&file);
            }
        }
        match name {
            "shopt" | "setopt" | "unsetopt" if s.shell == Posix => {
                if !verified {
                    self.opaque("unverified option builtin");
                    s.globs = None
                }
                self.glob_setting(s, name, tail)
            }
            "cd" | "set-location" | "chdir" if tail.len() == 1 => {
                // POSIX tests the first component before normalizing the path.
                // A hidden name still participates in directory search.
                if s.shell == Posix
                    && !matches!(tail[0].split('/').next(), Some("" | "." | ".."))
                    && self.cdpath_may_redirect(s, &tail[0])
                {
                    self.opaque("CDPATH lookup")
                }
                let dir = self.path(s, Read, &tail[0]);
                if !dir.is_dir() || tail[0].starts_with('-') {
                    self.opaque("uncertain cwd")
                }
                if s.shell == Posix {
                    s.env
                        .insert("OLDPWD".into(), s.cwd.to_string_lossy().into_owned());
                    s.env
                        .insert("PWD".into(), dir.to_string_lossy().into_owned());
                }
                s.cwd = dir
            }
            "sh" | "bash" | "zsh" | "pwsh" | "powershell" | "cmd" => {
                let mut child = s.clone();
                child.globs = None;
                child.interpreter = verified.then(|| PathBuf::from(name));
                child.shell = match name {
                    "cmd" => Cmd,
                    "pwsh" | "powershell" => PowerShell,
                    _ => Posix,
                };
                if tail.len() == 2
                    && matches!(
                        (child.shell, tail[0].as_str()),
                        (Cmd, "/c")
                            | (PowerShell, "-Command" | "-command" | "-c")
                            | (Posix, "-c" | "-lc")
                    )
                {
                    if child.shell == Posix && !matches!(tail[0].as_str(), "-c" | "-lc") {
                        self.unknown("unknown shell option")
                    }
                    if tail[0] == "-lc" {
                        self.opaque("login scripts")
                    }
                    self.text(&mut child, &tail[1], d + 1)
                } else {
                    self.opaque("opaque interpreter");
                    self.effect(Downloaded)
                }
            }
            "nice" | "stdbuf" | "setsid" | "coproc" | "call" | "saps" | "exec" | "command"
            | "builtin" | "time" | "timeout" | "nohup" | "xargs" | "start-process" | "start" => {
                let mut rest = tail;
                if matches!(
                    name,
                    "coproc" | "call" | "saps" | "xargs" | "start-process" | "start" | "nohup"
                ) {
                    self.opaque("wrapper input, output or process lookup")
                }
                while let Some(flag) = rest
                    .first()
                    .filter(|x| x.starts_with('-') || name == "start" && x.starts_with('/'))
                {
                    rest = &rest[1..];
                    match flag.as_str() {
                        "--" => break,
                        "-o" | "-e" | "-i" if name == "stdbuf" => {
                            rest = rest.get(1..).unwrap_or_default()
                        }
                        "-p" if name == "time" && flag == "-p" => {}
                        "-filepath" if matches!(name, "start-process" | "saps") => {}
                        "-0" if name == "xargs" => {}
                        "-n" | "-i" | "-s" | "-k" | "-a" => {
                            self.opaque("wrapper option");
                            rest = rest.get(1..).unwrap_or_default()
                        }
                        _ => self.opaque("unknown wrapper option"),
                    }
                }
                if name == "timeout"
                    || name == "start" && rest.first().is_some_and(String::is_empty)
                {
                    rest = rest.get(1..).unwrap_or_default()
                }
                if matches!(name, "command" | "time" | "builtin" | "exec") {
                    if s.shell != Posix
                        || rest.first().is_some_and(|v| {
                            self.host.aliases.contains_key(v)
                                || name != "time"
                                    && (matches!(v.as_str(), "time" | "!") || v.contains('='))
                        })
                    {
                        self.opaque("uncertain wrapper command lookup")
                    }
                    // Shell prefixes are not child-process boundaries.
                    let before = s.clone();
                    self.command(s, rest, d + 1);
                    if name == "exec" && *s != before {
                        self.opaque("exec of a stateful builtin")
                    }
                } else if matches!(name, "start-process" | "saps")
                    && rest
                        .get(1)
                        .is_some_and(|x| x.eq_ignore_ascii_case("-ArgumentList"))
                {
                    let mut words = rest.to_vec();
                    words.remove(1);
                    self.command(&mut s.clone(), &words, d + 1)
                } else {
                    self.command(&mut s.clone(), rest, d + 1)
                }
            }
            "su" => {
                self.effect(Privilege);
                if let Some(pair) = tail
                    .windows(2)
                    .find(|p| matches!(p[0].as_str(), "-c" | "--command"))
                {
                    self.text(&mut s.clone(), &pair[1], d + 1)
                }
            }
            "pkexec" | "sudo" | "doas" | "runas" => {
                self.effect(Privilege);
                self.command(&mut s.clone(), tail, d + 1)
            }
            "git" => self.git(s, tail, d),
            "npm" | "pnpm" | "yarn" | "bun" => self.package(s, name, tail, d),
            _ => self.profile(s, name, tail, d),
        }
    }
}

impl Scan<'_> {
    fn project_bin(&mut self, s: &State, name: &str) -> Option<PathBuf> {
        // Session PATH lookup also checks empty directories before a match.
        if !s.package_script && matches!(self.host.lookup, Lookup::Session { .. }) {
            return None;
        }
        if name.contains(['/', '\\']) {
            let p = s.cwd.join(name);
            return (p.is_file() && p.parent()?.ends_with("node_modules/.bin")).then_some(p);
        }
        let dirs = s
            .cwd
            .ancestors()
            .filter(|_| s.package_script)
            .map(|p| p.join("node_modules/.bin"))
            .chain(
                s.env
                    .get("PATH")
                    .into_iter()
                    .flat_map(std::env::split_paths),
            );
        for dir in dirs {
            let dir = s.cwd.join(dir);
            for file in [name.to_owned(), format!("{name}.cmd")] {
                let p = dir.join(file);
                self.depend(&p);
                if p.is_file() {
                    return dir.ends_with("node_modules/.bin").then_some(p);
                }
            }
        }
        None
    }
    fn local_tool(&mut self, s: &State, args: &[String]) {
        let mut write = false;
        for arg in args {
            match arg.as_str() {
                "--fix" | "--write" => write = true,
                "--tsconfig" | "--config" | "--project" | "--workspace" | "--no-emit"
                | "--check" | "--noEmit" | "--run" | "--watch=false" | "--pretty"
                | "--no-color" | "--coverage" | "--" => {}
                _ if arg.starts_with('-') => self.option(s, arg),
                _ if arg.contains("://") => self.effect(Network),
                _ => {
                    self.path(s, Read, arg);
                }
            }
        }
        if write {
            self.path(s, Write, ".");
        }
    }
}

#[cfg(unix)]
pub(super) fn project_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(super) fn project_executable(_: &Path) -> bool {
    false
}
