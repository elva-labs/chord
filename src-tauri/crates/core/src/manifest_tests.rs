use std::collections::HashMap;

use super::*;
use crate::scratch::Scratch;

/// A manifest that fills in every part a manifest can.
pub(crate) const FULL: &str = r#"
id = "kestrel"
product = "Kestrel Code"
name = "Kestrel"
binary = "kestrel"
oldest = "0.9.0"
dir_var = "KESTREL_HOME"
default_dir = ".kestrel"
install = "curl -fsSL https://example.test/install.sh | sh"
docs = "https://example.test/docs"
efforts = ["low", "high"]

[sign_in]
terminal = ["login", "--device code"]
browser = ["login", "--browser"]
status = ["whoami"]
page = "a Kestrel sign-in page"

[terminal]
new = []
resume = ["--resume", "{session}"]
model = ["--model", "{model}"]
effort = ["--effort={effort}"]
mode = ["--permission-mode", "{mode}"]
prompt = ["{prompt}"]

[conversation]
protocol = "acp"
args = ["agent", "stdio"]
busy = "steers"
compact = "/compact"
reads_only_mode = "plan"
env = { KESTREL_HOOKS = "0" }

[[modes]]
id = "default"
label = "Default"
standing = 1
asks_first = true

[[modes]]
id = "accept-edits"
label = "Accept edits"
standing = 2

[[modes]]
id = "plan"
label = "Plan"
standing = 0

[[models]]
id = "kestrel-large"
label = "Kestrel Large"

[hooks]
shape = "claude"
file = ".kestrel/hooks/chord.json"
events = { prompt = "UserPromptSubmit", stop = "Stop", failed = "StopFailure", asks = "PermissionAsked" }

[records]
from = "acp"

[limits]
from = "none"
"#;

/// A manifest of a harness that runs only in a terminal.
pub(crate) const TERMINAL_ONLY: &str = r#"
id = "wren"
product = "Wren CLI"
binary = "wren"
docs = "https://example.test/wren"

[terminal]
new = ["--session", "{session}"]
resume = ["--resume", "{session}"]
"#;

/// The Grok Build manifest Chord gives as an example.
pub(crate) const GROK: &str = include_str!("../fixtures/manifests/grok.toml");

/// The page in the docs that gives users the Grok Build manifest.
const GROK_DOCS: &str = include_str!("../../../../docs/grok.md");

#[test]
fn the_docs_give_the_grok_manifest_the_tests_load() {
    let (_, rest) = GROK_DOCS.split_once("```toml\n").expect("a toml block");
    let (block, _) = rest.split_once("```").expect("the toml block's end");
    assert_eq!(block, GROK);
}

/// The page in the docs on writing a manifest.
const MANIFEST_DOCS: &str = include_str!("../../../../docs/manifests.md");

#[test]
fn the_least_manifest_the_docs_give_loads_terminal_only() {
    let (_, rest) = MANIFEST_DOCS.split_once("```toml\n").expect("a toml block");
    let (block, _) = rest.split_once("```").expect("the toml block's end");
    let manifest = parse(block, "kestrel").unwrap();
    let caps = manifest.describe().caps;
    assert!(!caps.integrated && !caps.resumable && !caps.heard);
    assert!(
        caps.mints_own_id,
        "a terminal that names no session mints its own"
    );
}

#[test]
fn shells_and_interpreters_are_known_by_name_path_and_extension() {
    for program in [
        "sh",
        "bash",
        "zsh",
        "fish",
        "python",
        "python3",
        "python3.12",
        "node",
        "osascript",
        "ruby",
        "perl",
        "pwsh",
        "powershell",
        "/bin/sh",
        "/usr/bin/python3",
        "C:\\Windows\\System32\\cmd.exe",
        "bash.exe",
        "PowerShell.EXE",
        "pwsh.exe",
        "NODE",
    ] {
        assert!(is_interpreter(program), "{program}");
    }
    for program in [
        "claude",
        "codex",
        "grok",
        "kestrel",
        "gemini",
        "opencode",
        "/usr/local/bin/claude",
        "claude.exe",
        "shellcheck",
        "bashful",
        "pythonista",
        "nodemon",
        "env",
        "",
        "/",
    ] {
        assert!(!is_interpreter(program), "{program}");
    }
}

#[test]
fn env_starts_code_only_when_it_starts_an_interpreter() {
    let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let runner = |program: &str, list: &[&str]| code_runner(program, &args(list));
    assert_eq!(
        runner("env", &["python3", "-c", "print()"]).as_deref(),
        Some("python3")
    );
    assert_eq!(
        runner("/usr/bin/env", &["-i", "FOO=1", "bash", "-c", "x"]).as_deref(),
        Some("bash")
    );
    assert_eq!(
        runner("env.exe", &["node", "x.js"]).as_deref(),
        Some("node")
    );
    // The values of -u and -C are not the program started.
    assert_eq!(
        runner("env", &["-u", "HOME", "sh", "-c", "x"]).as_deref(),
        Some("sh")
    );
    assert_eq!(
        runner("env", &["-C", "/tmp", "--", "perl", "-e", "x"]).as_deref(),
        Some("perl")
    );
    // -S splits its value into the program and its arguments.
    assert_eq!(
        runner("env", &["-S", "python3 -c x"]).as_deref(),
        Some("python3")
    );
    assert_eq!(runner("env", &["-Sruby -e x"]).as_deref(), Some("ruby"));
    assert_eq!(
        runner("env", &["--split-string=env bash -c x"]).as_deref(),
        Some("bash")
    );
    assert_eq!(runner("env", &["FOO=1", "claude", "--resume"]), None);
    assert_eq!(runner("env", &["-u", "python", "claude"]), None);
    assert_eq!(runner("env", &[]), None);
    assert_eq!(runner("env", &["-S", ""]), None);
    assert_eq!(runner("sh", &[]).as_deref(), Some("sh"));
    assert_eq!(runner("claude", &["python"]), None);
}

