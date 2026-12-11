//! Starting a `.cmd` or `.bat` found on the PATH, which Windows cannot start
//! by itself.
//!
//! An npm shim is read for the script it wraps, and node runs that script
//! with the arguments as they are, with no command interpreter between.
//! Any other script goes through the interpreter, which parses its whole
//! line as its own syntax. The line is built so that every argument
//! reaches the script as given: each argument that holds anything but
//! plain characters is in double quotes, a quote inside it doubled, which
//! keeps every metacharacter (`&`, `|`, `<`, `>`, `^`, `(`, `)`) inside a
//! quoted span for the interpreter and gives the program back the argument
//! by the C runtime's rules. The line is handed over in [`LINE_VAR`] and
//! named on the interpreter's own command line, since the interpreter
//! expands a variable once and does not read the value again for `%`; and
//! delayed expansion is off, so `!` is plain. A line break would end the
//! line, and no quoting holds it, so an argument with one is refused.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::env::{find_on_path, is_shell_script};

/// The variable the interpreter reads the escaped line from.
pub const LINE_VAR: &str = "CHORD_CMD_LINE";

/// The largest shim read in search of the script it wraps. npm's are a few
/// hundred bytes.
const SHIM_MOST: u64 = 16 * 1024;

/// How a program found on the PATH is started.
#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    /// The OS starts it.
    Direct,
    /// An npm shim: node runs the script it wraps.
    Node { node: PathBuf, script: PathBuf },
    /// A script the interpreter runs.
    Interpreter,
}

/// How `binary` is started on this platform.
pub fn launch(binary: &Path, vars: &HashMap<String, String>) -> Launch {
    if !cfg!(windows) || !is_shell_script(binary) {
        return Launch::Direct;
    }
    match node_script(binary, vars) {
        Some((node, script)) => Launch::Node { node, script },
        None => Launch::Interpreter,
    }
}

/// Whether `binary` goes through the command interpreter.
pub fn through_cmd(binary: &Path, vars: &HashMap<String, String>) -> bool {
    launch(binary, vars) == Launch::Interpreter
}

/// The interpreter's own arguments for a line in [`LINE_VAR`]: no AutoRun
/// commands, no delayed expansion, and the line by the variable's name.
/// None of them holds a space or a quote, so a command builder passes
/// each as it is.
pub const INTERPRETER_ARGS: [&str; 4] = ["/d", "/v:OFF", "/c", "%CHORD_CMD_LINE%"];

/// Node and the script an npm shim at `shim` wraps, where the shim has
/// npm's shape, the script is there and node is found: the node beside the
/// shim, as the shim prefers, or else the one on the PATH.
pub fn node_script(shim: &Path, vars: &HashMap<String, String>) -> Option<(PathBuf, PathBuf)> {
    let meta = std::fs::metadata(shim).ok()?;
    if !meta.is_file() || meta.len() > SHIM_MOST {
        return None;
    }
    let text = std::fs::read_to_string(shim).ok()?;
    let relative = npm_script(&text)?;
    let dir = shim.parent()?;
    let script = relative
        .split('\\')
        .filter(|part| !part.is_empty())
        .fold(dir.to_path_buf(), |path, part| path.join(part));
    if !script.is_file() {
        return None;
    }
    let beside = dir.join("node.exe");
    let node = if beside.is_file() {
        beside
    } else {
        find_on_path(vars, "node").filter(|node| {
            !is_shell_script(node)
                && (!cfg!(windows)
                    || node
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
        })?
    };
    Some((node, script))
}

/// The script an npm shim's text runs with node, as a path under the
/// shim's folder with `\` between its parts, or None where the text is not
/// npm's shape. That shape runs `node` or the `node.exe` beside the shim
/// (named directly, or through `_prog` set to one of the two) on a
/// `.js`, `.cjs` or `.mjs` under the shim's folder, with `%*` after it,
/// and sets nothing a script would read. Every line that ends in `%*`
/// must run the same script.
pub fn npm_script(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("node_path") || lower.contains("node_options") {
        return None;
    }
    let prog_is_node = lower.contains("set \"_prog=%dp0%\\node.exe\"")
        && lower.contains("set \"_prog=node\"")
        && !lower
            .lines()
            .any(|line| line.contains("_prog=") && !line.contains("node"));
    let mut found: Option<String> = None;
    for line in text.lines() {
        let Some(head) = line.trim_end().strip_suffix("%*") else {
            continue;
        };
        let head = head.trim_end().strip_suffix('"')?;
        let open = head.rfind('"')?;
        let (runner, quoted) = (head[..open].trim(), &head[open + 1..]);
        let relative = quoted
            .strip_prefix("%dp0%\\")
            .or_else(|| quoted.strip_prefix("%~dp0\\"))?;
        let script_like = [".js", ".cjs", ".mjs"]
            .iter()
            .any(|ext| relative.to_ascii_lowercase().ends_with(ext));
        if !script_like || relative.contains(['%', '"', '!']) || relative.is_empty() {
            return None;
        }
        let runner = runner.to_ascii_lowercase();
        let runs_node = runner.ends_with("\"%dp0%\\node.exe\"")
            || runner.ends_with("\"%~dp0\\node.exe\"")
            || runner == "node"
            || runner == "@node"
            || (prog_is_node && runner.ends_with("\"%_prog%\""));
        if !runs_node {
            return None;
        }
        match &found {
            Some(seen) if seen != relative => return None,
            _ => found = Some(relative.to_string()),
        }
    }
    found
}

/// The line the interpreter runs `script` by with `args`, or why it
/// cannot be built: a script path holding a quote or ending in `\`, which
/// no file name does, or an argument holding a line break or a NUL.
pub fn line(script: &str, args: &[&str]) -> Result<String, String> {
    if script.contains('"') || script.ends_with('\\') {
        return Err(format!(
            "{script} is not a script path the command interpreter can be given"
        ));
    }
    let mut line = format!("\"{script}\"");
    for arg in args {
        if arg.contains(['\r', '\n', '\0']) {
            return Err(format!(
                "An argument for {script} holds a line break, which the command interpreter reads as the end of its line"
            ));
        }
        line.push(' ');
        line.push_str(&quoted(arg));
    }
    Ok(line)
}

/// The characters that make an argument quoted: what the C runtime splits
/// on, and what the interpreter reads as its own outside quotes.
const SPECIAL: &str = " \t\"&()[]{}^=;!'+,`~%|<>";

/// `arg` as one argument on an interpreter line: as it is where it holds
/// only plain characters, else in double quotes with a quote inside
/// doubled and the backslashes before a quote, or before the closing one,
/// doubled. A doubled quote turns the interpreter's quoting off and on
/// again with nothing between, so the whole argument stays quoted for it,
/// and the C runtime reads the pair inside quotes as one quote.
pub fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains(|c| SPECIAL.contains(c)) {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2));
                out.push_str("\"\"");
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
#[path = "cmd_shim_tests.rs"]
pub(crate) mod tests;
