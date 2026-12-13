use super::*;
use crate::scratch::Scratch;
use std::cell::RefCell;
use std::collections::HashMap;

const OLD: &[u8] = b"old binary";
const NEW: &[u8] = b"new binary";

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Net {
    answers: HashMap<String, Vec<u8>>,
    asked: RefCell<Vec<String>>,
}

impl Fetch for Net {
    fn get(&self, url: &str, _limit: u64) -> Result<Vec<u8>, String> {
        self.asked.borrow_mut().push(url.to_string());
        self.answers
            .get(url)
            .cloned()
            .ok_or_else(|| "the server answered 404".to_string())
    }
}

/// Prints the version the binary on disk says it has: its content stands in
/// for the program.
struct Says(&'static str);

impl Probe for Says {
    fn version(&self, exe: &Path) -> Result<String, String> {
        assert_eq!(std::fs::read(exe).unwrap(), NEW);
        Ok(self.0.to_string())
    }
}

fn release(tag: &str, asset: &str, body: &[u8], digest: Option<String>) -> Vec<u8> {
    let mut a = serde_json::json!({
        "name": asset,
        "browser_download_url": "https://example.test/download",
        "size": body.len(),
    });
    if let Some(d) = digest {
        a["digest"] = d.into();
    }
    serde_json::json!({ "tag_name": tag, "assets": [a] })
        .to_string()
        .into_bytes()
}

fn net(listing: Vec<u8>) -> Net {
    let mut answers = HashMap::new();
    answers.insert(format!("{RELEASES}/latest"), listing);
    answers.insert("https://example.test/download".to_string(), NEW.to_vec());
    Net {
        answers,
        asked: RefCell::default(),
    }
}

fn machine() -> Machine {
    Machine {
        os: "linux",
        arch: "x86_64",
    }
}

fn exe_in(dir: &Scratch) -> PathBuf {
    let exe = dir.join("chord-remote");
    std::fs::write(&exe, OLD).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    exe
}

fn run(
    net: &Net,
    probe: &dyn Probe,
    exe: &Path,
    current: &str,
    force: bool,
) -> Result<Outcome, Error> {
    Update {
        fetch: net,
        probe,
        verify: &[&Digest],
        machine: machine(),
        current,
        exe,
    }
    .run(&Options {
        version: None,
        force,
        ..Options::default()
    })
}

fn good() -> Vec<u8> {
    release(
        "v0.9.5",
        "chord-remote-linux-x86_64",
        NEW,
        Some(format!("sha256:{}", hex(NEW))),
    )
}

#[test]
fn a_newer_release_replaces_the_binary_and_keeps_its_mode() {
    let dir = Scratch::new("update-new");
    let exe = exe_in(&dir);
    let out = run(&net(good()), &Says("0.9.5"), &exe, "0.9.4", false).unwrap();
    assert_eq!(
        out,
        Outcome::Updated {
            from: "0.9.4".into(),
            to: "0.9.5".into()
        }
    );
    assert_eq!(std::fs::read(&exe).unwrap(), NEW);
    assert_eq!(
        std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert!(!dir.join("chord-remote.new").exists());
}

#[test]
fn the_same_version_is_left_alone_unless_forced() {
    let dir = Scratch::new("update-same");
    let exe = exe_in(&dir);
    let out = run(&net(good()), &Says("0.9.5"), &exe, "0.9.5", false).unwrap();
    assert_eq!(
        out,
        Outcome::Current {
            version: "0.9.5".into()
        }
    );
    assert_eq!(std::fs::read(&exe).unwrap(), OLD);
    let out = run(&net(good()), &Says("0.9.5"), &exe, "0.9.5", true).unwrap();
    assert!(matches!(out, Outcome::Updated { .. }));
}

#[test]
fn an_older_release_is_not_installed() {
    let dir = Scratch::new("update-older");
    let exe = exe_in(&dir);
    let out = run(&net(good()), &Says("0.9.5"), &exe, "1.0.0", false).unwrap();
    assert!(matches!(out, Outcome::Current { .. }));
    assert_eq!(std::fs::read(&exe).unwrap(), OLD);
}

#[test]
fn a_digest_mismatch_is_refused_and_the_binary_untouched() {
    let dir = Scratch::new("update-digest");
    let exe = exe_in(&dir);
    let listing = release(
        "v0.9.5",
        "chord-remote-linux-x86_64",
        NEW,
        Some(format!("sha256:{}", hex(b"something else"))),
    );
    let e = run(&net(listing), &Says("0.9.5"), &exe, "0.9.4", false).unwrap_err();
    assert!(e.0.contains("does not match"), "{e}");
    assert_eq!(std::fs::read(&exe).unwrap(), OLD);
    assert!(!dir.join("chord-remote.new").exists());
}

#[test]
fn a_size_mismatch_and_a_missing_digest_are_refused() {
    let dir = Scratch::new("update-size");
    let exe = exe_in(&dir);
    let mut listing: serde_json::Value = serde_json::from_slice(&good()).unwrap();
    listing["assets"][0]["size"] = 3.into();
    let e = run(
        &net(listing.to_string().into_bytes()),
        &Says("0.9.5"),
        &exe,
        "0.9.4",
        false,
    )
    .unwrap_err();
    assert!(e.0.contains("bytes"), "{e}");
    let none = release("v0.9.5", "chord-remote-linux-x86_64", NEW, None);
    let e = run(&net(none), &Says("0.9.5"), &exe, "0.9.4", false).unwrap_err();
    assert!(e.0.contains("no digest"), "{e}");
    assert_eq!(std::fs::read(&exe).unwrap(), OLD);
}

#[test]
fn a_binary_that_says_another_version_is_not_installed() {
    let dir = Scratch::new("update-probe");
    let exe = exe_in(&dir);
    let e = run(&net(good()), &Says("0.9.4"), &exe, "0.9.4", true).unwrap_err();
    assert!(e.0.contains("not 0.9.5"), "{e}");
    assert_eq!(std::fs::read(&exe).unwrap(), OLD);
    assert!(!dir.join("chord-remote.new").exists());
}

#[test]
fn a_homebrew_path_is_refused_without_asking_the_network() {
    let dir = Scratch::new("update-brew");
    let cellar = dir.join("Cellar/chord-remote/0.9.4/bin");
    std::fs::create_dir_all(&cellar).unwrap();
    let exe = cellar.join("chord-remote");
    std::fs::write(&exe, OLD).unwrap();
    let network = net(good());
    let out = run(&network, &Says("0.9.5"), &exe, "0.9.4", false).unwrap();
    let Outcome::Refused(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("brew upgrade chord-remote"));
    assert!(network.asked.borrow().is_empty());
    assert!(by_homebrew(Path::new("/opt/homebrew/bin/chord-remote")));
    assert!(!by_homebrew(Path::new("/home/dev/.chord/bin/chord-remote")));
}

#[test]
fn a_release_without_this_machines_asset_is_an_error() {
    let dir = Scratch::new("update-missing");
    let exe = exe_in(&dir);
    let listing = release(
        "v0.9.5",
        "chord-remote-darwin-aarch64",
        NEW,
        Some(format!("sha256:{}", hex(NEW))),
    );
    let e = run(&net(listing), &Says("0.9.5"), &exe, "0.9.4", false).unwrap_err();
    assert!(e.0.contains("chord-remote-linux-x86_64"), "{e}");
}

#[test]
fn a_version_given_is_asked_for_by_tag() {
    let dir = Scratch::new("update-tag");
    let exe = exe_in(&dir);
    let mut network = net(good());
    let listing = network
        .answers
        .remove(&format!("{RELEASES}/latest"))
        .unwrap();
    network
        .answers
        .insert(format!("{RELEASES}/tags/v0.9.5"), listing);
    let out = Update {
        fetch: &network,
        probe: &Says("0.9.5"),
        verify: &[&Digest],
        machine: machine(),
        current: "0.9.4",
        exe: &exe,
    }
    .run(&Options {
        version: Some("0.9.5".into()),
        force: false,
        ..Options::default()
    })
    .unwrap();
    assert!(matches!(out, Outcome::Updated { .. }));
}

#[test]
fn versions_order_as_semver_does() {
    assert_eq!(compare("0.9.10", "0.9.9"), Ordering::Greater);
    assert_eq!(compare("v1.0.0", "1.0.0"), Ordering::Equal);
    assert_eq!(compare("1.0.0-beta.1", "1.0.0"), Ordering::Less);
    assert_eq!(compare("1.0.0-beta.2", "1.0.0-beta.10"), Ordering::Less);
    assert_eq!(compare("1.0.0-beta.1", "0.9.9"), Ordering::Greater);
}

/// A listing of releases as GitHub gives it, newest made first: each a tag,
/// whether it is a draft, and the asset for this machine.
fn listing(releases: &[(&str, bool)]) -> Vec<u8> {
    let list: Vec<serde_json::Value> = releases
        .iter()
        .map(|(tag, draft)| {
            let mut release: serde_json::Value = serde_json::from_slice(&release(
                tag,
                "chord-remote-linux-x86_64",
                NEW,
                Some(format!("sha256:{}", hex(NEW))),
            ))
            .unwrap();
            release["draft"] = (*draft).into();
            release["prerelease"] = tag.contains('-').into();
            release
        })
        .collect();
    serde_json::to_vec(&list).unwrap()
}

#[test]
fn the_beta_channel_takes_the_newest_release_of_all_but_drafts() {
    let dir = Scratch::new("update-beta");
    let exe = exe_in(&dir);
    let mut network = net(release("v0.8.0", "x", NEW, None));
    network.answers.insert(
        format!("{RELEASES}?per_page=30"),
        listing(&[
            ("v1.0.0-beta.23", true),
            ("v1.0.0-beta.22", false),
            ("v0.8.0", false),
            ("v1.0.0-beta.21", false),
        ]),
    );
    let out = Update {
        fetch: &network,
        probe: &Says("1.0.0-beta.22"),
        verify: &[&Digest],
        machine: machine(),
        current: "1.0.0-beta.21",
        exe: &exe,
    }
    .run(&Options {
        channel: Channel::Beta,
        ..Options::default()
    })
    .unwrap();
    assert_eq!(
        out,
        Outcome::Updated {
            from: "1.0.0-beta.21".into(),
            to: "1.0.0-beta.22".into()
        }
    );
    assert!(!network
        .asked
        .borrow()
        .contains(&format!("{RELEASES}/latest")));

    // A stable release newer than every pre-release is the beta channel's
    // too.
    let dir = Scratch::new("update-beta-stable");
    let exe = exe_in(&dir);
    let mut network = net(release("v0.8.0", "x", NEW, None));
    network.answers.insert(
        format!("{RELEASES}?per_page=30"),
        listing(&[("v1.0.0", false), ("v1.0.0-beta.22", false)]),
    );
    let out = Update {
        fetch: &network,
        probe: &Says("1.0.0"),
        verify: &[&Digest],
        machine: machine(),
        current: "1.0.0-beta.22",
        exe: &exe,
    }
    .run(&Options {
        channel: Channel::Beta,
        ..Options::default()
    })
    .unwrap();
    assert!(matches!(out, Outcome::Updated { to, .. } if to == "1.0.0"));
}

#[test]
fn the_stable_channel_never_takes_a_pre_release() {
    let dir = Scratch::new("update-stable");
    let exe = exe_in(&dir);
    let network = net(release(
        "v0.8.0",
        "chord-remote-linux-x86_64",
        NEW,
        Some(format!("sha256:{}", hex(NEW))),
    ));
    let out = run(&network, &Says("0.8.0"), &exe, "1.0.0-beta.21", false).unwrap();
    assert_eq!(
        out,
        Outcome::Current {
            version: "1.0.0-beta.21".into()
        }
    );
    assert_eq!(
        network.asked.borrow().as_slice(),
        [format!("{RELEASES}/latest")]
    );
}

#[test]
fn a_binary_follows_the_channel_it_was_installed_from() {
    let home = Scratch::new("update-channel");
    // Nothing kept: a pre-release follows betas, a release the stable one.
    assert_eq!(
        resolve_channel(home.path(), None, "1.0.0-beta.21"),
        Channel::Beta
    );
    assert_eq!(resolve_channel(home.path(), None, "1.0.0"), Channel::Stable);
    // Once kept, a release on the beta channel stays on it.
    keep_channel(home.path(), Channel::Beta).unwrap();
    assert_eq!(resolve_channel(home.path(), None, "1.0.0"), Channel::Beta);
    // Asked for, it is the one taken.
    assert_eq!(
        resolve_channel(home.path(), Some(Channel::Stable), "1.0.0"),
        Channel::Stable
    );
    keep_channel(home.path(), Channel::Stable).unwrap();
    assert_eq!(
        resolve_channel(home.path(), None, "1.0.0-beta.21"),
        Channel::Stable
    );
    // A kept file that does not read is no channel.
    std::fs::write(channel_path(home.path()), "nightly").unwrap();
    assert_eq!(
        resolve_channel(home.path(), None, "1.0.0-beta.21"),
        Channel::Beta
    );
    assert_eq!(Channel::parse("beta\n"), Some(Channel::Beta));
}
