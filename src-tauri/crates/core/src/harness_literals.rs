//! A guard against harness ids written out in the core's code.
//!
//! The core reaches a harness through its contract and its description, and
//! names one by id only in that harness's own modules. A string literal that
//! is exactly the id of a registered harness fails this test anywhere else
//! outside tests. A harness's own modules are those whose file name begins
//! with the first word of its id, so `codex_install` is Codex's and
//! `claude_stream` is Claude Code's. The ids come from the registry, so a
//! harness added later is guarded the same way.
//!
//! The files are read from the crate's module tree, starting at the library
//! and each binary, so a module that only tests compile is known to be
//! one, as is everything an item marked for tests holds.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A piece of Rust source: the contents of a string literal, a word or a
/// mark.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Str(String),
    Word(String),
    Mark(char),
}

/// Splits source into words, marks and the contents of string literals,
/// leaving out comments, character literals and lifetimes.
fn tokens(source: &str) -> Vec<(Token, usize)> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut line = 1;
    let mut i = 0;
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    while i < chars.len() {
        let c = chars[i];
        let start = line;
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    line += usize::from(chars[i] == '\n');
                    i += 1;
                }
            }
        } else if let Some((open, hashes)) = raw_string_at(&chars, i) {
            let mut j = open + 1;
            let mut text = String::new();
            loop {
                if j >= chars.len() {
                    break;
                }
                if chars[j] == '"' && (1..=hashes).all(|k| at(j + k) == '#') {
                    j += 1 + hashes;
                    break;
                }
                line += usize::from(chars[j] == '\n');
                text.push(chars[j]);
                j += 1;
            }
            out.push((Token::Str(text), start));
            i = j;
        } else if c == '"' || ((c == 'b' || c == 'c') && at(i + 1) == '"') {
            let mut j = if c == '"' { i + 1 } else { i + 2 };
            let mut text = String::new();
            while j < chars.len() && chars[j] != '"' {
                if chars[j] == '\\' {
                    text.push(chars[j]);
                    j += 1;
                }
                line += usize::from(at(j) == '\n');
                text.push(at(j));
                j += 1;
            }
            out.push((Token::Str(text), start));
            i = j + 1;
        } else if c == '\'' {
            if at(i + 1) == '\\' {
                let mut j = i + 2;
                while j < chars.len() && chars[j] != '\'' {
                    j += 1;
                }
                i = j + 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
                while at(i).is_alphanumeric() || at(i) == '_' {
                    i += 1;
                }
            }
        } else if c.is_alphanumeric() || c == '_' {
            let mut word = String::new();
            while at(i).is_alphanumeric() || at(i) == '_' {
                word.push(chars[i]);
                i += 1;
            }
            out.push((Token::Word(word), start));
        } else {
            out.push((Token::Mark(c), start));
            i += 1;
        }
    }
    out
}

/// Where a raw string starting at `i` opens its quote, and how many `#` it
/// is fenced with.
fn raw_string_at(chars: &[char], i: usize) -> Option<(usize, usize)> {
    let mut j = i;
    if chars.get(j) == Some(&'b') || chars.get(j) == Some(&'c') {
        j += 1;
    }
    if chars.get(j) != Some(&'r') {
        return None;
    }
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while chars.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    (chars.get(j) == Some(&'"')).then_some((j, hashes))
}

/// What an outer attribute says that matters here: whether it compiles what
/// it marks only for tests, and a module's path.
#[derive(Default)]
struct Attributes {
    test: bool,
    path: Option<String>,
}

