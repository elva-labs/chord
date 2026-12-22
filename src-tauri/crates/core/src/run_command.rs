//! What a shell command hands over: the commands a shell runs from it,
//! read as the shell reads them, and which of those push or open or merge
//! a pull request.

/// Whether a shell command hands the work over: a pull request opened or
/// merged with gh or written to with gh api, or a push with git, as a
/// command the shell runs. That is the first word of a command, after
/// assignments, redirections and the wrappers in `WRAPPERS`, there or in a
/// command substitution, an `sh -c` string or an eval. A word that only
/// mentions a push, in a message or a search, is not one, and a dry run
/// does not count. A git command given an alias or an include with its own
/// `-c` or `--config-env` counts as a push, since the alias may be one.
/// The text of a here-document or a here-string is read as commands when a
/// shell or source on its command reads it, and otherwise only for the
/// commands an unquoted here-document substitutes. What is not known
/// before the command runs counts as a hand-over when it may be one: a
/// shell reading a pipe, a redirected input or a process substitution, git
/// or gh given the rest of their words by xargs, and a command or
/// subcommand named by an expansion or a placeholder. This stops mistakes,
/// not evasion: a push made by a script, by an alias or configuration set
/// beforehand, by a wrapper not listed, by find, parallel or `env -S`, by
/// another program such as an interpreter, or on another machine over ssh
/// is not seen.
pub fn hands_over(command: &str) -> bool {
    hands_over_in(command, 0)
}

/// What a push or a pull request sends, as its command names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// A branch, by its name under `refs/heads/`, in the repository of the
    /// folder `git -C` names with an absolute path, or with none named, of
    /// the folder the command runs in.
    Branch {
        name: String,
        dir: Option<std::path::PathBuf>,
    },
    /// The commit checked out in a folder, by the folder's absolute path.
    Head(std::path::PathBuf),
    /// The commit Git is actually sending, after peeling any tag.
    Commit {
        dir: std::path::PathBuf,
        id: git2::Oid,
    },
    /// A push with a known repository but no usable refspec.
    Repository(std::path::PathBuf),
    /// A pre-push line that requires checking every place.
    Other,
}

/// Commands that write nothing, which may take a pipe's output in a
/// command that hands the work over and still have it read by its words.
const WRITE_NOTHING: &[&str] = &["cat", "head", "tail"];

/// What the hand-overs in a shell command send, where each says it in its
/// own words, as [`hands_over`] reads the command: a git push given its
/// remote and refspecs whose sources are branches, or `HEAD` in a folder
/// named by `git -C` with an absolute path, and `gh pr create` or `gh pr
/// new` given one `--head`. Every other command in it is one of
/// `WRITE_NOTHING` given a pipe's output and writing to no file, since
/// what is sent is read before the command runs, and a command beside the
/// hand-over may move it first. None, for every folder to be judged, when
/// the command hands nothing over, runs any other command, or has a
/// here-document read for what it substitutes, or any hand-over in it says
/// no more than that. An absolute Git folder still identifies the repository.
/// Otherwise this includes a push with no refspec, whose branches the
/// configuration decides, or with `--all`, `--mirror`, `--tags`,
/// `--delete`, an option not known here, a refspec that is not a plain
/// branch or `-C` with a path that is not absolute; a pull request merged
/// or written with gh api, or opened with an option gh does not know or a
/// word that is not an option's; a command run by a wrapper, after an
/// assignment, under a name with a path, or read from a string, an eval or
/// a here-document. A line that defines an alias runs `alias`, so it is
/// none either.
pub fn sent(command: &str) -> Option<Vec<Sent>> {
    let mut lexer = Lexer {
        chars: command.chars().collect(),
        at: 0,
        found: Vec::new(),
        piped: Vec::new(),
        wrote: Vec::new(),
        bodies: Vec::new(),
        depth: 0,
        too_deep: false,
    };
    lexer.read(None, false);
    while lexer.at < lexer.chars.len() {
        lexer.double_quoted(&mut Words::default());
    }
    if lexer.too_deep || !lexer.bodies.is_empty() {
        return None;
    }
    let mut sent = Vec::new();
    for (at, words) in lexer.found.iter().enumerate() {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let piped = lexer.piped.contains(&at);
        if runs_a_hand_over(&words, 0, piped) {
            sent.extend(sent_by(&words)?);
        } else if !(piped
            && !lexer.wrote.contains(&at)
            && words
                .first()
                .is_some_and(|name| WRITE_NOTHING.contains(name)))
        {
            return None;
        }
    }
    (!sent.is_empty()).then_some(sent)
}

