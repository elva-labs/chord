//! Asking who is at a Linux machine before the account key is shown.
//!
//! A package install ships a polkit action whose every default is
//! `auth_self`, so polkit asks the user's own password each time through
//! the desktop's authentication agent. Where that action is not installed,
//! as in the AppImage, or polkit cannot ask, because `pkcheck` is missing,
//! polkit errs or no authentication agent runs, Chord asks for the login
//! password in its own dialog and checks it through PAM's `login` service.
//! The password is copied into the one reply PAM asks for straight from
//! the zeroized buffer it arrives in, and a reply PAM is not handed is
//! wiped before it is freed; PAM wipes the reply it takes, and the copy it
//! keeps of it as it ends.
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

/// The error a check answers with when the password given is not the
/// user's, so that Chord asks again.
pub(crate) const WRONG_PASSWORD: &str = "wrong-password";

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
        PamAnswer::Refused => Err(WRONG_PASSWORD.to_string()),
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
    let Some(user) = user_name() else {
        return PamAnswer::Failed("this user has no name".to_string());
    };
    pam::authenticate(PAM_SERVICE, &user, password)
}

/// The name of the user Chord runs as, from the user database.
#[cfg(target_os = "linux")]
fn user_name() -> Option<std::ffi::CString> {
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
    Some(unsafe { CStr::from_ptr(entry.pw_name) }.to_owned())
}

/// One PAM transaction that authenticates a user with a password. The
/// conversation writes the password into the buffer PAM takes straight
/// from the zeroized one it is given, so no other copy is made.
#[cfg(target_os = "linux")]
mod pam {
    use std::ffi::{c_int, c_void, CStr, CString};
    use std::ptr;

    use pam_sys::{
        pam_authenticate, pam_conv, pam_end, pam_handle_t, pam_message, pam_response, pam_start,
        PAM_AUTH_ERR, PAM_BUF_ERR, PAM_CONV_ERR, PAM_ERROR_MSG, PAM_MAXTRIES, PAM_PERM_DENIED,
        PAM_PROMPT_ECHO_OFF, PAM_PROMPT_ECHO_ON, PAM_SUCCESS, PAM_TEXT_INFO,
    };
    use zeroize::{Zeroize, Zeroizing};

    use super::PamAnswer;