/// Reads the attribute whose `#` is at `i`, and answers with where it ends.
fn attribute(tokens: &[(Token, usize)], i: usize, into: &mut Attributes) -> usize {
    let mut j = i + 1;
    if tokens.get(j).map(|t| &t.0) == Some(&Token::Mark('!')) {
        j += 1;
    }
    let mut depth = 0;
    let begin = j;
    while j < tokens.len() {
        match tokens[j].0 {
            Token::Mark('[') => depth += 1,
            Token::Mark(']') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let inner: Vec<&Token> = tokens[begin..j].iter().map(|t| &t.0).collect();
    let word = |k: usize, w: &str| matches!(inner.get(k), Some(Token::Word(x)) if x == w);
    let mark = |k: usize, m: char| inner.get(k) == Some(&&Token::Mark(m));
    // `cfg(test)`, or `cfg(all(..., test, ...))`, which compile only for
    // tests.
    if word(1, "cfg") && mark(2, '(') {
        if word(3, "test") && mark(4, ')') {
            into.test = true;
        }
        if word(3, "all") && mark(4, '(') {
            // `test` as one of `all`'s own arguments, not inside another.
            let mut depth = 0;
            for (k, token) in inner.iter().enumerate().skip(5) {
                match token {
                    Token::Mark('(') => depth += 1,
                    Token::Mark(')') if depth == 0 => break,
                    Token::Mark(')') => depth -= 1,
                    Token::Word(w) if depth == 0 && w == "test" && !mark(k + 1, '(') => {
                        into.test = true;
                    }
                    _ => {}
                }
            }
        }
    }
    if word(1, "path") && mark(2, '=') {
        if let Some(Token::Str(path)) = inner.get(3) {
            into.path = Some(path.clone());
        }
    }
    j + 1
}

/// Where the item starting at `i` ends: past a `;` or `,` at its own depth,
/// or the brace that closes its body.
fn item_end(tokens: &[(Token, usize)], i: usize) -> usize {
    let mut depth = 0i32;
    let mut j = i;
    while j < tokens.len() {
        match tokens[j].0 {
            Token::Mark('(' | '[' | '{') => depth += 1,
            Token::Mark(')' | ']') => {
                depth -= 1;
                if depth < 0 {
                    return j;
                }
            }
            Token::Mark('}') => {
                depth -= 1;
                if depth <= 0 {
                    return j + usize::from(depth == 0);
                }
            }
            Token::Mark(';' | ',') if depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    j
}

/// A string literal, or a word in a path, in code that is compiled outside
/// tests.
struct Literal {
    file: PathBuf,
    line: usize,
    text: String,
    /// A word in a path, such as `codex_harness` in `codex_harness::ID`,
    /// rather than a string literal.
    path: bool,
}

/// Whether the word at `i` is a step of a path: followed or preceded by
/// `::`.
fn in_path(tokens: &[(Token, usize)], i: usize) -> bool {
    let colons = |a: usize, b: usize| {
        tokens.get(a).map(|t| &t.0) == Some(&Token::Mark(':'))
            && tokens.get(b).map(|t| &t.0) == Some(&Token::Mark(':'))
    };
    colons(i + 1, i + 2) || (i >= 2 && colons(i - 2, i - 1))
}

/// Walks the module tree from `file`, gathering every file reached and the
/// string literals of the code compiled outside tests.
fn walk(
    file: &Path,
    children: &Path,
    test: bool,
    reached: &mut BTreeSet<PathBuf>,
    literals: &mut Vec<Literal>,
) {
    if !reached.insert(file.to_path_buf()) {
        return;
    }
    let source = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file:?}: {e}"));
    let tokens = tokens(&source);
    // The attributes read and not yet given to an item, those of the item
    // they were given to and where it ends, and where code compiled only
    // for tests ends, while inside it.
    let mut pending: Option<Attributes> = None;
    let mut item = Attributes::default();
    let mut item_until = 0;
    let mut test_until = 0;
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].0 == Token::Mark('#') {
            i = attribute(&tokens, i, pending.get_or_insert_with(Attributes::default));
            continue;
        }
        if let Some(attributes) = pending.take() {
            item = attributes;
            item_until = item_end(&tokens, i);
            if item.test {
                test_until = test_until.max(item_until);
            }
        }
        let in_test = test || i < test_until;
        let path = item.path.as_ref().filter(|_| i < item_until);
        match &tokens[i].0 {
            Token::Word(word) if word == "mod" => {
                let declared = match (tokens.get(i + 1), tokens.get(i + 2)) {
                    (Some((Token::Word(name), _)), Some((Token::Mark(';'), _))) => {
                        Some(name.clone())
                    }
                    _ => None,
                };
                if let Some(name) = declared {
                    let child = match path {
                        Some(path) => file.parent().unwrap().join(path),
                        None if children.join(format!("{name}.rs")).is_file() => {
                            children.join(format!("{name}.rs"))
                        }
                        None => children.join(&name).join("mod.rs"),
                    };
                    let grandchildren = if child.ends_with("mod.rs") {
                        child.parent().unwrap().to_path_buf()
                    } else {
                        child.with_extension("")
                    };
                    walk(&child, &grandchildren, in_test, reached, literals);
                }
            }
            Token::Str(text) if !in_test => literals.push(Literal {
                file: file.to_path_buf(),
                line: tokens[i].1,
                text: text.clone(),
                path: false,
            }),
            Token::Word(word) if !in_test && in_path(&tokens, i) => literals.push(Literal {
                file: file.to_path_buf(),
                line: tokens[i].1,
                text: word.clone(),
                path: true,
            }),
            _ => {}
        }
        i += 1;
    }
}

/// The source files of the crate below `dir`.
fn sources(dir: &Path, into: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.insert(path);
        }
    }
}

