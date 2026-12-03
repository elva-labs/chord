//! Asking who is at a Linux machine before the account key is shown.
//!
//! A package install ships a polkit action whose every default is
//! `auth_self`, so polkit asks the user's own password each time through
//! the desktop's authentication agent. Where that action is not installed,
//! as in the AppImage, or polkit cannot ask, because `pkcheck` is missing,
//! polkit errs or no authentication agent runs, Chord asks for the login
//! password in its own dialog and checks it through PAM's `login` service.
//!
//! Whether a user has no password at all cannot be read without root, so
//! there is no accepted failure here: an empty password passes only where
//! the system's PAM stack lets an empty password log in.

#[cfg(target_os = "linux")]
use zeroize::Zeroizing;

/// The polkit action that guards the account key.
pub(super) const ACTION_ID: &str = "com.elva-labs.agent-workbench.show-account-key";

/// Where a package install puts the action.
#[cfg(target_os = "linux")]
const ACTION_FILE: &str = "/usr/share/polkit-1/actions/com.elva-labs.agent-workbench.policy";

/// The PAM service the password is checked against. Debian, Ubuntu,
/// Fedora and Arch all ship it, and its auth stack is the one a console
/// login asks.
#[cfg(target_os = "linux")]
const PAM_SERVICE: &str = "login";

/// The error a check answers with when Chord must ask for the password
/// itself; asked again with the password, the check goes through PAM.
pub(crate) const NEEDS_PASSWORD: &str = "needs-password";

/// How to check who is at the machine.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Polkit,
    Pam,
    AskPassword,
}

/// A password given is checked through PAM. Without one, polkit asks where
/// its action is installed, and Chord asks for the password elsewhere.
fn first_step(password_given: bool, action_installed: bool) -> Step {
    if password_given {
        Step::Pam
    } else if action_installed {
        Step::Polkit
    } else {
        Step::AskPassword
    }
}

/// What `pkcheck` answered, by its exit status.
#[derive(Debug, PartialEq, Eq)]
enum PolkitAnswer {
    Authorized,
    NotAuthorized,
    /// No authentication agent could ask.
    NoAgent,
    /// The user dismissed the agent's dialog.
    Dismissed,
    /// polkit erred, or `pkcheck` could not be run or was killed.
    Unavailable,
}

fn polkit_answer(status: Option<i32>) -> PolkitAnswer {
    match status {
        Some(0) => PolkitAnswer::Authorized,
        Some(1) => PolkitAnswer::NotAuthorized,
        Some(2) => PolkitAnswer::NoAgent,
        Some(3) => PolkitAnswer::Dismissed,
        _ => PolkitAnswer::Unavailable,
    }
}

/// Whether the user passed polkit's check. A refusal or a cancel keeps the
/// key hidden; polkit unable to ask hands the check to Chord's password
/// dialog.
fn after_polkit(answer: PolkitAnswer) -> Result<bool, String> {
    match answer {
        PolkitAnswer::Authorized => Ok(true),
        PolkitAnswer::NotAuthorized | PolkitAnswer::Dismissed => Ok(false),
        PolkitAnswer::NoAgent | PolkitAnswer::Unavailable => Err(NEEDS_PASSWORD.to_string()),
    }
}

/// What PAM answered of the password.
#[derive(Debug, PartialEq, Eq)]
enum PamAnswer {
    Passed,
    /// The password was wrong, or too many were.
    Refused,
    /// PAM could not check it; the name of PAM's error.
    Failed(String),
}

fn after_pam(answer: PamAnswer) -> Result<bool, String> {
    match answer {
        PamAnswer::Passed => Ok(true),
        PamAnswer::Refused => Ok(false),
        PamAnswer::Failed(why) => Err(format!("the system cannot check the password: {why}")),
    }
}

/// Asks who is at the machine: polkit, or with `password`, PAM. Answers
/// whether the user passed; [`NEEDS_PASSWORD`] when Chord must ask for the
/// password itself.
#[cfg(target_os = "linux")]
pub(super) fn ask(password: Option<Zeroizing<String>>) -> Result<bool, String> {
    let installed = std::path::Path::new(ACTION_FILE).is_file();
    match (first_step(password.is_some(), installed), password) {
        (Step::Pam, Some(password)) => after_pam(check_password(&password)),
        (Step::Polkit, _) => after_polkit(ask_polkit()),
        _ => Err(NEEDS_PASSWORD.to_string()),
    }
}

/// Asks polkit whether this process may show the key, letting the
/// authentication agent ask the user.
#[cfg(target_os = "linux")]
fn ask_polkit() -> PolkitAnswer {
    use std::process::{Command, Stdio};
    let status = Command::new("pkcheck")
        .args(["--action-id", ACTION_ID, "--process"])
        .arg(std::process::id().to_string())
        .arg("--allow-user-interaction")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(status) => polkit_answer(status.code()),
        Err(_) => PolkitAnswer::Unavailable,
    }
}