/// What one simple command that hands the work over sends, where its words
/// say it; see [`sent`].
fn sent_by(words: &[&str]) -> Option<Vec<Sent>> {
    let (first, rest) = words.split_first()?;
    match *first {
        "git" => git_sends(rest),
        "gh" => gh_sends(rest),
        _ => None,
    }
}

/// git's own options that change nothing about what a push sends.
const GIT_PLAIN: &[&str] = &["--no-pager", "-P", "--paginate", "--no-optional-locks"];

/// What git's words send, where they are a push named as [`sent`] says.
fn git_sends(words: &[&str]) -> Option<Vec<Sent>> {
    // The folder `-C` names, None where it is named from a path that is
    // not absolute.
    let mut dir: Option<Option<std::path::PathBuf>> = None;
    let mut rest = words.iter();
    loop {
        match *rest.next()? {
            "-C" => {
                let path = std::path::Path::new(*rest.next()?);
                dir = Some(if path.is_absolute() {
                    Some(path.to_path_buf())
                } else {
                    dir.flatten().map(|dir| dir.join(path))
                });
            }
            "push" => break,
            word if GIT_PLAIN.contains(&word) => {}
            _ => return None,
        }
    }
    let dir = match dir {
        Some(None) => return None,
        Some(Some(dir)) => Some(dir),
        None => None,
    };
    git_sources(rest.as_slice(), dir.as_ref())
        .or_else(|| dir.map(|dir| vec![Sent::Repository(dir)]))
}

fn git_sources(words: &[&str], dir: Option<&std::path::PathBuf>) -> Option<Vec<Sent>> {
    let mut rest = words.iter();
    let mut named = Vec::new();
    while let Some(&word) = rest.next() {
        if word == "--" {
            named.extend(rest.by_ref().copied());
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            match name {
                "push-option" if value.is_none() => {
                    rest.next()?;
                }
                "push-option" | "force-with-lease" | "signed" => {}
                "set-upstream"
                | "force"
                | "force-if-includes"
                | "no-force-if-includes"
                | "no-verify"
                | "verify"
                | "quiet"
                | "verbose"
                | "progress"
                | "no-progress"
                | "atomic"
                | "no-atomic"
                | "porcelain"
                | "ipv4"
                | "ipv6"
                | "thin"
                | "no-thin"
                | "follow-tags"
                | "no-follow-tags"
                | "no-signed"
                | "no-recurse-submodules"
                    if value.is_none() => {}
                _ => return None,
            }
        } else if let Some(flags) = word.strip_prefix('-').filter(|flags| !flags.is_empty()) {
            for (at, flag) in flags.char_indices() {
                match flag {
                    'u' | 'f' | 'q' | 'v' | '4' | '6' => {}
                    'o' => {
                        if at + 1 == flags.len() {
                            rest.next()?;
                        }
                        break;
                    }
                    _ => return None,
                }
            }
        } else {
            named.push(word);
        }
    }
    let (_remote, refspecs) = named.split_first()?;
    if refspecs.is_empty() {
        return None;
    }
    refspecs
        .iter()
        .map(|refspec| {
            let refspec = refspec.strip_prefix('+').unwrap_or(refspec);
            let source = refspec
                .split_once(':')
                .map_or(refspec, |(source, _)| source);
            if source == "HEAD" {
                return dir.cloned().map(Sent::Head);
            }
            plain_branch(source).map(|name| Sent::Branch {
                name,
                dir: dir.cloned(),
            })
        })
        .collect()
}

/// The options of `gh pr create`, gh's own among them, as long and short
/// names, that take the next word as their value.
const PR_CREATE_VALUED: &[(&str, char)] = &[
    ("title", 't'),
    ("body", 'b'),
    ("body-file", 'F'),
    ("base", 'B'),
    ("head", 'H'),
    ("assignee", 'a'),
    ("label", 'l'),
    ("milestone", 'm'),
    ("project", 'p'),
    ("reviewer", 'r'),
    ("template", 'T'),
    ("repo", 'R'),
];

/// The options of `gh pr create` that take no value, as long and short
/// names; `-` where there is no short one.
const PR_CREATE_PLAIN: &[(&str, char)] = &[
    ("draft", 'd'),
    ("dry-run", '-'),
    ("editor", 'e'),
    ("fill", 'f'),
    ("fill-first", '-'),
    ("fill-verbose", '-'),
    ("no-maintainer-edit", '-'),
    ("web", 'w'),
];