/// The top-level module `file` is in, under `src`.
fn module_of(src: &Path, file: &Path) -> String {
    file.strip_prefix(src)
        .unwrap()
        .components()
        .next()
        .unwrap()
        .as_os_str()
        .to_string_lossy()
        .trim_end_matches(".rs")
        .to_string()
}

/// The harness whose own module `module` is: the first of `ids` whose first
/// word the module's name begins with.
fn owner<'a>(module: &str, ids: &[&'a str]) -> Option<&'a str> {
    ids.iter()
        .copied()
        .find(|id| module.starts_with(id.split('-').next().unwrap()))
}

/// What the guard finds in the crate at `src`, for the harnesses `ids`.
struct Found {
    /// The literals of a harness's id in code compiled outside tests and
    /// outside that harness's own modules, as `file:line id`.
    literals: Vec<String>,
    /// The paths into a harness's own modules from code compiled outside
    /// tests and outside them, as `file:line module`.
    paths: Vec<String>,
    /// Every file the module tree reaches.
    reached: BTreeSet<PathBuf>,
}

fn misplaced(src: &Path, ids: &[&str]) -> Found {
    let mut reached = BTreeSet::new();
    let mut literals = Vec::new();
    walk(&src.join("lib.rs"), src, false, &mut reached, &mut literals);
    let mut binaries = BTreeSet::new();
    sources(&src.join("bin"), &mut binaries);
    for binary in binaries {
        if binary.parent() == Some(&src.join("bin")) {
            let children = binary.with_extension("");
            walk(&binary, &children, false, &mut reached, &mut literals);
        }
    }
    // The harnesses' own modules at the top of the tree, by name.
    let owned: BTreeSet<String> = reached
        .iter()
        .map(|file| module_of(src, file))
        .filter(|module| owner(module, ids).is_some())
        .collect();
    let at = |literal: &Literal| {
        format!(
            "{}:{} {}",
            literal.file.strip_prefix(src).unwrap().display(),
            literal.line,
            literal.text
        )
    };
    let mut found = Found {
        literals: Vec::new(),
        paths: Vec::new(),
        reached,
    };
    for literal in &literals {
        let here = owner(&module_of(src, &literal.file), ids);
        if literal.path {
            if owned.contains(&literal.text) && owner(&literal.text, ids) != here {
                found.paths.push(at(literal));
            }
        } else if ids.contains(&literal.text.as_str()) && here != Some(literal.text.as_str()) {
            found.literals.push(at(literal));
        }
    }
    found
}

/// The files outside a harness's own modules that still reach into them
/// outside tests, and how many paths each has, until the code that does is
/// moved into the harness or goes through the registry. A count here only
/// falls.
const REACHES_IN: &[(&str, usize)] = &[
    // The adapters for Claude Code and Codex, until they move into their
    // harnesses' modules.
    ("adapter.rs", 21),
    // The limit readers for each harness, which the limits module holds
    // beside its shared reading.
    ("limits.rs", 9),
    // The earlier keys of an account's directories, read by harness.
    ("settings.rs", 4),
    // Claude Code's history and carry hold what the others' share: the
    // quoting and keeping of a conversation's history, and reading a
    // program's version.
    ("antigravity_carry.rs", 1),
    ("antigravity_history.rs", 1),
    ("codex_carry.rs", 1),
    ("codex_rollout.rs", 1),
    ("going_on.rs", 1),
];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

