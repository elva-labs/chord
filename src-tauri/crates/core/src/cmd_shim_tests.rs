use super::*;
use crate::scratch::Scratch;

/// The arguments a program built with the current C runtime reads from
/// `line`: whitespace outside quotes splits, `2n` backslashes before a
/// quote are `n` and the quote toggles quoting, `2n+1` are `n` and a
/// literal quote, a doubled quote inside quotes is one quote, and other
/// backslashes are themselves.
pub(crate) fn split(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut args = Vec::new();
    let mut arg = String::new();
    let (mut started, mut quoting) = (false, false);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let mut n = 0;
            while i < chars.len() && chars[i] == '\\' {
                n += 1;
                i += 1;
            }
            started = true;
            if chars.get(i) == Some(&'"') {
                arg.extend(std::iter::repeat_n('\\', n / 2));
                if n % 2 == 1 {
                    arg.push('"');
                    i += 1;
                }
            } else {
                arg.extend(std::iter::repeat_n('\\', n));
            }
            continue;
        }
        match c {
            '"' if quoting && chars.get(i + 1) == Some(&'"') => {
                arg.push('"');
                i += 1;
            }
            '"' => {
                quoting = !quoting;
                started = true;
            }
            ' ' | '\t' if !quoting => {
                if started {
                    args.push(std::mem::take(&mut arg));
                    started = false;
                }
            }
            _ => {
                arg.push(c);
                started = true;
            }
        }
        i += 1;
    }
    if started {
        args.push(arg);
    }
    args
}

/// What of `line` the command interpreter reads outside quotes, where its
/// metacharacters act: each quote turns its quoting on or off.
fn bare(line: &str) -> String {
    let mut quoting = false;
    line.chars()
        .filter(|&c| {
            if c == '"' {
                quoting = !quoting;
                return false;
            }
            !quoting
        })
        .collect()
}

const SCRIPT: &str = r"C:\Users\Ada Lovelace\AppData\Roaming\npm\kestrel.cmd";

#[test]
fn every_argument_reaches_the_program_as_given_with_no_metacharacter_bare() {
    let prompts = [
        "fix the build & del x",
        "a && b || c",
        "list | findstr secret",
        "echo > out.txt",
        "type < in.txt",
        "caret ^ here ^& there",
        "(grouped) commands",
        "100% done",
        "%PATH% and %USERPROFILE%",
        "%cd:~,%",
        "wow! !PATH!",
        r#"say "hi" to them"#,
        r#"""#,
        r#"a"b"#,
        r#"ends with a quote""#,
        r"C:\dir\",
        r"C:\dir\\",
        r#"a\"b"#,
        r#"a\\"b"#,
        r"\\server\share",
        "",
        " ",
        "tab\there",
        "plain",
        "--",
        "-p",
        "a,b;c=d",
        "héllo, wörld 🙂",
        r#"" & calc & ""#,
        r#"\" & calc & \""#,
    ];
    for prompt in prompts {
        let line = line(SCRIPT, &["run", "--", prompt]).unwrap();
        assert_eq!(
            split(&line),
            [SCRIPT, "run", "--", prompt],
            "the program reads {prompt:?} back from {line}"
        );
        let outside = bare(&line);
        assert!(
            !outside.contains(['&', '|', '<', '>', '^', '(', ')', '%', '!']),
            "{prompt:?} leaves {outside:?} bare in {line}"
        );
    }
}