/// What gh's words send, where they open a pull request from one branch
/// named with `--head`. The words are read as gh reads them: each option's
/// value is the next word, or what follows its name, whatever it begins
/// with. An option `gh pr create` does not know, or a word that is
/// neither an option nor its value, says nothing.
fn gh_sends(words: &[&str]) -> Option<Vec<Sent>> {
    let found = subcommands(words, GH_VALUED);
    match found.as_slice() {
        [pr, create] if words[*pr] == "pr" && matches!(words[*create], "create" | "new") => {}
        _ => return None,
    }
    let mut heads = Vec::new();
    let mut rest = words
        .iter()
        .enumerate()
        .filter(|(at, _)| !found.contains(at))
        .map(|(_, word)| *word);
    while let Some(word) = rest.next() {
        if let Some(long) = word.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            if PR_CREATE_VALUED.iter().any(|(known, _)| *known == name) {
                let value = match value {
                    Some(value) => value,
                    None => rest.next()?,
                };
                if name == "head" {
                    heads.push(value);
                }
            } else if !PR_CREATE_PLAIN.iter().any(|(known, _)| *known == name) {
                return None;
            }
        } else {
            let flags = word.strip_prefix('-').filter(|flags| !flags.is_empty())?;
            for (at, flag) in flags.char_indices() {
                if PR_CREATE_VALUED.iter().any(|(_, short)| *short == flag) {
                    let attached = &flags[at + flag.len_utf8()..];
                    let value = match attached.strip_prefix('=') {
                        Some(value) => value,
                        None if attached.is_empty() => rest.next()?,
                        None => attached,
                    };
                    if flag == 'H' {
                        heads.push(value);
                    }
                    break;
                }
                if flag == '-' || !PR_CREATE_PLAIN.iter().any(|(_, short)| *short == flag) {
                    return None;
                }
            }
        }
    }
    match heads.as_slice() {
        [head] => plain_branch(head).map(|name| vec![Sent::Branch { name, dir: None }]),
        _ => None,
    }
}

/// A branch's name under `refs/heads/`, as a refspec's source or a
/// pull request's head names it, where it is plainly one: written short
/// or in full, with nothing git or the shell would read as more than a
/// name.
fn plain_branch(name: &str) -> Option<String> {
    let name = name.strip_prefix("refs/heads/").unwrap_or(name);
    let plain = !name.is_empty()
        && !name.starts_with(['-', '/', '.'])
        && !name.starts_with("refs/")
        && !name.ends_with(['/', '.'])
        && name != "HEAD"
        && name != "@"
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains("//")
        && !name.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '$' | '`')
        });
    plain.then(|| name.to_string())
}

/// How deep commands are read inside one another before the command
/// counts as a hand-over, unread.
const DEEPEST: u32 = 16;

fn hands_over_in(command: &str, depth: u32) -> bool {
    reads_a_hand_over(command, depth, true)
}

/// Whether the text hands the work over, read as commands when `whole`, or
/// else only for the commands it substitutes, as the shell expands an
/// unquoted here-document.
fn reads_a_hand_over(command: &str, depth: u32, whole: bool) -> bool {
    if depth > DEEPEST {
        return true;
    }
    let mut lexer = Lexer {
        chars: command.chars().collect(),
        at: 0,
        found: Vec::new(),
        piped: Vec::new(),
        wrote: Vec::new(),
        bodies: Vec::new(),
        depth: 0,
        too_deep: false,
    };
    if whole {
        lexer.read(None, false);
    }
    while lexer.at < lexer.chars.len() {
        lexer.double_quoted(&mut Words::default());
    }
    lexer.too_deep
        || lexer.found.iter().enumerate().any(|(at, words)| {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            runs_a_hand_over(&words, depth, lexer.piped.contains(&at))
        })
        || lexer
            .bodies
            .iter()
            .any(|(body, whole)| reads_a_hand_over(body, depth + 1, *whole))
}

/// Reads a command into its simple commands, each as its words with quotes
/// taken off and redirections left out, those in command substitutions
/// among them, and the text of its here-documents and here-strings that is
/// read, with whether it is read as commands: when a shell or source on
/// the same command reads it. A command substitution leaves a `$` in its
/// word, for what it puts there is not known, and a process substitution
/// leaves `<(` or `>(` as its word. A command whose input is redirected
/// from a file or a process is counted as given a pipe's output. An
/// arithmetic command and an array's words run nothing.
struct Lexer {
    chars: Vec<char>,
    at: usize,
    found: Vec<Vec<String>>,
    /// Which of the commands found read what a pipe gives them.
    piped: Vec<usize>,
    /// Which of the commands found have their output, or any other
    /// descriptor, written to a file.
    wrote: Vec<usize>,
    bodies: Vec<(String, bool)>,
    depth: u32,
    too_deep: bool,
}