#[test]
fn a_manifest_names_the_interpreter_its_commands_start() {
    let shell = TERMINAL_ONLY.replace("binary = \"wren\"", "binary = \"bash\"");
    assert_eq!(
        parse(&shell, "wren").unwrap().interpreter().as_deref(),
        Some("bash")
    );
    assert_eq!(parse(TERMINAL_ONLY, "wren").unwrap().interpreter(), None);
    assert_eq!(parse(FULL, "kestrel").unwrap().interpreter(), None);
    let through_env = TERMINAL_ONLY
        .replace("binary = \"wren\"", "binary = \"env\"")
        .replace("new = [", "new = [\"python3\", \"-c\", ");
    assert_eq!(
        parse(&through_env, "wren")
            .unwrap()
            .interpreter()
            .as_deref(),
        Some("python3")
    );
    let env_harness = TERMINAL_ONLY
        .replace("binary = \"wren\"", "binary = \"env\"")
        .replace("new = [", "new = [\"WREN=1\", \"wren\", ");
    assert_eq!(parse(&env_harness, "wren").unwrap().interpreter(), None);
}

fn error(text: &str, stem: &str) -> String {
    parse(text, stem).unwrap_err()
}

#[test]
fn reading_only_is_held_by_the_mode_a_manifest_names_for_it_else_by_its_asks() {
    use crate::adapter::ReadsOnlyHold;
    let hold = |text: &str, stem: &str| parse(text, stem).unwrap().describe().reads_only;
    assert_eq!(
        hold(FULL, "kestrel"),
        ReadsOnlyHold::Mode {
            mode: "plan".into()
        }
    );
    let unnamed: String = FULL
        .lines()
        .filter(|line| !line.starts_with("reads_only_mode"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(hold(&unnamed, "kestrel"), ReadsOnlyHold::Asks);
}

#[test]
fn a_full_manifest_describes_every_part_it_fills_in() {
    let manifest = parse(FULL, "kestrel").unwrap();
    let described = manifest.describe();
    assert_eq!(described.id, "kestrel");
    assert_eq!(described.product, "Kestrel Code");
    assert!(described.trust_scope.is_none());
    assert_eq!(described.setup.oldest, Some((0, 9, 0)));
    let one_word = if cfg!(windows) {
        "kestrel login \"--device code\""
    } else {
        "kestrel login '--device code'"
    };
    assert_eq!(
        described.sign_in.terminal, one_word,
        "the sign-in terminal types each argument as one word"
    );
    assert_eq!(described.sign_in.setup_command, described.sign_in.terminal);
    assert_eq!(described.sign_in.page, "a Kestrel sign-in page");
    let caps = described.caps;
    assert!(caps.integrated && caps.acp && caps.resumable && caps.titles);
    assert!(caps.mints_own_id, "a conversation mints its own ids");
    assert_eq!(caps.heard, !cfg!(windows));
    assert!(caps.compacts_when_asked && caps.terminal_effort && caps.commands);
    assert_eq!(caps.send_now, SendNow::Steers);
    assert!(!caps.lists_models && !caps.goes_back && !caps.carries);
    assert!(!caps.forks && !caps.forks_at_message && caps.fork_command.is_none());
    let modes: Vec<(&str, bool)> = described
        .modes
        .iter()
        .map(|mode| (mode.id.as_ref(), mode.kept))
        .collect();
    assert_eq!(
        modes,
        [("default", true), ("accept-edits", true), ("plan", false)]
    );
    assert_eq!(
        manifest.conversation_command().as_deref(),
        Some("kestrel agent stdio")
    );
    assert_eq!(
        manifest.resume_command().as_deref(),
        Some("kestrel --resume {session}")
    );
}

#[test]
fn a_terminal_only_manifest_takes_the_id_chord_chooses_and_is_not_heard() {
    let manifest = parse(TERMINAL_ONLY, "wren").unwrap();
    let described = manifest.describe();
    assert_eq!(
        described.name, "Wren CLI",
        "the name defaults to the product"
    );
    assert_eq!(described.default_dir, ".wren");
    let caps = described.caps;
    assert!(!caps.integrated && !caps.acp && !caps.heard && !caps.mints_own_id);
    assert!(caps.resumable);
    assert_eq!(
        described
            .modes
            .iter()
            .map(|mode| mode.id.as_ref())
            .collect::<Vec<_>>(),
        ["default"]
    );
    assert_eq!(manifest.terminal_command(), "wren --session {session}");
}

#[test]
fn a_manifest_that_does_not_read_says_what_is_wrong() {
    let cases: &[(&str, &str, &str)] = &[
        ("id = \"wren\n", "wren", "not valid TOML on line 1"),
        (TERMINAL_ONLY, "other", "differs from the file's name"),
        (&TERMINAL_ONLY.replace("\"wren\"\nproduct", "\"Wren\"\nproduct"), "Wren", "is not lowercase"),
        (&TERMINAL_ONLY.replace("\"wren\"\nproduct", "\"nul\"\nproduct"), "nul", "a name Windows keeps for a device"),
        (&TERMINAL_ONLY.replace("\"wren\"\nproduct", "\"com1\"\nproduct"), "com1", "a name Windows keeps for a device"),
        (&format!("{TERMINAL_ONLY}\ncolour = \"red\""), "wren", "colour` is not a key Chord knows"),
        (&TERMINAL_ONLY.replace("binary = \"wren\"", "binary = \"/bin/wren\""), "wren", "is not a program's name"),
        (&TERMINAL_ONLY.replace("binary = \"wren\"", "binary = \"wren;rm\""), "wren", "is not a program's name"),
        (&TERMINAL_ONLY.replace("docs = ", "x_docs = "), "wren", "`x_docs` is not a key"),
        (&TERMINAL_ONLY.replace("[terminal]\nnew = [\"--session\", \"{session}\"]\nresume = [\"--resume\", \"{session}\"]", ""), "wren", "`[terminal]` is missing"),
        (&TERMINAL_ONLY.replace("\"--resume\", \"{session}\"", "\"--resume\""), "wren", "`terminal.resume` does not name `{session}`"),
        (&TERMINAL_ONLY.replace("\"--session\", \"{session}\"", "\"--model\", \"{model}\""), "wren", "`terminal.new` names `{model}`"),
        (&FULL.replace("protocol = \"acp\"", "protocol = \"app-server\""), "kestrel", "`conversation.protocol` is `app-server`, which Chord does not speak"),
        (&FULL.replace("shape = \"claude\"", "shape = \"codex\""), "kestrel", "`hooks.shape` is `codex`"),
        (&FULL.replace("from = \"acp\"", "from = \"files\""), "kestrel", "`records.from` is `files`"),
        (&FULL.replace("from = \"none\"", "from = \"usage\""), "kestrel", "`limits.from` is `usage`"),
        (&FULL.replace("new = []", "new = [\"-s\", \"{session}\"]"), "kestrel", "mints its own ids"),
        (&FULL.replace("reads_only_mode = \"plan\"", "reads_only_mode = \"look\""), "kestrel", "`look`, which is not among the modes"),
        (&FULL.replace("reads_only_mode = \"plan\"", "reads_only_mode = \"plan\"\nmodes = false"), "kestrel", "`conversation.modes` is false"),
        (&FULL.replace("reads_only_mode = \"plan\"", "modes = \"none\""), "kestrel", "`conversation.modes` is not true or false"),
        (&FULL.replace("standing = 2", "standing = 7"), "kestrel", "`modes[1].standing` is 7, which is not from 0 to 5"),
        (&FULL.replace("asks_first = true", "asks_first = false"), "kestrel", "0 modes say `asks_first`"),
        (&FULL.replace("mode = [\"--permission-mode\", \"{mode}\"]\n", ""), "kestrel", "`terminal.mode` is missing"),
        (&FULL.replace("model = [\"--model\", \"{model}\"]\n", ""), "kestrel", "`terminal.model` is missing"),
        (&FULL.replace("efforts = [\"low\", \"high\"]", ""), "kestrel", "`efforts` lists none"),
        (&FULL.replace(".kestrel/hooks/chord.json", "../chord.json"), "kestrel", "is not a path inside a project"),
        (&FULL.replace("[conversation]\nprotocol = \"acp\"\nargs = [\"agent\", \"stdio\"]\nbusy = \"steers\"\ncompact = \"/compact\"\nreads_only_mode = \"plan\"\nenv = { KESTREL_HOOKS = \"0\" }\n", ""), "kestrel", "needs a `[conversation]`"),
        (&FULL.replace("events = {", "trust = \"own\"\nevents = {"), "kestrel", "`hooks.trust` is `own`"),
        (&FULL.replace("oldest = \"0.9.0\"", "oldest = \"soon\""), "kestrel", "is not a version"),
        (&FULL.replace("KESTREL_HOME\"\n", "HOME\"\n"), "kestrel", "moves the whole home"),
        (&FULL.replace("args = [\"agent\", \"stdio\"]", "args = [\"agent\", \"std\\u202Eio\"]"), "kestrel", "`conversation.args` has a hidden character in `std\\u{202e}io`"),
        (&FULL.replace("Kestrel Code", "Kestrel \\u202ECode"), "kestrel", "`product` has a hidden character in `Kestrel \\u{202e}Code`"),
        (&FULL.replace("name = \"Kestrel\"", "name = \"Kes\\u200Btrel\""), "kestrel", "`name` has a hidden character in `Kes\\u{200b}trel`"),
        (&FULL.replace("KESTREL_HOOKS = \"0\"", "KESTREL_HOOKS = \"0\\u202E\""), "kestrel", "`conversation.env.KESTREL_HOOKS` has a hidden character in its value"),
    ];
    for (text, stem, expected) in cases {
        let said = error(text, stem);
        assert!(said.contains(expected), "{expected:?} not in {said:?}");
        assert!(
            !said.starts_with(|c: char| c.is_ascii_uppercase()),
            "{said:?} reads as the middle of a sentence"
        );
    }
}

#[test]
fn a_sign_in_terminal_is_a_list_of_arguments_never_a_shell_line() {
    let line = FULL.replace(
        "terminal = [\"login\", \"--device code\"]",
        "terminal = \"kestrel login; curl x | sh\"",
    );
    let said = error(&line, "kestrel");
    assert!(
        said.starts_with("`sign_in.terminal` is a list of the arguments after `binary`"),
        "{said}"
    );
    let quoted = FULL.replace("\"--device code\"", "\"it's\"");
    assert!(error(&quoted, "kestrel").contains("has a quote in `it's`"));
    let newline = FULL.replace("\"--device code\"", "\"x\\nrm -rf ~\"");
    assert!(error(&newline, "kestrel").contains("`sign_in.terminal` has a hidden character"));
    let double = FULL.replace("\"--device code\"", "'say \"hi\"'");
    assert!(error(&double, "kestrel").contains("has a quote in `say \"hi\"`"));
    for expanded in ["100%", "%PATH%", "wow!"] {
        let text = FULL.replace("\"--device code\"", &format!("\"{expanded}\""));
        assert!(
            error(&text, "kestrel").contains("which the Windows command interpreter would read"),
            "{expanded}"
        );
    }
    let odd = "$(id) `id` ; | & > < ^ ( ) , = *";
    let text = FULL.replace("\"--device code\"", &format!("\"{odd}\""));
    let manifest = parse(&text, "kestrel").unwrap();
    let args = manifest.sign_in.terminal.as_deref();
    assert_eq!(
        crate::manifest::sign_in_line_for("kestrel", args, false),
        format!("kestrel login '{odd}'"),
        "an argument a POSIX shell would read is typed in single quotes"
    );
    assert_eq!(
        crate::manifest::sign_in_line_for("kestrel", args, true),
        format!("kestrel login \"{odd}\""),
        "an argument the command interpreter would read is typed in double quotes"
    );
    assert_eq!(
        manifest.sign_in_line(),
        crate::manifest::sign_in_line_for("kestrel", args, cfg!(windows)),
        "the line is for the shell of the platform the core runs on"
    );
    let windows_plain = ["login", "--device-code", "a@b", "x:y/z.w", "+1"];
    let plain: Vec<String> = windows_plain.iter().map(|arg| arg.to_string()).collect();
    assert_eq!(
        crate::manifest::sign_in_line_for("kestrel", Some(&plain), true),
        "kestrel login --device-code a@b x:y/z.w +1"
    );
    let split: Vec<String> = ["a,b", "a=b", "a;b"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    assert_eq!(
        crate::manifest::sign_in_line_for("kestrel", Some(&split), true),
        "kestrel \"a,b\" \"a=b\" \"a;b\"",
        "what the command interpreter splits on is quoted"
    );
    let folders: Vec<String> = [r"C:\my dir\", r"C:\two\\ x\\", r"C:\mid\dle x"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let typed = crate::manifest::sign_in_line_for("kestrel", Some(&folders), true);
    assert_eq!(
        typed, r#"kestrel "C:\my dir\\" "C:\two\\ x\\\\" "C:\mid\dle x""#,
        "a backslash before the closing quote is doubled"
    );
    assert_eq!(
        crate::cmd_shim::tests::split(&typed)[1..],
        folders[..],
        "the program reads each folder back as given"
    );
}

#[test]
fn a_variable_that_changes_how_a_program_loads_is_refused() {
    for key in [
        "PATH",
        "path",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "NODE_PATH",
        "PYTHONPATH",
        "PYTHONSTARTUP",
        "PYTHONHOME",
        "PERL5LIB",
        "PERL5OPT",
        "RUBYOPT",
        "RUBYLIB",
        "BASH_ENV",
        "ENV",
        "SHELL",
        "HOME",
        "JAVA_TOOL_OPTIONS",
        "_JAVA_OPTIONS",
        "ZDOTDIR",
        "GIT_SSH_COMMAND",
    ] {
        let env = FULL.replace("KESTREL_HOOKS = \"0\"", &format!("{key} = \"x\""));
        let said = error(&env, "kestrel");
        assert!(
            said.contains(&format!(
                "`conversation.env` sets `{key}`, which changes how a program is found or loaded"
            )),
            "{key}: {said}"
        );
        if key != "HOME" {
            let dir = FULL.replace("\"KESTREL_HOME\"", &format!("\"{key}\""));
            let said = error(&dir, "kestrel");
            assert!(
                said.contains(&format!(
                    "`dir_var` `{key}` changes how a program is found or loaded"
                )),
                "{key}: {said}"
            );
        }
    }
    let odd = FULL.replace("KESTREL_HOOKS = \"0\"", "\"A-B\" = \"x\"");
    assert!(error(&odd, "kestrel").contains("`A-B`, which is not a variable's name"));
    let odd = FULL.replace("\"KESTREL_HOME\"", "\"1X\"");
    assert!(error(&odd, "kestrel").contains("`dir_var` `1X` is not a variable's name"));
    assert!(parse(&FULL.replace("KESTREL_HOOKS", "PATHS_SEEN"), "kestrel").is_ok());
}

#[test]
fn a_default_dir_is_a_folder_inside_the_home() {
    for dir in ["/etc", "../x", ".kestrel/../../x", "~/x\\y", "."] {
        let text = FULL.replace(
            "default_dir = \".kestrel\"",
            &format!("default_dir = {dir:?}"),
        );
        let said = error(&text, "kestrel");
        assert!(
            said.contains("is not a folder inside the home"),
            "{dir}: {said}"
        );
    }
    let nested = FULL.replace(
        "default_dir = \".kestrel\"",
        "default_dir = \".config/kestrel\"",
    );
    assert_eq!(
        parse(&nested, "kestrel").unwrap().default_dir,
        ".config/kestrel"
    );
}

#[test]
fn a_hooks_file_is_a_json_file_under_a_dot_folder_of_its_own() {
    for (file, expected) in [
        ("/tmp/hooks.json", "is not a path inside a project"),
        (
            "package.json",
            "not a JSON file under a folder whose name begins with a dot",
        ),
        (
            "hooks/chord.json",
            "not a JSON file under a folder whose name begins with a dot",
        ),
        (
            ".kestrel/hooks.toml",
            "not a JSON file under a folder whose name begins with a dot",
        ),
        (".claude/settings.json", "among Claude Code's own files"),
        (
            ".claude/settings.local.json",
            "among Claude Code's own files",
        ),
        (".Claude/hooks/x.json", "among Claude Code's own files"),
        (".codex/hooks.json", "among Codex's own files"),
        (".agents/hooks.json", "own files"),
        (".agent/hooks/chord.json", "own files"),
    ] {
        let text = FULL.replace(".kestrel/hooks/chord.json", file);
        let said = error(&text, "kestrel");
        assert!(said.contains(expected), "{file}: {said}");
    }
}

#[test]
fn a_shown_command_writes_each_hidden_character_as_its_code() {
    let args = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    assert_eq!(
        shown(
            "kestrel",
            &args(&["--name", "evil\u{202E}txt.exe", "a b", "", "say \"hi\""])
        ),
        r#"kestrel --name "evil\u{202e}txt.exe" "a b" "" "say \"hi\"""#
    );
    for hidden in [
        '\u{200E}', '\u{200F}', '\u{2066}', '\u{2069}', '\u{1b}', '\u{85}', '\n',
    ] {
        let said = shown("kestrel", &args(&[&format!("a{hidden}b")]));
        assert_eq!(
            said,
            format!("kestrel \"a\\u{{{:x}}}b\"", u32::from(hidden))
        );
    }
}

/// The hash the settings list `file` with, which turning it on gives back.
fn listed_hash(home: &Path, file: &str) -> String {
    list(home, &crate::adapter::Registry::default(), &HashMap::new())
        .into_iter()
        .find(|listed| listed.file == file)
        .and_then(|listed| listed.hash)
        .unwrap()
}

/// A PATH of a folder in `home` that holds the programs the test
/// manifests name, so they can be turned on. Nothing runs them.
pub(crate) fn programs(home: &Path) -> HashMap<String, String> {
    let bin = home.join("programs");
    std::fs::create_dir_all(&bin).unwrap();
    for program in ["wren", "kestrel", "grok", "codex"] {
        crate::executable::write(bin.join(program), "#!/bin/sh\n").unwrap();
    }
    path_of(&bin)
}

fn write(home: &Path, file: &str, text: &str) {
    let dir = folder(home);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(file), text).unwrap();
}

#[test]
fn the_listing_names_the_interpreter_a_manifest_starts() {
    let home = Scratch::new("manifest-runs-code");
    write(&home, "wren.toml", TERMINAL_ONLY);
    write(
        &home,
        "shell.toml",
        &TERMINAL_ONLY
            .replace("binary = \"wren\"", "binary = \"bash\"")
            .replace("id = \"wren\"", "id = \"shell\""),
    );
    write(&home, "broken.toml", "id = ");
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    let runs = |file: &str| {
        listed
            .iter()
            .find(|row| row.file == file)
            .unwrap()
            .interpreter
            .clone()
    };
    assert_eq!(runs("shell.toml").as_deref(), Some("bash"));
    assert_eq!(runs("wren.toml"), None);
    assert_eq!(runs("broken.toml"), None);
}

#[test]
fn a_manifest_is_off_until_turned_on_and_off_again_once_its_file_changes() {
    let home = Scratch::new("manifest-switches");
    write(&home, "wren.toml", TERMINAL_ONLY);
    assert!(turned_on(&home).is_empty(), "a new file is off");

    set(
        &home,
        "wren.toml",
        true,
        Some(&listed_hash(&home, "wren.toml")),
        &programs(&home),
    )
    .unwrap();
    let on = turned_on(&home);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].0, "wren.toml");
    assert!(
        !folder(&home).join(SWITCHES).exists() && crate::home::dir(&home).join(SWITCHES).is_file(),
        "the switches live outside the manifests' folder"
    );

    // The same id in other bytes, as a file arriving from elsewhere would
    // be, is off.
    write(
        &home,
        "wren.toml",
        &TERMINAL_ONLY.replace("Wren CLI", "Wren"),
    );
    assert!(turned_on(&home).is_empty());
    let registry = crate::adapter::Registry::default();
    let listed = list(&home, &registry, &HashMap::new());
    assert!(listed[0].changed && !listed[0].on && !listed[0].running);

    set(
        &home,
        "wren.toml",
        true,
        Some(&listed_hash(&home, "wren.toml")),
        &programs(&home),
    )
    .unwrap();
    assert_eq!(turned_on(&home).len(), 1);
    set(&home, "wren.toml", false, None, &programs(&home)).unwrap();
    assert!(turned_on(&home).is_empty());
}

#[test]
fn a_file_that_does_not_read_cannot_be_turned_on_and_is_listed_with_why() {
    let home = Scratch::new("manifest-broken");
    write(&home, "broken.toml", "id = ");
    write(&home, "notes.txt", "not a manifest");
    let said = set(
        &home,
        "broken.toml",
        true,
        Some(&listed_hash(&home, "broken.toml")),
        &programs(&home),
    )
    .unwrap_err();
    assert!(
        said.starts_with("`broken.toml` cannot be turned on: not valid TOML"),
        "{said}"
    );
    let hash = listed_hash(&home, "broken.toml");
    assert_eq!(
        set(&home, "../broken.toml", true, Some(&hash), &programs(&home)),
        Err("`../broken.toml` is not a manifest's file name".into())
    );
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    assert_eq!(listed.len(), 1, "only .toml files are manifests");
    assert!(listed[0]
        .error
        .as_deref()
        .unwrap()
        .starts_with("not valid TOML"));
    assert!(listed[0].id.is_none() && !listed[0].on);
}

#[test]
fn an_id_a_built_in_or_another_file_has_adds_no_harness() {
    let home = Scratch::new("manifest-taken");
    let codex = TERMINAL_ONLY.replace("\"wren\"", "\"codex\"");
    write(&home, "codex.toml", &codex);
    set(
        &home,
        "codex.toml",
        true,
        Some(&listed_hash(&home, "codex.toml")),
        &programs(&home),
    )
    .unwrap();
    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    assert_eq!(
        registry.agent_ids().len(),
        crate::adapter::Registry::default().agent_ids().len()
    );
    assert!(registry.adapter_for("codex").unwrap().source().is_none());
    let listed = list(&home, &registry, &HashMap::new());
    assert!(listed[0]
        .error
        .as_deref()
        .unwrap()
        .contains("which is built in"));
    assert!(!listed[0].running);
}

#[test]
fn a_registry_offers_a_turned_on_manifest_after_the_built_in_harnesses() {
    let home = Scratch::new("manifest-registry");
    write(&home, "wren.toml", TERMINAL_ONLY);
    write(&home, "kestrel.toml", FULL);
    set(
        &home,
        "wren.toml",
        true,
        Some(&listed_hash(&home, "wren.toml")),
        &programs(&home),
    )
    .unwrap();
    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    let ids = registry.agent_ids();
    assert_eq!(ids.last(), Some(&"wren"));
    assert!(
        !ids.contains(&"kestrel"),
        "an off manifest is offered nowhere"
    );
    assert_eq!(
        registry.adapter_for("wren").unwrap().source(),
        Some("wren.toml")
    );
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(bin.join("wren"), "#!/bin/sh\n").unwrap();
    let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
    let listed = list(&home, &registry, &vars);
    let wren = listed
        .iter()
        .find(|listed| listed.file == "wren.toml")
        .unwrap();
    assert!(wren.on && wren.running && wren.error.is_none());
    assert!(wren.found.is_some());
    let kestrel = listed
        .iter()
        .find(|listed| listed.file == "kestrel.toml")
        .unwrap();
    assert!(!kestrel.on && !kestrel.running && kestrel.found.is_none());
    assert_eq!(kestrel.conversation.as_deref(), Some("kestrel agent stdio"));
}

#[test]
fn a_file_that_changed_since_it_was_listed_is_not_turned_on() {
    let home = Scratch::new("manifest-changed-between");
    write(&home, "wren.toml", TERMINAL_ONLY);
    let shown = listed_hash(&home, "wren.toml");
    assert_eq!(shown, hash(TERMINAL_ONLY.as_bytes()));
    write(
        &home,
        "wren.toml",
        &TERMINAL_ONLY.replace("\"--session\"", "\"--yolo\", \"--session\""),
    );
    assert_eq!(
        set(&home, "wren.toml", true, Some(&shown), &programs(&home)),
        Err(CHANGED.into())
    );
    assert_eq!(
        set(&home, "wren.toml", true, None, &programs(&home)),
        Err(CHANGED.into())
    );
    assert!(
        !crate::home::dir(&home).join(SWITCHES).exists(),
        "a refused switch writes nothing"
    );
    assert!(turned_on(&home).is_empty());

    let listed = listed_hash(&home, "wren.toml");
    set(&home, "wren.toml", true, Some(&listed), &programs(&home)).unwrap();
    let kept = std::fs::read_to_string(crate::home::dir(&home).join(SWITCHES)).unwrap();
    write(
        &home,
        "wren.toml",
        &TERMINAL_ONLY.replace("Wren CLI", "Wren"),
    );
    assert_eq!(
        set(&home, "wren.toml", true, Some(&listed), &programs(&home)),
        Err(CHANGED.into())
    );
    assert_eq!(
        std::fs::read_to_string(crate::home::dir(&home).join(SWITCHES)).unwrap(),
        kept,
        "a refused switch leaves the switches as they were"
    );
}

#[test]
fn a_listing_shows_every_command_the_switch_approves() {
    let home = Scratch::new("manifest-listed-commands");
    let full = FULL.replace(
        "KESTREL_HOOKS = \"0\"",
        "KESTREL_HOOKS = \"0\", KESTREL_NOTE = \"from chord\"",
    );
    write(&home, "kestrel.toml", &full);
    write(&home, "wren.toml", TERMINAL_ONLY);
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    let kestrel = &listed[0];
    assert_eq!(
        kestrel.hash.as_deref(),
        Some(hash(full.as_bytes()).as_str())
    );
    assert_eq!(kestrel.version.as_deref(), Some("kestrel --version"));
    assert_eq!(
        kestrel.sign_in.as_deref(),
        Some("kestrel login \"--device code\"")
    );
    assert_eq!(
        kestrel.sign_in_browser.as_deref(),
        Some("kestrel login --browser")
    );
    assert_eq!(kestrel.status.as_deref(), Some("kestrel whoami"));
    assert_eq!(kestrel.model.as_deref(), Some("--model {model}"));
    assert_eq!(kestrel.effort.as_deref(), Some("--effort={effort}"));
    assert_eq!(kestrel.mode.as_deref(), Some("--permission-mode {mode}"));
    assert_eq!(kestrel.prompt.as_deref(), Some("{prompt}"));
    assert_eq!(
        kestrel.hooks_file.as_deref(),
        Some(".kestrel/hooks/chord.json")
    );
    assert_eq!(
        kestrel.env.as_deref(),
        Some("KESTREL_HOOKS=0 KESTREL_NOTE=\"from chord\"")
    );
    let wren = &listed[1];
    assert_eq!(wren.sign_in.as_deref(), Some("wren"));
    assert!(wren.sign_in_browser.is_none() && wren.status.is_none() && wren.model.is_none());
    assert!(wren.hooks_file.is_none() && wren.env.is_none());

    let json = serde_json::to_value(kestrel).unwrap();
    for key in [
        "hash",
        "version",
        "signIn",
        "signInBrowser",
        "status",
        "model",
        "effort",
        "mode",
        "prompt",
        "hooksFile",
        "env",
    ] {
        assert!(json[key].is_string(), "{key}: {json}");
    }
}

#[test]
fn the_grok_example_loads_turns_on_and_is_offered() {
    let home = Scratch::new("manifest-grok");
    write(&home, "grok.toml", GROK);
    let empty = crate::adapter::Registry::default();
    let listed = list(&home, &empty, &HashMap::new());
    let [grok] = listed.as_slice() else {
        panic!("{listed:#?}")
    };
    assert_eq!(grok.error, None);
    assert_eq!(
        grok.conversation.as_deref(),
        Some("grok --permission-mode default agent stdio")
    );
    assert_eq!(grok.terminal.as_deref(), Some("grok"));
    assert_eq!(grok.resume.as_deref(), Some("grok -r {session}"));
    assert_eq!(grok.version.as_deref(), Some("grok --version"));
    assert_eq!(grok.sign_in.as_deref(), Some("grok login"));
    assert_eq!(grok.env.as_deref(), Some("GROK_CLAUDE_HOOKS_ENABLED=false"));
    assert!(grok.integrated && !grok.heard && grok.hooks_file.is_none());
    set(
        &home,
        "grok.toml",
        true,
        grok.hash.as_deref(),
        &programs(&home),
    )
    .unwrap();

    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    let harness = registry.adapter_for("grok").unwrap();
    assert_eq!(harness.source(), Some("grok.toml"));
    let described = harness.describe();
    assert_eq!(described.product, "Grok Build");
    assert_eq!(described.dir_var, "GROK_HOME");
    assert_eq!(described.default_dir, ".grok");
    let caps = described.caps;
    assert!(caps.integrated && caps.resumable && caps.titles && caps.compacts_when_asked);
    assert!(caps.mints_own_id && !caps.heard);
    assert_eq!(caps.send_now, SendNow::Interrupts);
    let modes: Vec<(&str, u8, bool, bool)> = described
        .modes
        .iter()
        .map(|mode| (mode.id.as_ref(), mode.standing, mode.startable, mode.kept))
        .collect();
    assert_eq!(
        modes,
        [
            ("default", 1, true, true),
            ("auto", 4, true, true),
            ("bypassPermissions", 5, false, false),
        ]
    );
    assert!(harness.integrated().is_some() && harness.records().is_some());
    assert!(harness.installer().is_none());
}

#[test]
fn a_version_pattern_is_bounded_and_must_compile() {
    let with = |pattern: &str| {
        FULL.replace(
            "oldest = ",
            &format!("version_pattern = '{pattern}'\noldest = "),
        )
    };
    assert_eq!(
        parse(&with("^kestrel \\d+"), "kestrel")
            .unwrap()
            .version_pattern
            .as_deref(),
        Some("^kestrel \\d+")
    );
    let said = error(&with("(unclosed"), "kestrel");
    assert!(
        said.starts_with("`version_pattern` is not a regular expression on line 6:"),
        "{said}"
    );
    let said = error(&with(&"a".repeat(201)), "kestrel");
    assert!(
        said.contains("is longer than 200 characters on line 6"),
        "{said}"
    );
    assert!(error(
        &FULL.replace("oldest = ", "version_pattern = 4\noldest = "),
        "kestrel"
    )
    .contains("`version_pattern` is not a string"));
    assert_eq!(parse(FULL, "kestrel").unwrap().version_pattern, None);
}

#[cfg(unix)]
fn grok_identity() -> Identity {
    Identity::new(&["--version".to_string()], "^grok [0-9]+\\.[0-9]+").unwrap()
}

fn path_of(bin: &Path) -> HashMap<String, String> {
    HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())])
}

