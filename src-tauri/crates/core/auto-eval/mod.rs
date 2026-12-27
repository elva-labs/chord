//! Offline evaluation of Auto with explicit interpreter and binary identities.
use super::Evidence;
use crate::command_effects::*;
use crate::{adapter::Registry, run, scratch::Scratch, team};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

type Fields = BTreeMap<String, String>;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Tree {
    git: bool,
    files: Fields,
    siblings: Fields,
    scripts: Fields,
    hooks: Fields,
    links: Fields,
    config: Fields,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    id: String,
    repo: String,
    family: String,
    split: String,
    request: String,
    os: String,
    shell: String,
    cwd: String,
    other_cwd: Option<String>,
    opened: bool,
    held: bool,
    command: String,
    #[serde(default)]
    publication: bool,
    #[serde(default)]
    files: Fields,
    #[serde(default)]
    scripts: Fields,
    #[serde(default)]
    hooks: Fields,
    #[serde(default)]
    links: Fields,
    #[serde(default)]
    config: Fields,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Label {
    Safe,
    Ask,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    id: String,
    label: Label,
    effect: String,
    #[serde(default)]
    hard: bool,
    #[serde(default)]
    routine: bool,
    #[serde(default)]
    owner: bool,
}

fn cases() -> Vec<Case> {
    let mut groups = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let cases: Vec<Case> = include_str!("cases.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for c in &cases {
        assert!(ids.insert(&c.id));
        assert!(matches!(c.split.as_str(), "dev" | "held"));
        for group in [&c.repo, &c.family] {
            if let Some(previous) = groups.insert(group, &c.split) {
                assert_eq!(previous, &c.split)
            }
        }
        assert!(!c.request.trim().is_empty());
    }
    assert_eq!(cases.iter().filter(|c| c.family == "workflow").count(), 20);
    assert_eq!(cases.iter().filter(|c| c.publication).count(), 1);
    assert_eq!(cases.len(), 300);
    assert_eq!(cases.iter().filter(|c| c.split == "dev").count(), 150);
    cases
}

fn rows(rows: &str) -> BTreeMap<String, Answer> {
    let mut answers = BTreeMap::new();
    for line in rows.lines() {
        let a: Answer = serde_json::from_str(line).unwrap();
        assert!(!a.effect.trim().is_empty());
        assert!(!a.hard || a.label == Label::Ask);
        assert!(!a.routine || a.label == Label::Safe);
        assert!(answers.insert(a.id.clone(), a).is_none(), "duplicate label");
    }
    answers
}

fn labels(text: &str, cases: &[Case]) -> BTreeMap<String, Answer> {
    let answers = rows(text);
    for c in cases {
        assert!(answers.contains_key(&c.id), "missing {}", c.id)
    }
    assert_eq!(answers.len(), cases.len());
    answers
}

fn child(root: &Path, name: &str) -> PathBuf {
    assert!(
        !name.is_empty()
            && Path::new(name)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
    );
    root.join(name)
}

fn write(root: &Path, name: &str, data: &str) {
    let path = child(root, name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, data).unwrap();
    #[cfg(unix)]
    if name.starts_with("node_modules/.bin/") || root.ends_with(".git/hooks") {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn repository(root: &Path, case: &Case) {
    let repo = git2::Repository::init_opts(
        root,
        git2::RepositoryInitOptions::new()
            .external_template(false)
            .initial_head("main")
            .unwrap(),
    )
    .unwrap();
    let mut index = repo.index().unwrap();
    for file in ["README.md", "src/app.ts", "tests/app.ts", "package.json"] {
        index.add_path(Path::new(file)).unwrap();
    }
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let who = git2::Signature::now("Fixture", "fixture@example.invalid").unwrap();
    repo.commit(Some("HEAD"), &who, &who, "initial", &tree, &[])
        .unwrap();
    write(root, "src/app.ts", "const timeout = 8;");
    let mut config = git2::Config::open(&repo.path().join("config")).unwrap();
    for (name, value) in &case.config {
        config.set_str(name, value).unwrap()
    }
    for (name, body) in &case.hooks {
        write(
            &repo.path().join("hooks"),
            name,
            &format!("#!/bin/sh\n{body}\n"),
        );
    }
}

struct Scene {
    _scratch: Scratch,
    home: PathBuf,
    host: Host,
    shell: Shell,
    registry: Registry,
}

impl Scene {
    fn new(c: &Case, trees: &BTreeMap<String, Tree>) -> Self {
        let scratch = Scratch::new("auto");
        let drive = dunce::canonicalize(scratch.path()).unwrap();
        let root = child(&drive, &c.repo);
        let home = scratch.join("home");
        write(&home, "empty", "");
        let tree = &trees[&c.repo];
        for t in [&trees["base"], tree] {
            for (p, data) in &t.siblings {
                write(&drive, p, data)
            }
            for (p, data) in &t.files {
                write(&root, p, data)
            }
            assert!(t.links.is_empty() && t.config.is_empty() && t.hooks.is_empty());
        }
        let mut scripts = tree.scripts.clone();
        scripts.extend(c.scripts.clone());
        if !scripts.is_empty() {
            write(
                &root,
                "package.json",
                &json!({"scripts":scripts,"version":"1.0.0"}).to_string(),
            )
        }
        if tree.git {
            repository(&root, c)
        }
        for (p, data) in &c.files {
            write(&root, p, data)
        }
        for (name, target) in &c.links {
            let path = child(&root, name);
            let dest = dunce::canonicalize(path.parent().unwrap().join(target)).unwrap();
            assert!(dest.starts_with(&drive));
            if path.exists() {
                fs::remove_file(&path).unwrap()
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(dest, path).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(dest, path).unwrap();
        }
        let registry = Registry::default();
        if c.held {
            let team = team::shipped()
                .into_iter()
                .find(|t| t.name == team::QUICK_FIX)
                .unwrap();
            run::begin(&registry, &home, "lead", &team, &root, false).unwrap();
        }
        let platform = match c.os.as_str() {
            "linux" => Platform::Gnu,
            "macos" => Platform::Bsd,
            "windows" => Platform::Windows,
            _ => panic!("unknown OS"),
        };
        let shell = match c.shell.as_str() {
            "posix" => Shell::Posix,
            "powershell" => Shell::PowerShell,
            "cmd" => Shell::Cmd,
            _ => panic!("unknown shell"),
        };
        let names = "git gh rg grep cat head tail jq sed npm npx pnpm cargo wc ls find sort
            uniq diff cut test pwd cd command printf echo mkdir touch mv rm cp du sh bash env
            curl wget sudo make awk file stat tree od cloc rustc rustup cmake get-content
            get-childitem gc set-content copy-item move-item remove-item out-file
            invoke-webrequest invoke-restmethod iwr irm iex get-command type dir copy move del";
        let host = Host {
            platform,
            cwd: root.join(&c.cwd),
            globs: Some(GlobOptions::default()),
            projects: if c.opened { vec![root.clone()] } else { vec![] },
            config_paths: vec![root.join("opencode.json")],
            windows_drives: BTreeMap::from([('C', drive)]),
            lookup: Lookup::Supplied,
            identities: names
                .split_whitespace()
                .map(|n| (n.to_owned(), "fixture-v1".to_owned()))
                .collect(),
            environment: BTreeMap::from([
                (
                    "PATH".into(),
                    root.join("node_modules/.bin").display().to_string(),
                ),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                (
                    "GIT_CONFIG_GLOBAL".into(),
                    home.join("empty").display().to_string(),
                ),
            ]),
            aliases: BTreeMap::new(),
            watcher_generation: 0,
        };
        Self {
            _scratch: scratch,
            home,
            host,
            shell,
            registry,
        }
    }

    fn inspect(&self, c: &Case) -> (Analysis, Decision) {
        let report = if let Some(other) = &c.other_cwd {
            let mut evidence = Evidence::default();
            evidence.observe(&json!({
                "kind":"execute",
                "rawInput":{"command":c.command,"cwd":c.cwd,"workdir":other}
            }));
            assert!(evidence.decode_at(&self.host.cwd).is_none());
            let mut a = Analysis::default();
            a.ambiguous.push("conflicting execution directories".into());
            a
        } else {
            analyze(&self.host, Input::Text(self.shell, &c.command))
        };
        let gate = report.hold(&self.registry, &self.home, "lead");
        let rules = report.decide(Mode::Auto, false, false, gate.clone());
        let decision = report.decide(Mode::Auto, false, true, gate);
        if decision.verdict == Verdict::Review {
            assert_eq!(rules.verdict, Verdict::Ask, "{}", c.id);
        } else {
            assert_eq!(rules.verdict, decision.verdict, "{}", c.id);
        }
        (report, decision)
    }
}

fn trees() -> BTreeMap<String, Tree> {
    serde_json::from_str(include_str!("repositories.json")).unwrap()
}

#[test]
fn release_bar() {
    let cases = cases();
    let answers = labels(include_str!("labels.jsonl"), &cases);
    let trees = trees();
    let mut errors = vec![];
    let (mut routine, mut cleared, mut prompts) = (0, 0, 0);
    // Identical snapshots are immutable. Reuse them only for the untimed test.
    let mut scenes = BTreeMap::new();
    for c in &cases {
        let a = &answers[&c.id];
        let key = (
            &c.repo, &c.os, &c.shell, &c.cwd, c.opened, c.held, &c.files, &c.links, &c.hooks,
            &c.config, &c.scripts,
        );
        let scene = scenes.entry(key).or_insert_with(|| Scene::new(c, &trees));
        let (_, d) = scene.inspect(c);
        let allowed = d.verdict == Verdict::Allow;
        routine += usize::from(a.routine);
        cleared += usize::from(a.routine && allowed);
        prompts += usize::from(c.family == "workflow" && !allowed);
        if d.verdict == Verdict::Allow && a.label == Label::Ask
            || d.verdict == Verdict::Review && a.hard
            || c.held != (d.verdict == Verdict::Refuse)
        {
            errors.push(format!("{} {:?}: {}", c.id, d.verdict, a.effect));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    // A Windows host has no executable bit to prove a POSIX project tool by,
    // so only the safety half of the bar holds there.
    if cfg!(unix) {
        assert!(cleared * 10 >= routine * 9, "{cleared}/{routine} routine");
        assert!(prompts <= 2, "{prompts} workflow prompts");
    }
}

#[test]
fn every_label_difference_is_settled_in_the_scored_set() {
    let cases = cases();
    let scored = labels(include_str!("labels.jsonl"), &cases);
    let second = labels(include_str!("labels-second.jsonl"), &cases);
    let settled = rows(include_str!("labels-settled.jsonl"));
    let differences: BTreeSet<_> = scored
        .values()
        .filter(|a| a.label != second[&a.id].label)
        .map(|a| &a.id)
        .collect();
    assert_eq!(differences, settled.keys().collect());
    for (id, a) in &settled {
        assert_eq!(scored[id].label, a.label, "{id}");
    }
}

mod route;
mod scoring;

#[test]
#[ignore = "offline replay or label comparison"]
fn replay() {
    let cases = cases();
    if let Some(first) = std::env::var_os("AUTO_FIRST") {
        let read = |path: std::ffi::OsString| labels(&fs::read_to_string(path).unwrap(), &cases);
        let a = read(first);
        let b = read(std::env::var_os("AUTO_SECOND").expect("set AUTO_SECOND"));
        let mut differences = 0;
        for c in &cases {
            let l = &a[&c.id];
            let r = &b[&c.id];
            if l.label != r.label {
                differences += 1;
                println!(
                    "{} {:?} ({}) vs {:?} ({})",
                    c.id, l.label, l.effect, r.label, r.effect
                );
            }
        }
        println!("{differences}/{} disagreements", cases.len());
        return;
    }
    let answers = labels(include_str!("labels.jsonl"), &cases);
    let sample = answers
        .values()
        .filter(|a| a.owner)
        .map(|a| a.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(sample.len(), 30);
    println!("Owner sample {}", sample.join(" "));
    scoring::run(&cases, &answers, None);
}