/// The words of the simple command being read.
#[derive(Default)]
struct Words {
    words: Vec<String>,
    word: String,
    in_word: bool,
    quoted: bool,
    /// The next word is a redirection's target.
    target: bool,
    /// The next word is a here-document's delimiter, its tabs taken off
    /// when true.
    delimiter: Option<bool>,
    /// The delimiters of the command being read's here-documents, with
    /// whether their tabs are taken off and whether the delimiter is quoted.
    heredocs: Vec<(String, bool, bool)>,
    /// The here-documents whose text comes after the line, with whether
    /// their tabs are taken off and whether their text is read as commands
    /// or only for what it substitutes, or not read at all.
    waiting: Vec<(String, bool, Option<bool>)>,
    /// The next word is a here-string's.
    here_string: bool,
    /// The here-strings of the command being read.
    strings: Vec<String>,
    /// The here-strings read as commands.
    bodies: Vec<(String, bool)>,
    /// The command being read is given a pipe's output.
    piped: bool,
    /// The command being read writes a file through a redirection.
    wrote: bool,
    /// The words are an array's, which run nothing.
    list: bool,
}

impl Words {
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
    }

    fn end_word(&mut self) {
        if self.in_word {
            let word = std::mem::take(&mut self.word);
            if let Some(strip) = self.delimiter.take() {
                self.heredocs.push((word, strip, self.quoted));
            } else if self.here_string {
                self.here_string = false;
                self.strings.push(word);
            } else if self.target {
                self.target = false;
            } else {
                self.words.push(word);
            }
        }
        self.in_word = false;
        self.quoted = false;
    }

    fn end_command(
        &mut self,
        found: &mut Vec<Vec<String>>,
        piped: &mut Vec<usize>,
        wrote: &mut Vec<usize>,
    ) {
        self.end_word();
        self.target = false;
        let shell = self.words.iter().any(|word| {
            let name = word.rsplit('/').next().unwrap_or(word).to_ascii_lowercase();
            SHELLS.contains(&name.as_str()) || matches!(name.as_str(), "source" | ".")
        });
        for (delimiter, strip, quoted) in std::mem::take(&mut self.heredocs) {
            let read = (shell || !quoted).then_some(shell);
            self.waiting.push((delimiter, strip, read));
        }
        let strings = std::mem::take(&mut self.strings);
        if shell {
            self.bodies
                .extend(strings.into_iter().map(|text| (text, true)));
        }
        if self.list {
            self.words.clear();
        }
        let writes = std::mem::take(&mut self.wrote);
        if !self.words.is_empty() {
            if std::mem::take(&mut self.piped) {
                piped.push(found.len());
            }
            if writes {
                wrote.push(found.len());
            }
            found.push(std::mem::take(&mut self.words));
        }
    }

    /// Whether the word so far is a file descriptor a redirection names.
    fn is_descriptor(&self) -> bool {
        !self.quoted && !self.word.is_empty() && self.word.chars().all(|c| c.is_ascii_digit())
    }
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    /// Reads simple commands until `closer`, a `)` or a backtick that ends
    /// a command substitution or an array, or the end; an array's when
    /// `list`.
    fn read(&mut self, closer: Option<char>, list: bool) {
        self.depth += 1;
        if self.depth > DEEPEST {
            self.too_deep = true;
            self.at = self.chars.len();
            return;
        }
        let mut words = Words {
            list,
            ..Words::default()
        };
        let mut parens = 0u32;
        while let Some(c) = self.peek(0) {
            match c {
                '`' if closer == Some('`') => {
                    self.at += 1;
                    break;
                }
                ')' if closer == Some(')') && parens == 0 => {
                    self.at += 1;
                    break;
                }
                ' ' | '\t' => {
                    self.at += 1;
                    words.end_word();
                }
                '\n' => {
                    self.at += 1;
                    words.end_command(&mut self.found, &mut self.piped, &mut self.wrote);
                    for (delimiter, strip, read) in std::mem::take(&mut words.waiting) {
                        let body = self.heredoc(&delimiter, strip);
                        self.bodies.extend(read.map(|whole| (body, whole)));
                    }
                }
                '#' if !words.in_word => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '<' | '>' if self.peek(1) == Some('(') => {
                    words.end_word();
                    words.push(c);
                    words.push('(');
                    self.at += 2;
                    self.read(Some(')'), false);
                }
                '<' | '>' => self.redirection(&mut words),
                '&' if self.peek(1) == Some('>') => {
                    words.end_word();
                    self.at += 1;
                    self.redirection(&mut words);
                }
                '(' if self.peek(1) == Some('(') && !words.in_word => {
                    words.end_command(&mut self.found, &mut self.piped, &mut self.wrote);
                    self.at += 2;
                    let mut inner = 0u32;
                    while let Some(c) = self.peek(0) {
                        self.at += 1;
                        match c {
                            '(' => inner += 1,
                            ')' if inner == 0 && self.peek(0) == Some(')') => break,
                            ')' => inner = inner.saturating_sub(1),
                            _ => {}
                        }
                    }
                    self.at += 1;
                }
                '(' if words.word.ends_with('=') && is_assignment(&words.word) => {
                    self.at += 1;
                    self.read(Some(')'), true);
                }
                ';' | '|' | '&' | '(' | ')' => {
                    let or = c == '|' && self.peek(1) == Some('|');
                    let pipe = c == '|' && !or;
                    self.at += if or { 2 } else { 1 };
                    match c {
                        '(' => parens += 1,
                        ')' => parens = parens.saturating_sub(1),
                        _ => {}
                    }
                    words.end_command(&mut self.found, &mut self.piped, &mut self.wrote);
                    words.piped |= pipe;
                }
                '\\' => {
                    self.at += 1;
                    match self.peek(0) {
                        Some('\n') => self.at += 1,
                        Some(next) => {
                            self.at += 1;
                            words.quoted = true;
                            words.push(next);
                        }
                        None => words.push('\\'),
                    }
                }
                '\'' => {
                    self.at += 1;
                    words.quoted = true;
                    words.in_word = true;
                    while let Some(c) = self.peek(0) {
                        self.at += 1;
                        if c == '\'' {
                            break;
                        }
                        words.word.push(c);
                    }
                }
                '"' => {
                    self.at += 1;
                    words.quoted = true;
                    words.in_word = true;
                    self.double_quoted(&mut words);
                }
                '$' if self.peek(1) == Some('(') => {
                    self.at += 2;
                    self.read(Some(')'), false);
                    words.push('$');
                }
                '$' if self.peek(1) == Some('\'') => {
                    self.at += 2;
                    words.quoted = true;
                    words.in_word = true;
                    while let Some(c) = self.peek(0) {
                        self.at += 1;
                        match c {
                            '\'' => break,
                            '\\' => {
                                if let Some(next) = self.peek(0) {
                                    self.at += 1;
                                    words.word.push(next);
                                }
                            }
                            c => words.word.push(c),
                        }
                    }
                }
                '`' => {
                    self.at += 1;
                    self.read(Some('`'), false);
                    words.push('$');
                }
                c => {
                    self.at += 1;
                    words.push(c);
                }
            }
        }
        words.end_command(&mut self.found, &mut self.piped, &mut self.wrote);
        self.bodies.append(&mut words.bodies);
        self.depth -= 1;
    }

    /// Reads a double-quoted part of a word, after its opening quote,
    /// reading the commands substituted in it.
    fn double_quoted(&mut self, words: &mut Words) {
        while let Some(c) = self.peek(0) {
            match c {
                '"' => {
                    self.at += 1;
                    return;
                }
                '\\' => {
                    self.at += 1;
                    match self.peek(0) {
                        Some('\n') => self.at += 1,
                        Some(next @ ('$' | '`' | '"' | '\\')) => {
                            self.at += 1;
                            words.word.push(next);
                        }
                        _ => words.word.push('\\'),
                    }
                }
                '$' if self.peek(1) == Some('(') => {
                    self.at += 2;
                    self.read(Some(')'), false);
                    words.word.push('$');
                }
                '`' => {
                    self.at += 1;
                    self.read(Some('`'), false);
                    words.word.push('$');
                }
                c => {
                    self.at += 1;
                    words.word.push(c);
                }
            }
        }
    }

    /// Reads a redirection at `<`, `>` or after `&`: its operator, then its
    /// target or here-document delimiter as the next word, none of which
    /// is a word of the command.
    fn redirection(&mut self, words: &mut Words) {
        if words.is_descriptor() {
            words.word.clear();
            words.in_word = false;
        } else {
            words.end_word();
        }
        if self.peek(0) == Some('<') && self.peek(1) == Some('<') {
            if self.peek(2) == Some('<') {
                self.at += 3;
                words.here_string = true;
                return;
            }
            self.at += 2;
            let strip = self.peek(0) == Some('-');
            if strip {
                self.at += 1;
            }
            words.delimiter = Some(strip);
            return;
        }
        let input = self.peek(0) == Some('<') && self.peek(1) != Some('>');
        while self.peek(0).is_some_and(|c| matches!(c, '<' | '>')) {
            self.at += 1;
        }
        if self.peek(0).is_some_and(|c| matches!(c, '&' | '|')) {
            self.at += 1;
            if self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                    self.at += 1;
                }
                return;
            }
        }
        words.piped |= input;
        words.wrote |= !input;
        words.target = true;
    }

    /// Reads a here-document's lines through the one that ends it, and
    /// gives them back; all that is left when no line ends it.
    fn heredoc(&mut self, delimiter: &str, strip: bool) -> String {
        let mut body = String::new();
        while self.at < self.chars.len() {
            let start = self.at;
            while self.peek(0).is_some_and(|c| c != '\n') {
                self.at += 1;
            }
            let line: String = self.chars[start..self.at].iter().collect();
            if self.peek(0) == Some('\n') {
                self.at += 1;
            }
            let line = if strip {
                line.trim_start_matches('\t')
            } else {
                &line
            };
            if line == delimiter {
                break;
            }
            body.push_str(line);
            body.push('\n');
        }
        body
    }
}