/// Checks `password` as the login password of the user Chord runs as.
#[cfg(target_os = "linux")]
fn check_password(password: &Zeroizing<String>) -> PamAnswer {
    use pam_client::{Context, ErrorCode, Flag};

    let Some(user) = user_name() else {
        return PamAnswer::Failed("this user has no name".to_string());
    };
    let conversation = PasswordOnly {
        user: user.clone(),
        password: password.clone(),
    };
    let mut context = match Context::new(PAM_SERVICE, Some(user.as_str()), conversation) {
        Ok(context) => context,
        Err(error) => return PamAnswer::Failed(format!("{:?}", error.code())),
    };
    match context.authenticate(Flag::NONE) {
        Ok(()) => PamAnswer::Passed,
        Err(error) => match error.code() {
            ErrorCode::AUTH_ERR | ErrorCode::MAXTRIES | ErrorCode::PERM_DENIED => {
                PamAnswer::Refused
            }
            code => PamAnswer::Failed(format!("{code:?}")),
        },
    }
}

/// The name of the user Chord runs as, from the user database.
#[cfg(target_os = "linux")]
fn user_name() -> Option<String> {
    use std::ffi::CStr;
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer: Vec<libc::c_char> = vec![0; 16 * 1024];
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() || entry.pw_name.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(entry.pw_name) }
        .to_str()
        .ok()
        .map(str::to_string)
}

/// Answers PAM's prompts: the user's name to a visible prompt, the password
/// to a hidden one. Messages PAM shows are passed over.
#[cfg(target_os = "linux")]
struct PasswordOnly {
    user: String,
    password: Zeroizing<String>,
}

#[cfg(target_os = "linux")]
impl pam_client::ConversationHandler for PasswordOnly {
    fn prompt_echo_on(
        &mut self,
        _prompt: &std::ffi::CStr,
    ) -> Result<std::ffi::CString, pam_client::ErrorCode> {
        std::ffi::CString::new(self.user.as_str()).map_err(|_| pam_client::ErrorCode::CONV_ERR)
    }

    fn prompt_echo_off(
        &mut self,
        _prompt: &std::ffi::CStr,
    ) -> Result<std::ffi::CString, pam_client::ErrorCode> {
        std::ffi::CString::new(self.password.as_bytes())
            .map_err(|_| pam_client::ErrorCode::CONV_ERR)
    }

    fn text_info(&mut self, _message: &std::ffi::CStr) {}

    fn error_msg(&mut self, _message: &std::ffi::CStr) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_given_password_goes_to_pam() {
        assert_eq!(first_step(true, true), Step::Pam);
        assert_eq!(first_step(true, false), Step::Pam);
    }

    #[test]
    fn polkit_asks_where_the_action_is_installed() {
        assert_eq!(first_step(false, true), Step::Polkit);
    }

    #[test]
    fn without_the_action_chord_asks_for_the_password() {
        assert_eq!(first_step(false, false), Step::AskPassword);
    }

    #[test]
    fn pkcheck_statuses_read_as_polkit_documents_them() {
        assert_eq!(polkit_answer(Some(0)), PolkitAnswer::Authorized);
        assert_eq!(polkit_answer(Some(1)), PolkitAnswer::NotAuthorized);
        assert_eq!(polkit_answer(Some(2)), PolkitAnswer::NoAgent);
        assert_eq!(polkit_answer(Some(3)), PolkitAnswer::Dismissed);
        assert_eq!(polkit_answer(Some(127)), PolkitAnswer::Unavailable);
        assert_eq!(polkit_answer(None), PolkitAnswer::Unavailable);
    }

    #[test]
    fn only_authorized_passes_polkit() {
        assert_eq!(after_polkit(PolkitAnswer::Authorized), Ok(true));
        assert_eq!(after_polkit(PolkitAnswer::NotAuthorized), Ok(false));
        assert_eq!(after_polkit(PolkitAnswer::Dismissed), Ok(false));
    }

    #[test]
    fn polkit_unable_to_ask_needs_the_password() {
        for answer in [PolkitAnswer::NoAgent, PolkitAnswer::Unavailable] {
            assert_eq!(after_polkit(answer), Err(NEEDS_PASSWORD.to_string()));
        }
    }

    #[test]
    fn only_a_passed_password_shows_the_key() {
        assert_eq!(after_pam(PamAnswer::Passed), Ok(true));
        assert_eq!(after_pam(PamAnswer::Refused), Ok(false));
        let Err(why) = after_pam(PamAnswer::Failed("SERVICE_ERR".into())) else {
            panic!("a PAM failure should not pass");
        };
        assert_eq!(why, "the system cannot check the password: SERVICE_ERR");
    }

    #[test]
    fn the_shipped_action_asks_every_time() {
        let policy = include_str!("../../linux/com.elva-labs.agent-workbench.policy");
        assert!(policy.contains(&format!("<action id=\"{ACTION_ID}\">")));
        for default in ["allow_any", "allow_inactive", "allow_active"] {
            assert!(
                policy.contains(&format!("<{default}>auth_self</{default}>")),
                "{default} should be auth_self"
            );
        }
        assert!(!policy.contains("auth_self_keep"));
    }
}