    /// What the conversation answers with.
    struct Answers<'a> {
        user: &'a CStr,
        password: &'a [u8],
    }

    pub(super) fn authenticate(
        service: &str,
        user: &CStr,
        password: &Zeroizing<String>,
    ) -> PamAnswer {
        // PAM takes the password as a C string.
        if password.as_bytes().contains(&0) {
            return PamAnswer::Refused;
        }
        let Ok(service) = CString::new(service) else {
            return PamAnswer::Failed("the PAM service name".to_string());
        };
        let answers = Answers {
            user,
            password: password.as_bytes(),
        };
        let conversation = pam_conv {
            conv: Some(converse),
            appdata_ptr: (&answers as *const Answers).cast_mut().cast(),
        };
        let mut handle: *mut pam_handle_t = ptr::null_mut();
        let started =
            unsafe { pam_start(service.as_ptr(), user.as_ptr(), &conversation, &mut handle) };
        if started != PAM_SUCCESS as c_int || handle.is_null() {
            return PamAnswer::Failed(format!("PAM did not start ({started})"));
        }
        let status = unsafe { pam_authenticate(handle, 0) };
        unsafe { pam_end(handle, status) };
        answer(status)
    }

    fn answer(status: c_int) -> PamAnswer {
        match status {
            s if s == PAM_SUCCESS as c_int => PamAnswer::Passed,
            s if s == PAM_AUTH_ERR as c_int
                || s == PAM_MAXTRIES as c_int
                || s == PAM_PERM_DENIED as c_int =>
            {
                PamAnswer::Refused
            }
            s => PamAnswer::Failed(format!("PAM error {s}")),
        }
    }

    /// Copies `bytes` into a C string allocated as PAM frees it.
    fn reply(bytes: &[u8]) -> *mut libc::c_char {
        let buffer = unsafe { libc::calloc(bytes.len() + 1, 1) }.cast::<u8>();
        if !buffer.is_null() {
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len()) };
        }
        buffer.cast()
    }

    /// Wipes and frees the first `count` replies and the array holding them.
    unsafe fn drop_replies(replies: *mut pam_response, count: usize) {
        for index in 0..count {
            let text = (*replies.add(index)).resp;
            if !text.is_null() {
                let length = libc::strlen(text);
                std::slice::from_raw_parts_mut(text.cast::<u8>(), length).zeroize();
                libc::free(text.cast());
            }
        }
        libc::free(replies.cast());
    }

    /// PAM's conversation: the user's name to a visible prompt, the
    /// password to a hidden one, nothing to a message. Anything else
    /// fails the conversation, its replies wiped.
    pub(super) unsafe extern "C" fn converse(
        count: c_int,
        messages: *mut *const pam_message,
        out: *mut *mut pam_response,
        appdata: *mut c_void,
    ) -> c_int {
        if count <= 0 || messages.is_null() || out.is_null() || appdata.is_null() {
            return PAM_CONV_ERR as c_int;
        }
        let answers = &*(appdata as *const Answers);
        let count = count as usize;
        let replies =
            libc::calloc(count, std::mem::size_of::<pam_response>()).cast::<pam_response>();
        if replies.is_null() {
            return PAM_BUF_ERR as c_int;
        }
        for index in 0..count {
            let message = *messages.add(index);
            if message.is_null() {
                drop_replies(replies, index);
                return PAM_CONV_ERR as c_int;
            }
            let style = (*message).msg_style as c_int;
            let text = if style == PAM_PROMPT_ECHO_OFF as c_int {
                reply(answers.password)
            } else if style == PAM_PROMPT_ECHO_ON as c_int {
                reply(answers.user.to_bytes())
            } else if style == PAM_TEXT_INFO as c_int || style == PAM_ERROR_MSG as c_int {
                ptr::null_mut()
            } else {
                drop_replies(replies, index);
                return PAM_CONV_ERR as c_int;
            };
            let prompted =
                style == PAM_PROMPT_ECHO_OFF as c_int || style == PAM_PROMPT_ECHO_ON as c_int;
            if prompted && text.is_null() {
                drop_replies(replies, index);
                return PAM_BUF_ERR as c_int;
            }
            (*replies.add(index)).resp = text;
            (*replies.add(index)).resp_retcode = 0;
        }
        *out = replies;
        PAM_SUCCESS as c_int
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn message(style: c_int, text: &CStr) -> pam_message {
            pam_message {
                msg_style: style as _,
                msg: text.as_ptr(),
            }
        }

        #[test]
        fn the_password_answers_a_hidden_prompt_and_the_name_a_visible_one() {
            let user = CString::new("maja").unwrap();
            let answers = Answers {
                user: &user,
                password: b"hunter2",
            };
            let prompt = CString::new("Password: ").unwrap();
            let hidden = message(PAM_PROMPT_ECHO_OFF as c_int, &prompt);
            let visible = message(PAM_PROMPT_ECHO_ON as c_int, &prompt);
            let info = message(PAM_TEXT_INFO as c_int, &prompt);
            let mut list: [*const pam_message; 3] = [&hidden, &visible, &info];
            let mut out: *mut pam_response = ptr::null_mut();
            let status = unsafe {
                converse(
                    3,
                    list.as_mut_ptr(),
                    &mut out,
                    (&answers as *const Answers).cast_mut().cast(),
                )
            };
            assert_eq!(status, PAM_SUCCESS as c_int);
            unsafe {
                assert_eq!(CStr::from_ptr((*out).resp).to_bytes(), b"hunter2");
                assert_eq!(CStr::from_ptr((*out.add(1)).resp).to_bytes(), b"maja");
                assert!((*out.add(2)).resp.is_null());
                drop_replies(out, 3);
            }
        }

        #[test]
        fn an_unknown_prompt_fails_the_conversation() {
            let user = CString::new("maja").unwrap();
            let answers = Answers {
                user: &user,
                password: b"hunter2",
            };
            let prompt = CString::new("?").unwrap();
            let hidden = message(PAM_PROMPT_ECHO_OFF as c_int, &prompt);
            let odd = message(99, &prompt);
            let mut list: [*const pam_message; 2] = [&hidden, &odd];
            let mut out: *mut pam_response = ptr::null_mut();
            let status = unsafe {
                converse(
                    2,
                    list.as_mut_ptr(),
                    &mut out,
                    (&answers as *const Answers).cast_mut().cast(),
                )
            };
            assert_eq!(status, PAM_CONV_ERR as c_int);
            assert!(out.is_null());
        }

        #[test]
        fn statuses_read_as_passed_refused_or_failed() {
            assert_eq!(answer(PAM_SUCCESS as c_int), PamAnswer::Passed);
            assert_eq!(answer(PAM_AUTH_ERR as c_int), PamAnswer::Refused);
            assert_eq!(answer(PAM_MAXTRIES as c_int), PamAnswer::Refused);
            assert!(matches!(
                answer(PAM_CONV_ERR as c_int),
                PamAnswer::Failed(_)
            ));
        }
    }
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
    fn only_a_passed_password_shows_the_key_and_a_wrong_one_asks_again() {
        assert_eq!(after_pam(PamAnswer::Passed), Ok(true));
        assert_eq!(
            after_pam(PamAnswer::Refused),
            Err(WRONG_PASSWORD.to_string())
        );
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