/// Words before a command that set a variable for it.
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split_once('[').map_or(name, |(name, _)| name);
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Words of the shell's grammar that come before a command.
const KEYWORDS: &[&str] = &[
    "!", "{", "}", "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "case",
    "esac", "in", "[[", "]]",
];

/// Commands that run the command after them, with their options that take
/// the next word as their value; a command after any other is not read.
const WRAPPERS: &[(&str, &[&str])] = &[
    ("env", &["-u", "--unset", "-C", "--chdir"]),
    ("command", &[]),
    ("builtin", &[]),
    ("exec", &["-a"]),
    ("nohup", &[]),
    ("nice", &["-n", "--adjustment"]),
    ("time", &["-f", "--format", "-o", "--output"]),
    ("timeout", &["-s", "--signal", "-k", "--kill-after"]),
    (
        "sudo",
        &[
            "-u",
            "--user",
            "-g",
            "--group",
            "-p",
            "--prompt",
            "-C",
            "--close-from",
            "-D",
            "--chdir",
            "-r",
            "--role",
            "-t",
            "--type",
            "-U",
            "--other-user",
            "-T",
            "--command-timeout",
            "-h",
            "--host",
        ],
    ),
    ("doas", &["-u", "-C"]),
    ("stdbuf", &["-i", "-o", "-e"]),
    ("ionice", &["-c", "--class", "-n", "--classdata"]),
    ("setsid", &[]),
    ("caffeinate", &["-t", "-w"]),
    ("coproc", &[]),
    (
        "flock",
        &["-w", "--wait", "--timeout", "-E", "--conflict-exit-code"],
    ),
    ("watch", &["-n", "--interval", "-q", "--equexit"]),
    (
        "xargs",
        &[
            "-I",
            "-L",
            "-n",
            "-P",
            "-s",
            "-E",
            "-d",
            "-a",
            "--max-args",
            "--max-procs",
            "--delimiter",
            "--arg-file",
            "--max-lines",
            "--eof",
        ],
    ),
];