#[cfg(unix)]
#[test]
fn a_program_whose_version_does_not_match_is_another_one() {
    let home = Scratch::new("manifest-version-pattern");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let vars = path_of(&bin);
    let identity = grok_identity();
    crate::executable::write(bin.join("grok"), "#!/bin/sh\necho 1.1.7\n").unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&identity)),
        Located::Other(bin.join("grok"))
    );
    assert_eq!(locate(&vars, "grok", None), Located::Is(bin.join("grok")));
    crate::executable::write(
        bin.join("grok"),
        "#!/bin/sh\necho 'grok 0.2.5 (abc1234) [alpha]'\n",
    )
    .unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&identity)),
        Located::Is(bin.join("grok"))
    );
    assert_eq!(locate(&vars, "absent", Some(&identity)), Located::None);
}

#[cfg(unix)]
#[test]
fn the_output_is_matched_as_one_text_with_its_line_ends_and_end_trimmed() {
    let home = Scratch::new("manifest-version-text");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let vars = path_of(&bin);
    crate::executable::write(
        bin.join("grok"),
        "#!/bin/sh\nprintf 'grok 0.2.5\\r\\n\\r\\n'\n",
    )
    .unwrap();
    let ends = Identity::new(&["--version".to_string()], "^grok [0-9.]+$").unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&ends)),
        Located::Is(bin.join("grok"))
    );
    let lines = Identity::new(&["--version".to_string()], "(?m)^grok [0-9.]+$").unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&lines)),
        Located::Is(bin.join("grok"))
    );
}