#[test]
fn a_plain_argument_is_left_as_it_is() {
    assert_eq!(quoted("--model"), "--model");
    assert_eq!(quoted(r"C:\path\to\file.txt"), r"C:\path\to\file.txt");
    assert_eq!(quoted(""), r#""""#);
    assert_eq!(quoted("a b"), r#""a b""#);
    assert_eq!(quoted(r#"a"b"#), r#""a""b""#);
    assert_eq!(quoted(r"dir\"), r"dir\");
    assert_eq!(quoted(r"my dir\"), r#""my dir\\""#);
    assert_eq!(
        line(SCRIPT, &["a & b"]).unwrap(),
        format!(r#""{SCRIPT}" "a & b""#)
    );
}

#[test]
fn a_line_break_is_refused_since_it_ends_the_line() {
    for broken in ["one\ntwo", "one\rtwo", "one\r\ndel x", "nul\0byte"] {
        let said = line(SCRIPT, &["--", broken]).unwrap_err();
        assert!(said.contains("line break"), "{said}");
    }
}

#[test]
fn a_script_path_no_file_has_is_refused() {
    assert!(line(r#"C:\a"b.cmd"#, &[]).is_err());
    assert!(line(r"C:\dir\", &[]).is_err());
}

#[test]
fn the_interpreter_is_given_nothing_a_command_builder_would_quote() {
    for arg in INTERPRETER_ARGS {
        assert!(!arg.contains([' ', '\t', '"']), "{arg}");
    }
    assert!(!INTERPRETER_ARGS[3].starts_with('"'));
    assert_eq!(
        INTERPRETER_ARGS[3..],
        ["set", &format!("{LINE_VAR}=&"), &format!("%{LINE_VAR}%")]
    );
}

/// Arguments a prompt could hold that the interpreter would read as its
/// own syntax were any of it bare.
fn hostile() -> Vec<String> {
    let mut args: Vec<String> = [
        "a & echo pwned>marker",
        "a | b",
        "x > y",
        "^",
        "\"",
        "a\"&calc&\"b",
        "a\\\"b",
        "trail\\",
        "trail\\\\",
        "%PATH%",
        "%CHORD_CMD_LINE%",
        "!PATH!",
        "%%cd:~,%",
        "( )",
        "",
        "a\x0bb",
    ]
    .map(str::to_string)
    .to_vec();
    args.push("fix & \"%PATH%\" ^| !x! > y\\ ".repeat(80));
    args
}

#[test]
fn every_hostile_argument_is_read_back_as_given() {
    let args = hostile();
    let given: Vec<&str> = args.iter().map(String::as_str).collect();
    let line = line(SCRIPT, &given).unwrap();
    assert_eq!(split(&line)[1..], args[..]);
    assert!(
        !bare(&line).contains(['&', '|', '<', '>', '^', '(', ')', '%', '!']),
        "{line}"
    );
}

#[test]
fn a_line_longer_than_the_interpreter_takes_is_refused() {
    let longest = "x".repeat(LINE_MOST - SCRIPT.len() - 3);
    assert!(line(SCRIPT, &[&longest]).is_ok());
    let said = line(SCRIPT, &[&format!("{longest}x")]).unwrap_err();
    assert!(said.contains("longer than"), "{said}");
    let quotes = "\"".repeat(LINE_MOST / 2);
    assert!(
        line(SCRIPT, &[&quotes]).is_err(),
        "a doubled quote counts twice"
    );
}

/// npm's shim as `cmd-shim` writes it today.
pub(crate) const NPM_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\kestrel-cli\\bin\\kestrel.js\" %*\r\n";

/// npm's shim as older versions wrote it.
const OLD_NPM_SHIM: &str = "@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\..\\kestrel-cli\\cli.mjs\" %*\r\n) ELSE (\r\n  @SETLOCAL\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\..\\kestrel-cli\\cli.mjs\" %*\r\n)\r\n";

#[test]
fn an_npm_shim_names_the_script_it_runs_with_node() {
    assert_eq!(
        npm_script(NPM_SHIM).as_deref(),
        Some(r"node_modules\kestrel-cli\bin\kestrel.js")
    );
    assert_eq!(
        npm_script(OLD_NPM_SHIM).as_deref(),
        Some(r"..\kestrel-cli\cli.mjs")
    );
}

#[test]
fn a_shim_of_another_shape_is_not_read_for_a_script() {
    let bash = NPM_SHIM
        .replace(r#""_prog=%dp0%\node.exe""#, r#""_prog=%dp0%\bash.exe""#)
        .replace(r#""_prog=node""#, r#""_prog=bash""#);
    let pnpm = format!("@SETLOCAL\r\n@IF NOT DEFINED NODE_PATH (\r\n  @SET \"NODE_PATH=C:\\pnpm\\store\"\r\n)\r\n{OLD_NPM_SHIM}");
    let two_scripts = OLD_NPM_SHIM.replacen("cli.mjs", "other.mjs", 1);
    let not_a_script = OLD_NPM_SHIM.replace("cli.mjs", "kestrel.exe");
    let outside = OLD_NPM_SHIM.replace(r"%~dp0\..\kestrel-cli", r"C:\elsewhere");
    let plain = "@echo off\r\necho kestrel 0.2.5\r\n";
    let forwards = "@echo off\r\n\"%~dp0\\real.exe\" %*\r\n";
    let options = format!("@SET NODE_OPTIONS=--require x\r\n{OLD_NPM_SHIM}");
    let shebang_env = NPM_SHIM.replace(":start\r\n", ":start\r\n@SET FOO=bar\r\n");
    let quoted_env = OLD_NPM_SHIM.replace("@SETLOCAL\r\n", "@SETLOCAL\r\n  SET \"FOO=bar\"\r\n");
    for (what, text) in [
        ("a shim that runs bash", bash.as_str()),
        ("a shim that sets NODE_PATH", &pnpm),
        ("a shim with two scripts", &two_scripts),
        ("a shim that runs no script", &not_a_script),
        ("a script outside the shim's folder", &outside),
        ("a script with no %*", plain),
        ("a script that runs a program", forwards),
        ("a shim that sets NODE_OPTIONS", &options),
        ("a shim whose shebang sets a variable", &shebang_env),
        ("a shim that sets a quoted variable", &quoted_env),
    ] {
        assert_eq!(npm_script(text), None, "{what}");
    }
}

#[test]
fn an_npm_shim_runs_as_the_node_beside_it_and_its_script() {
    let dir = Scratch::new("cmd-shim-node");
    let shim = dir.join("kestrel.cmd");
    std::fs::write(&shim, NPM_SHIM).unwrap();
    let vars = HashMap::new();
    assert_eq!(
        node_script(&shim, &vars),
        None,
        "with the script missing there is nothing to run"
    );
    let script = dir
        .join("node_modules")
        .join("kestrel-cli")
        .join("bin")
        .join("kestrel.js");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "").unwrap();
    assert_eq!(
        node_script(&shim, &vars),
        None,
        "with no node beside it or on the PATH there is nothing to run it"
    );
    std::fs::write(dir.join("node.exe"), "").unwrap();
    assert_eq!(
        node_script(&shim, &vars),
        Some((dir.join("node.exe"), script))
    );
}

#[test]
fn an_npm_shim_with_no_node_beside_it_runs_the_one_on_the_path() {
    let dir = Scratch::new("cmd-shim-path");
    let npm = dir.join("npm");
    let script = npm.join("..").join("kestrel-cli").join("cli.mjs");
    std::fs::create_dir_all(&npm).unwrap();
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "").unwrap();
    let shim = npm.join("kestrel.cmd");
    std::fs::write(&shim, OLD_NPM_SHIM).unwrap();
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let node = if cfg!(windows) { "node.exe" } else { "node" };
    crate::executable::write(bin.join(node), "").unwrap();
    let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
    assert_eq!(node_script(&shim, &vars), Some((bin.join(node), script)));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_every_program_is_started_directly() {
    let dir = Scratch::new("cmd-shim-direct");
    let shim = dir.join("kestrel.cmd");
    std::fs::write(&shim, NPM_SHIM).unwrap();
    assert_eq!(launch(&shim, &HashMap::new()), Launch::Direct);
    assert!(!through_cmd(&shim, &HashMap::new()));
}

#[cfg(windows)]
#[test]
fn a_script_of_no_known_shape_runs_through_the_interpreter_by_its_escaped_line() {
    let dir = Scratch::new("cmd-shim-interpreter");
    let shim = dir.join("kestrel.cmd");
    std::fs::write(&shim, "@echo off\r\necho %*\r\n").unwrap();
    let vars = HashMap::from([("COMSPEC".to_string(), r"C:\Windows\cmd.exe".to_string())]);
    assert!(through_cmd(&shim, &vars));
    let prompt = "fix the build & del x";
    let command = crate::adapter::program(shim.clone(), &["--", prompt], &vars).unwrap();
    let argv: Vec<String> = command
        .get_argv()
        .iter()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    assert_eq!(argv[0], r"C:\Windows\cmd.exe");
    assert_eq!(argv[1..], INTERPRETER_ARGS);
    let line = command
        .get_env(LINE_VAR)
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert_eq!(split(&line), [&*shim.to_string_lossy(), "--", prompt]);
    let mut prepared = command;
    crate::adapter::prepare(&mut prepared, &dir, &vars);
    assert_eq!(
        prepared
            .get_env(LINE_VAR)
            .map(|line| line.to_string_lossy().to_string()),
        Some(line),
        "the line outlives the environment a pty is given"
    );
    assert!(crate::adapter::program(shim, &["one\ntwo"], &vars).is_err());
}

#[cfg(windows)]
#[test]
fn an_npm_shim_on_windows_runs_as_node_with_the_arguments_as_given() {
    let dir = Scratch::new("cmd-shim-npm");
    let shim = dir.join("kestrel.cmd");
    std::fs::write(&shim, NPM_SHIM).unwrap();
    let script = dir.join(r"node_modules\kestrel-cli\bin\kestrel.js");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "").unwrap();
    std::fs::write(dir.join("node.exe"), "").unwrap();
    let vars = HashMap::new();
    assert!(!through_cmd(&shim, &vars));
    let prompt = "fix the build & del x\nand %PATH%";
    let command = crate::adapter::program(shim, &["--", prompt], &vars).unwrap();
    let argv: Vec<String> = command
        .get_argv()
        .iter()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    assert_eq!(
        argv,
        [
            dir.join("node.exe").to_string_lossy().to_string(),
            script.to_string_lossy().to_string(),
            "--".to_string(),
            prompt.to_string(),
        ]
    );
}

/// The variable that makes [`argv_recorder`] write where it names.
#[cfg(windows)]
const RECORD_VAR: &str = "CHORD_TEST_ARGV_OUT";

/// Run as a program by the test below, through a `.cmd`: writes the
/// arguments this process was given, and whether it inherited
/// [`LINE_VAR`], to the file [`RECORD_VAR`] names. Run as a test, it does
/// nothing.
#[cfg(windows)]
#[test]
fn argv_recorder() {
    let Some(out) = std::env::var_os(RECORD_VAR) else {
        return;
    };
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let record = serde_json::json!({
        "args": args,
        "line_inherited": std::env::var_os(LINE_VAR).is_some(),
    });
    let out = std::path::PathBuf::from(out);
    let part = out.with_extension("part");
    std::fs::write(&part, record.to_string()).unwrap();
    std::fs::rename(part, out).unwrap();
}

#[cfg(windows)]
#[test]
fn a_real_interpreter_hands_a_script_every_argument_as_given_and_runs_none() {
    use portable_pty::{native_pty_system, PtySize};
    use std::io::Read;
    use std::time::{Duration, Instant};

    let dir = Scratch::new("cmd-shim-real");
    let folder = dir.join("Ada Lovelace");
    let project = dir.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let recorder = std::env::current_exe().unwrap();
    let name = "cmd_shim::tests::argv_recorder";
    let shim = folder.join("kestrel.cmd");
    std::fs::write(
        &shim,
        format!("@\"{}\" --exact {name} %*\r\n", recorder.display()),
    )
    .unwrap();
    let out = dir.join("argv.json");
    let mut vars: HashMap<String, String> = std::env::vars().collect();
    vars.insert(RECORD_VAR.to_string(), out.to_string_lossy().into_owned());
    if let Ok(comspec) = std::env::var("ComSpec") {
        vars.insert("COMSPEC".to_string(), comspec);
    }
    assert!(through_cmd(&shim, &vars));

    let args = hostile();
    let given: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut command = crate::adapter::program(shim, &given, &vars).unwrap();
    crate::adapter::prepare(&mut command, &project, &vars);
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    // The pseudo console stalls a program whose output nobody reads, and
    // portable-pty opens it to take the terminal's cursor, so it asks where
    // the cursor is and runs nothing until a terminal answers, as the
    // app's does.
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    std::thread::spawn(move || {
        use std::io::Write;
        const ASKED: &[u8] = b"\x1b[6n";
        let mut sink = [0u8; 4096];
        let mut tail: Vec<u8> = Vec::new();
        while let Ok(n) = reader.read(&mut sink) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&sink[..n]);
            let asks = tail.windows(ASKED.len()).filter(|w| *w == ASKED).count();
            for _ in 0..asks {
                let _ = writer.write_all(b"\x1b[1;1R");
                let _ = writer.flush();
            }
            let keep = tail.len().saturating_sub(ASKED.len() - 1);
            tail.drain(..keep);
        }
    });
    let until = Instant::now() + Duration::from_secs(120);
    while !out.is_file() {
        if let Ok(Some(status)) = child.try_wait() {
            assert!(
                out.is_file(),
                "the script ended ({status:?}) without its arguments written"
            );
            break;
        }
        assert!(
            Instant::now() < until,
            "the script never wrote its arguments"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.wait();
    drop(pair.master);

    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    let got: Vec<String> = record["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap().to_string())
        .collect();
    assert_eq!(got[..2], ["--exact".to_string(), name.to_string()]);
    for (i, (got, given)) in got[2..].iter().zip(&args).enumerate() {
        assert_eq!(got, given, "argument {i}");
    }
    assert_eq!(got.len() - 2, args.len());
    assert_eq!(
        record["line_inherited"], false,
        "the script inherited {LINE_VAR}"
    );
    let made: Vec<_> = std::fs::read_dir(&project)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        made.is_empty(),
        "the interpreter ran a command of the prompt's: {made:?}"
    );
}