/// Shells whose `-c` string is a command of its own.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];

/// What a command that runs another gives it: more words from its input
/// when `fed`, and the string it puts its input in place of.
#[derive(Clone, Copy, Default)]
struct Feed<'a> {
    fed: bool,
    placeholder: Option<&'a str>,
}

impl Feed<'_> {
    /// Whether a word is not known before the command runs: made by an
    /// expansion, or put in place of the placeholder.
    fn unknown(&self, word: &str) -> bool {
        word.contains(['$', '*', '?'])
            || (word.contains('[') && word.contains(']'))
            || self
                .placeholder
                .is_some_and(|placeholder| word.contains(placeholder))
    }
}

/// Whether one simple command, as its words, hands the work over, the
/// command given a pipe's output when `piped`.
fn runs_a_hand_over(words: &[&str], depth: u32, piped: bool) -> bool {
    runs_fed(words, depth, piped, Feed::default())
}

/// Whether one simple command hands the work over, given what `feed` says
/// a command that runs it gives it. A command's name is read without
/// regard to case, as a file system that ignores case finds it, and a name
/// an expansion makes counts as git or gh for any words a push or a pull
/// request is made with, for words an expansion makes, or for none. A
/// subcommand an expansion or a placeholder makes counts as a push or a
/// pull request.
fn runs_fed<'a>(words: &[&'a str], depth: u32, piped: bool, mut feed: Feed<'a>) -> bool {
    let mut at = 0;
    loop {
        while words
            .get(at)
            .is_some_and(|word| is_assignment(word) || KEYWORDS.contains(word))
        {
            at += 1;
        }
        let Some(first) = words.get(at) else {
            return false;
        };
        let name = first
            .rsplit('/')
            .next()
            .unwrap_or(first)
            .to_ascii_lowercase();
        let name = name.as_str();
        let rest = &words[at + 1..];
        if feed.unknown(name) {
            return rest.is_empty()
                || rest.iter().any(|word| {
                    feed.unknown(word)
                        || matches!(
                            word.to_ascii_lowercase().as_str(),
                            "push" | "send-pack" | "pr" | "api"
                        )
                });
        }
        if let Some((wrapper, valued)) = WRAPPERS.iter().find(|(wrapper, _)| *wrapper == name) {
            let xargs = *wrapper == "xargs";
            feed.fed |= xargs;
            at += 1;
            while let Some(&word) = words.get(at).filter(|word| word.starts_with('-')) {
                at += 1;
                if word == "--" {
                    break;
                }
                if xargs {
                    if let Some(placeholder) = placeholder(word, words.get(at).copied()) {
                        feed.placeholder = Some(placeholder);
                    }
                }
                if *wrapper == "command" && matches!(word, "-v" | "-V") {
                    return false;
                }
                if valued.contains(&word) {
                    at += 1;
                }
            }
            match *wrapper {
                "timeout" | "flock" => at += 1,
                "coproc" if words.get(at + 1) == Some(&"{") => at += 1,
                "watch" => return hands_over_in(&words[at..].join(" "), depth + 1),
                _ => {}
            }
            if *wrapper == "flock" && matches!(words.get(at), Some(&("-c" | "--command"))) {
                return words
                    .get(at + 1)
                    .is_some_and(|script| hands_over_in(script, depth + 1));
            }
            continue;
        }
        return match name {
            "git" => git_hands_over(rest, feed),
            "git-push" => !dry_run(rest, true),
            "git-send-pack" => !dry_run(rest, false),
            "gh" => {
                let found: Vec<&str> = subcommands(rest, GH_VALUED)
                    .into_iter()
                    .map(|at| rest[at])
                    .collect();
                match found.as_slice() {
                    [first, ..] if feed.unknown(first) => true,
                    ["pr", second, ..] if feed.unknown(second) => true,
                    ["pr", "create" | "new" | "merge", ..] => true,
                    ["api", path, ..] if feed.unknown(path) => feed.fed || sends(rest),
                    ["api", ..] => feed.fed || writes_a_pull_request(rest),
                    [] | ["pr"] => feed.fed,
                    _ => false,
                }
            }
            "eval" => hands_over_in(&rest.join(" "), depth + 1),
            "source" | "." => rest
                .first()
                .is_some_and(|script| script_from_input(script, piped)),
            shell if SHELLS.contains(&shell) => match shell_string(rest) {
                Some(script) => hands_over_in(script, depth + 1),
                None => reads_its_input(rest, piped),
            },
            _ => false,
        };
    }
}