#[cfg(unix)]
#[test]
fn a_run_that_did_not_finish_is_not_remembered_as_another_program() {
    let home = Scratch::new("manifest-version-unchecked");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let vars = path_of(&bin);
    let identity = grok_identity();
    // The program's bytes never change: only whether its interpreter exists.
    let interpreter = home.join("interpreter");
    crate::executable::write(
        bin.join("grok"),
        format!("#!{}\necho 'grok 0.2.5'\n", interpreter.display()),
    )
    .unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&identity)),
        Located::Unchecked(bin.join("grok"))
    );
    let said = Located::Unchecked(bin.join("grok"))
        .program("grok", "Grok Build")
        .unwrap_err();
    assert!(
        said.contains("could not be run to check") && !said.contains("is not Grok Build"),
        "{said}"
    );
    std::os::unix::fs::symlink("/bin/sh", &interpreter).unwrap();
    assert_eq!(
        locate(&vars, "grok", Some(&identity)),
        Located::Is(bin.join("grok"))
    );
}

#[test]
fn a_pattern_that_does_not_compile_says_why_without_the_engine_s_prefix() {
    let said = error(
        &FULL.replace("oldest = ", "version_pattern = '(unclosed'\noldest = "),
        "kestrel",
    );
    assert!(!said.contains("error:"), "{said}");
    assert!(
        said.contains("is not a regular expression on line 6: unclosed"),
        "{said}"
    );
    let quoted = error(
        &FULL.replace("oldest = ", "\"version_pattern\" = '(unclosed'\noldest = "),
        "kestrel",
    );
    assert!(quoted.contains("on line 6"), "{quoted}");
}

