use super::*;
use crate::scratch::Scratch;

/// The zsh on the machine, where there is one.
fn zsh() -> Option<PathBuf> {
    ["/bin/zsh", "/usr/bin/zsh"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

/// What `script` prints in a zsh started with `vars` alone and a PATH.
fn in_zsh(zsh: &Path, vars: &[(String, String)], script: &str) -> String {
    let out = std::process::Command::new(zsh)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(vars.iter().map(|(key, value)| (key, value)))
        .args(["-c", script])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// The harness is given the account's home, the daemon the user's, and
/// zsh Chord's folder, which holds its `.zshenv` once the variables are
/// made. The user's own `ZDOTDIR` goes along only where they have one.
#[test]
fn the_harness_runs_under_the_account_s_home_and_names_the_user_s() {
    let scratch = Scratch::new("account-home-vars");
    let home = scratch.join("ada");
    let account = scratch.join("agy-work");
    let vars = vars(&home, &account, &HashMap::new()).unwrap();
    let get = |key: &str| {
        vars.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(get("HOME"), Some(account.to_string_lossy().into_owned()));
    assert_eq!(get("CHORD_HOME"), Some(home.to_string_lossy().into_owned()));
    assert_eq!(
        get("ZDOTDIR"),
        Some(zdotdir(&home).to_string_lossy().into_owned())
    );
    assert_eq!(get("CHORD_ZDOTDIR"), None);
    assert_eq!(
        std::fs::read_to_string(zdotdir(&home).join(".zshenv")).unwrap(),
        ZSHENV
    );
    let env = HashMap::from([("ZDOTDIR".to_string(), "/home/ada/.zsh".to_string())]);
    let vars = super::vars(&home, &account, &env).unwrap();
    assert!(vars.contains(&("CHORD_ZDOTDIR".to_string(), "/home/ada/.zsh".to_string())));
}

/// A zsh started under the account's home has the user's home again, has
/// read the user's own `.zshenv` and, interactive, `.zshrc`, and passes
/// neither `ZDOTDIR` nor `CHORD_HOME` on to what it runs.
#[test]
fn a_zsh_under_the_account_s_home_gives_back_the_user_s_home_and_startup_files() {
    let Some(zsh) = zsh() else {
        return;
    };
    let scratch = Scratch::new("account-home-zsh");
    let home = scratch.join("ada");
    let account = scratch.join("agy-work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&account).unwrap();
    std::fs::write(home.join(".zshenv"), "export READ_ZSHENV=yes\n").unwrap();
    std::fs::write(home.join(".zshrc"), "export READ_ZSHRC=yes\n").unwrap();
    let vars = vars(&home, &account, &HashMap::new()).unwrap();
    let script = r#"print -r -- "$HOME|$READ_ZSHENV|${ZDOTDIR-unset}|${CHORD_HOME-unset}|$(/usr/bin/env | grep -c '^ZDOTDIR=\|^CHORD_HOME=')""#;
    assert_eq!(
        in_zsh(&zsh, &vars, script).trim(),
        format!("{}|yes|unset|unset|0", home.display())
    );
    let out = std::process::Command::new(&zsh)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(vars.iter().map(|(key, value)| (key, value)))
        .args(["-i", "-c", r#"print -r -- "$HOME|$READ_ZSHRC""#])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        said.trim().lines().last(),
        Some(format!("{}|yes", home.display()).as_str())
    );
}

/// Where the user keeps their startup files under a `ZDOTDIR` of their own,
/// zsh reads them from there and passes that `ZDOTDIR` on.
#[test]
fn a_zsh_under_the_account_s_home_reads_the_user_s_own_zdotdir() {
    let Some(zsh) = zsh() else {
        return;
    };
    let scratch = Scratch::new("account-home-zdotdir");
    let home = scratch.join("ada");
    let own = home.join(".config").join("zsh");
    let account = scratch.join("agy-work");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::create_dir_all(&account).unwrap();
    std::fs::write(own.join(".zshenv"), "export READ_OWN=yes\n").unwrap();
    std::fs::write(home.join(".zshenv"), "export READ_HOME=yes\n").unwrap();
    let env = HashMap::from([("ZDOTDIR".to_string(), own.to_string_lossy().into_owned())]);
    let vars = vars(&home, &account, &env).unwrap();
    let script = r#"print -r -- "$HOME|$READ_OWN|${READ_HOME-no}|$ZDOTDIR|${CHORD_ZDOTDIR-unset}""#;
    assert_eq!(
        in_zsh(&zsh, &vars, script).trim(),
        format!("{}|yes|no|{}|unset", home.display(), own.display())
    );
}