/// The string xargs puts its input in place of, given by the
/// option `word`, `next` the word after it: `-I` and its value, or `-i`
/// and `--replace`, `{}` unless one is given with it.
fn placeholder<'a>(word: &'a str, next: Option<&'a str>) -> Option<&'a str> {
    let given = |placeholder: &'a str| (!placeholder.is_empty()).then_some(placeholder);
    match word {
        "-I" => next.and_then(given),
        "-i" | "--replace" => Some("{}"),
        word => word
            .strip_prefix("--replace=")
            .or_else(|| word.strip_prefix("-I"))
            .or_else(|| word.strip_prefix("-i"))
            .and_then(given),
    }
}

/// Whether a script a shell runs is read from its input: a process
/// substitution, or, given a pipe's output when `piped`, `-` or the
/// input's device.
fn script_from_input(script: &str, piped: bool) -> bool {
    script.starts_with("<(")
        || script.starts_with("/dev/fd/")
        || (piped && matches!(script, "-" | "/dev/stdin"))
}

/// A shell's options that take the next word as their value.
const SHELL_VALUED: &[&str] = &["-o", "+o", "-O", "+O", "--rcfile", "--init-file"];

/// Whether a shell given no `-c` reads its commands from what its input
/// gives it, given a pipe's output when `piped`: given no script to run,
/// or given `-s`, or a script read from its input.
fn reads_its_input(words: &[&str], piped: bool) -> bool {
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if *word == "--" {
            continue;
        }
        if SHELL_VALUED.contains(word) {
            rest.next();
        } else if word.len() > 1 && (word.starts_with('-') || word.starts_with('+')) {
            if !word.starts_with("--") && word.contains('s') {
                return piped;
            }
        } else {
            return script_from_input(word, piped);
        }
    }
    piped
}

/// The string a shell given `-c`, alone or among other options, runs.
fn shell_string<'a>(words: &[&'a str]) -> Option<&'a str> {
    let mut given_c = false;
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if *word == "--" {
            continue;
        }
        if SHELL_VALUED.contains(word) {
            rest.next();
        } else if word.len() > 1 && (word.starts_with('-') || word.starts_with('+')) {
            given_c |= !word.starts_with("--") && word.contains('c');
        } else {
            return given_c.then_some(*word);
        }
    }
    None
}