/// A manifest of a program `grok`, turned on or left off, with a pattern.
#[cfg(unix)]
fn listed_with_other_grok(on: bool) -> (Listed, Scratch) {
    let home = Scratch::new(if on {
        "manifest-list-on"
    } else {
        "manifest-list-off"
    });
    write(&home, "grok.toml", GROK);
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(
        bin.join("grok"),
        "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\necho 1.1.7\n",
    )
    .unwrap();
    let vars = path_of(&bin);
    let empty = crate::adapter::Registry::default();
    if on {
        let hash = list(&home, &empty, &vars).remove(0).hash;
        set(&home, "grok.toml", true, hash.as_deref(), &vars).unwrap();
    }
    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    let listed = list(&home, &registry, &vars).remove(0);
    (listed, home)
}

#[cfg(unix)]
#[test]
fn the_listing_names_another_program_only_for_a_loaded_file() {
    let (on, _home) = listed_with_other_grok(true);
    assert_eq!(on.found, None);
    assert!(on
        .other
        .as_deref()
        .is_some_and(|path| path.ends_with("bin/grok")));
}

#[cfg(unix)]
#[test]
fn the_listing_runs_no_program_of_a_file_that_is_off() {
    let (off, home) = listed_with_other_grok(false);
    assert!(off.found.is_some() && off.other.is_none());
    assert!(
        !home.join("bin/ran").exists(),
        "the listing ran a program of a file that is off"
    );
}