#[test]
fn no_harness_id_is_written_out_outside_its_own_modules() {
    let registry = crate::adapter::Registry::default();
    let found = misplaced(&src(), &registry.agent_ids()).literals;
    assert!(
        found.is_empty(),
        "harness ids written out outside their harness's own modules; reach the harness through \
         the registry and its description, or move the code into the harness's modules:\n{}",
        found.join("\n")
    );
}

#[test]
fn only_the_files_listed_reach_into_a_harness_s_own_modules() {
    use std::collections::BTreeMap;

    let registry = crate::adapter::Registry::default();
    let mut reaching: BTreeMap<String, usize> = BTreeMap::new();
    for path in misplaced(&src(), &registry.agent_ids()).paths {
        *reaching
            .entry(path.split(':').next().unwrap().to_string())
            .or_default() += 1;
    }
    let listed: BTreeMap<String, usize> = REACHES_IN
        .iter()
        .map(|(file, count)| (file.to_string(), *count))
        .collect();
    assert_eq!(
        reaching, listed,
        "the paths into a harness's own modules from shared code are not those REACHES_IN \
         lists. Reach the harness through the registry and its description, or move the code \
         into its modules; where one went, lower its count"
    );
}

#[test]
fn every_source_file_is_reached_through_the_module_tree() {
    let registry = crate::adapter::Registry::default();
    let reached = misplaced(&src(), &registry.agent_ids()).reached;
    let mut all = BTreeSet::new();
    sources(&src(), &mut all);
    let unreached: Vec<_> = all.difference(&reached).collect();
    assert!(
        unreached.is_empty(),
        "files the guard does not read: {unreached:?}"
    );
}

#[test]
fn a_literal_or_path_is_counted_in_shared_code_and_passed_over_in_tests_and_its_own_modules() {
    let dir = crate::scratch::Scratch::new("harness-literals");
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "lib.rs",
        "mod shared;\nmod grok_install;\n#[cfg(test)]\n#[path = \"shared_stand_in.rs\"]\nmod stand_in;\n",
    );
    write(
        "shared.rs",
        concat!(
            "// \"grok-build\" in a comment\n",
            "const A: &str = \"grok-build\";\n",
            "const B: &str = r#\"grok-build\"#;\n",
            "const C: &str = \"grok-build is on the PATH\";\n",
            "const D: char = '\"';\n",
            "#[cfg(test)]\n",
            "const E: &str = \"grok-build\";\n",
            "#[cfg(all(test, unix))]\n",
            "fn f() { let _ = \"grok-build\"; }\n",
            "#[cfg(not(test))]\n",
            "fn g() { let _ = \"grok-build\"; }\n",
            "#[cfg(test)]\n",
            "mod tests { const F: &str = \"grok-build\"; }\n",
            "mod inner { const G: &str = \"grok-build\"; }\n",
            "#[cfg(all(unix, test))]\n",
            "fn h() { let _ = (\"grok-build\", crate::grok_install::H); }\n",
            "#[cfg(all(unix, not(test)))]\n",
            "fn i() { let _ = \"grok-build\"; }\n",
            "use crate::grok_install::H as J;\n",
            "fn k(grok_install: u8) { let _ = (grok_install, super::grok_install::H); }\n",
        ),
    );
    write(
        "grok_install.rs",
        "const H: &str = \"grok-build\";\nfn f() { crate::grok_install::H; }\n",
    );
    write(
        "shared_stand_in.rs",
        "const I: &str = \"grok-build\";\nfn f() { crate::grok_install::H; }\n",
    );
    let found = misplaced(&dir, &["grok-build"]);
    assert_eq!(
        found.literals,
        [
            "shared.rs:2 grok-build",
            "shared.rs:3 grok-build",
            "shared.rs:11 grok-build",
            "shared.rs:14 grok-build",
            "shared.rs:18 grok-build",
        ]
    );
    assert_eq!(
        found.paths,
        ["shared.rs:19 grok_install", "shared.rs:20 grok_install"]
    );
    assert_eq!(found.reached.len(), 4);
}