/// Whether git's words hand the work over, given what `feed` says.
fn git_hands_over(words: &[&str], feed: Feed) -> bool {
    let at = subcommands(words, GIT_VALUED);
    if gives_an_alias(&words[..at.first().map_or(words.len(), |&at| at)]) {
        return true;
    }
    let found: Vec<String> = at
        .iter()
        .map(|&at| words[at].to_ascii_lowercase())
        .collect();
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    let unknown = |nth: usize| at.get(nth).is_some_and(|&at| feed.unknown(words[at]));
    match found.as_slice() {
        [_, ..] if unknown(0) => true,
        ["subtree", _, ..] if unknown(1) => true,
        ["push" | "send-pack", ..] => !dry_run(&words[at[0] + 1..], found[0] == "push"),
        ["subtree", "push", ..] => true,
        [] | ["subtree"] => feed.fed,
        _ => false,
    }
}

/// Whether git's own options give it an alias, with `-c` or
/// `--config-env`, the key in any case, or configuration an alias may be
/// in, with an include.
fn gives_an_alias(words: &[&str]) -> bool {
    let alias = |key: &str| {
        let key = key.to_ascii_lowercase();
        ["alias.", "include.", "includeif."]
            .iter()
            .any(|section| key.starts_with(section))
    };
    words.iter().enumerate().any(|(at, word)| match *word {
        "-c" | "--config-env" => words.get(at + 1).is_some_and(|key| alias(key)),
        word => word
            .strip_prefix("--config-env=")
            .or_else(|| word.strip_prefix("-c"))
            .is_some_and(alias),
    })
}

/// Whether a push's options make it a dry run, as git reads them: the
/// last of `--dry-run` and `--no-dry-run`, or for git push `-n` alone or
/// among short options, each written whole or cut short as git allows.
/// The value an option takes is never read as one, and an option cut so
/// short it may take a value is taken to.
fn dry_run(words: &[&str], short: bool) -> bool {
    let mut dry = false;
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if *word == "--" {
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            let cut = |whole: &str| name.len() >= 2 && whole.starts_with(name);
            if value.is_none() && PUSH_VALUED.iter().any(|whole| cut(whole)) {
                rest.next();
            }
            if name.len() >= 4 && "no-dry-run".starts_with(name) {
                dry = false;
            } else if cut("dry-run") {
                dry = true;
            }
        } else if let Some(flags) = word.strip_prefix('-').filter(|_| short) {
            for (at, flag) in flags.char_indices() {
                match flag {
                    'n' => dry = true,
                    'o' => {
                        if at + 1 == flags.len() {
                            rest.next();
                        }
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    dry
}

/// git push's long options that take the next word as their value.
const PUSH_VALUED: &[&str] = &[
    "push-option",
    "repo",
    "receive-pack",
    "exec",
    "recurse-submodules",
];

/// Whether the words after gh api write to a pull request or a branch: a
/// path or a query that names pull requests, merges, refs or a branch's
/// files, sent with a method or fields, which make the call one that
/// writes, or a query read from a file or the input, which is not seen.
fn writes_a_pull_request(words: &[&str]) -> bool {
    let names = words.iter().any(|word| {
        [
            "pulls",
            "PullRequest",
            "/merges",
            "merge-upstream",
            "git/refs",
            "/contents",
        ]
        .iter()
        .any(|name| word.contains(name))
    });
    let unread = words.contains(&"graphql")
        && words
            .iter()
            .any(|word| word.contains("=@") || word.starts_with("--input"));
    names && sends(words) || unread
}

/// Whether gh api's words send a method or fields, which make the call one
/// that writes.
fn sends(words: &[&str]) -> bool {
    words.iter().any(|word| {
        [
            "-X",
            "--method",
            "-f",
            "-F",
            "--field",
            "--raw-field",
            "--input",
        ]
        .iter()
        .any(|option| *word == *option || word.starts_with(&format!("{option}=")))
            || word.starts_with("-X")
    })
}

/// git's own options that take the next word as their value.
const GIT_VALUED: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
];
/// gh's own options that take the next word as their value.
const GH_VALUED: &[&str] = &["-R", "--repo", "--hostname"];

/// Where the first two words after a command's options are, skipping the
/// values of those that take one.
fn subcommands(words: &[&str], valued: &[&str]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut rest = words.iter().enumerate();
    while let Some((at, word)) = rest.next() {
        if valued.contains(word) {
            rest.next();
        } else if !word.starts_with('-') {
            found.push(at);
            if found.len() == 2 {
                break;
            }
        }
    }
    found
}