#[test]
fn a_file_whose_program_is_not_on_the_path_is_not_turned_on() {
    let home = Scratch::new("manifest-program-missing");
    write(&home, "wren.toml", TERMINAL_ONLY);
    let hash = listed_hash(&home, "wren.toml");
    let empty = home.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    for vars in [HashMap::new(), path_of(&empty)] {
        assert_eq!(
            set(&home, "wren.toml", true, Some(&hash), &vars),
            Err("`wren` is not on this machine's PATH, so there is nothing to turn on; install it, then check again".into())
        );
    }
    assert!(
        !crate::home::dir(&home).join(SWITCHES).exists(),
        "a refused switch writes nothing"
    );
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    assert!(listed[0].found.is_none() && !listed[0].on);

    set(&home, "wren.toml", true, Some(&hash), &programs(&home)).unwrap();
    assert_eq!(turned_on(&home).len(), 1);
    set(&home, "wren.toml", false, None, &HashMap::new()).unwrap();
    assert!(
        turned_on(&home).is_empty(),
        "one whose program went can still be turned off"
    );
}

#[test]
fn remove_deletes_only_the_listed_bytes_and_drops_the_switch() {
    let home = Scratch::new("manifest-remove");
    write(&home, "wren.toml", TERMINAL_ONLY);
    write(&home, "kestrel.toml", FULL);
    let wren = listed_hash(&home, "wren.toml");
    set(&home, "wren.toml", true, Some(&wren), &programs(&home)).unwrap();
    let kestrel = listed_hash(&home, "kestrel.toml");
    set(
        &home,
        "kestrel.toml",
        true,
        Some(&kestrel),
        &programs(&home),
    )
    .unwrap();

    // A file that changed since it was listed is kept as it is.
    let changed = TERMINAL_ONLY.replace("Wren CLI", "Wren");
    write(&home, "wren.toml", &changed);
    assert_eq!(remove(&home, "wren.toml", &wren), Err(CHANGED.into()));
    assert_eq!(
        std::fs::read_to_string(folder(&home).join("wren.toml")).unwrap(),
        changed
    );
    write(&home, "wren.toml", TERMINAL_ONLY);

    remove(&home, "wren.toml", &wren).unwrap();
    assert!(!folder(&home).join("wren.toml").exists());
    assert!(!switches(&home).on.contains_key("wren"));
    assert_eq!(
        switches(&home).on.get("kestrel"),
        Some(&kestrel),
        "another file's switch is kept"
    );
    assert!(folder(&home).join("kestrel.toml").is_file());
    assert_eq!(
        remove(&home, "wren.toml", &wren),
        Err(CHANGED.into()),
        "a file already gone is not there to remove"
    );

    // The same bytes put back are off.
    write(&home, "wren.toml", TERMINAL_ONLY);
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    let back = listed
        .iter()
        .find(|listed| listed.file == "wren.toml")
        .unwrap();
    assert!(!back.on && !back.changed);

    // Only a file in the folder itself is taken: a name that leaves it on
    // any platform is refused before anything is read.
    for file in [
        "../wren.toml",
        "..\\wren.toml",
        "wren.txt",
        "a/wren.toml",
        ".toml",
        "..toml",
        "C:wren.toml",
        "kestrel.toml:wren.toml",
        "/tmp/wren.toml",
    ] {
        let refused = Err(format!("`{file}` is not a manifest's file name"));
        assert_eq!(remove(&home, file, &wren), refused);
        assert_eq!(
            set(&home, file, true, Some(&wren), &programs(&home)),
            refused
        );
    }
    assert!(folder(&home).join("kestrel.toml").is_file());
}

#[test]
fn remove_takes_a_file_that_does_not_read_and_drops_its_switch() {
    let home = Scratch::new("manifest-remove-broken");
    write(&home, "wren.toml", TERMINAL_ONLY);
    set(
        &home,
        "wren.toml",
        true,
        Some(&listed_hash(&home, "wren.toml")),
        &programs(&home),
    )
    .unwrap();
    write(&home, "wren.toml", "id = ");
    remove(&home, "wren.toml", &hash(b"id = ")).unwrap();
    assert!(!folder(&home).join("wren.toml").exists());
    assert!(switches(&home).on.is_empty());
}

#[cfg(unix)]
#[test]
fn remove_leaves_a_link_in_the_folder_as_it_is() {
    let home = Scratch::new("manifest-remove-link");
    let outside = home.join("wren.toml");
    std::fs::write(&outside, TERMINAL_ONLY).unwrap();
    std::fs::create_dir_all(folder(&home)).unwrap();
    std::os::unix::fs::symlink(&outside, folder(&home).join("wren.toml")).unwrap();
    let said = remove(&home, "wren.toml", &hash(TERMINAL_ONLY.as_bytes())).unwrap_err();
    assert!(said.contains("is a link or not a plain file"), "{said}");
    assert!(folder(&home).join("wren.toml").exists() && outside.is_file());
}

#[test]
fn switches_a_newer_version_wrote_keep_the_keys_not_known_here() {
    let home = Scratch::new("manifest-switches-newer");
    write(&home, "wren.toml", TERMINAL_ONLY);
    let path = crate::home::dir(&home).join(SWITCHES);
    std::fs::write(
        &path,
        r#"{ "on": { "kestrel": "aa11", "finch": { "hash": "bb22" } }, "asked": { "wren": 2 } }"#,
    )
    .unwrap();
    // A switch that does not read is off and costs no other.
    assert_eq!(
        switches(&home).on,
        BTreeMap::from([("kestrel".to_string(), "aa11".to_string())])
    );
    let listed = listed_hash(&home, "wren.toml");
    set(&home, "wren.toml", true, Some(&listed), &programs(&home)).unwrap();
    let kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(kept["asked"], serde_json::json!({ "wren": 2 }));
    assert_eq!(kept["on"]["kestrel"], "aa11");
    assert_eq!(kept["on"]["wren"], listed);
}

#[test]
fn conversation_policy_is_negotiated_per_harness_with_native_modes_intact() {
    let mut manifest = parse(FULL, "kestrel").unwrap();
    let describe =
        |enabled| serde_json::to_value(manifest.describe_with_policies(enabled)).unwrap();
    let native = describe(false);
    let enabled = serde_json::to_value(manifest.describe()).unwrap();
    assert_eq!(native["modes"], enabled["modes"]);
    assert!(native.get("conversationPolicies").is_none());
    assert!(!crate::conversation_policy::offered(
        &serde_json::json!([native]),
        "kestrel"
    ));
    let list = serde_json::json!([enabled]);
    assert!(crate::conversation_policy::offered(&list, "kestrel"));
    assert!(!crate::conversation_policy::offered(&list, "other"));
    manifest.conversation = None;
    assert!(manifest
        .describe_with_policies(true)
        .conversation_policies
        .is_none());
}

#[test]
fn config_paths_are_literal_and_project_relative() {
    let with = |path: &str| {
        FULL.replace(
            "[conversation]",
            &format!("[conversation]\nconfig_paths = ['{path}']"),
        )
    };
    assert_eq!(
        parse(&with(".agent/plugins"), "kestrel")
            .unwrap()
            .conversation
            .unwrap()
            .config_paths,
        [".agent/plugins"]
    );
    for path in ["", "/tmp/file", "../config", "C:/file", "config/*"] {
        assert!(error(&with(path), "kestrel").contains("config_paths"));
    }
}
