//! Asking who is at a Linux machine before the account key is shown or a
//! phone is added to the account.
//!
//! A package install ships a polkit action for each, whose every default is
//! `auth_self`, so polkit asks the user's own password each time through
//! the desktop's authentication agent. Where the action is not installed,
//! as in the AppImage, or polkit cannot ask, because `pkcheck` is missing,
//! polkit errs or no authentication agent runs, the check answers
//! [`NEEDS_PASSWORD`] and Chord asks for the login password in its own
//! dialog, which goes through PAM's `login` service.
//!
//! A password is taken only while an ask is open: one the check opened by
//! answering [`NEEDS_PASSWORD`] in the last few minutes. Passwords are
//! checked one at a time, and an ask ends after three wrong ones, after
//! which the system refuses for a while. Only PAM's answer that the
//! password is wrong counts. When the system cannot check a password, as
//! where the PAM service file is missing or logins are shut, the check says
//! so and counts nothing, though the ask ends all the same after a few such
//! answers. So the window can neither skip polkit by sending a password up
//! front nor guess at its own pace.
//!
//! libpam is opened at runtime rather than linked, so that a bundle never
//! carries a libpam of its own that cannot find the host's modules.
//!
//! In Rust, the password moves from the command's argument into a
//! zeroized buffer without a copy, is copied from there into the one reply
//! PAM asks for, and a reply PAM is not handed is wiped before it is
//! freed; PAM wipes the reply it takes, and the copy it keeps as it ends.
//! The wiping stops there: the string the window typed, the IPC request
//! carrying it and the JSON Tauri parses it from are not wiped.
//!
//! Whether a user has no password at all cannot be read without root, so
//! there is no accepted failure here: an empty password passes only where
//! the system's PAM stack lets an empty password log in.

use std::time::{Duration, Instant};

use super::Purpose;

#[cfg(target_os = "linux")]
use zeroize::Zeroizing;

/// The polkit action that guards the account key.
const KEY_ACTION_ID: &str = "com.elva-labs.agent-workbench.show-account-key";

/// The polkit action that guards adding a phone to the account.
const PHONE_ACTION_ID: &str = "com.elva-labs.agent-workbench.add-phone";

fn action_id(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::ShowKey | Purpose::SaveKey | Purpose::CopyKey => KEY_ACTION_ID,
        Purpose::AddPhone => PHONE_ACTION_ID,
    }
}

/// Where a package install puts the action.
#[cfg(target_os = "linux")]
const ACTION_FILE: &str = "/usr/share/polkit-1/actions/com.elva-labs.agent-workbench.policy";

/// Where every distribution's polkit package puts `pkcheck`, named in full
/// so that nothing earlier on PATH stands in for it.
#[cfg(target_os = "linux")]
const PKCHECK: &str = "/usr/bin/pkcheck";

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

/// The error a check answers with when no password is taken for now: too
/// many were wrong, or the system refused the account.
pub(crate) const SYSTEM_REFUSED: &str = "too many wrong passwords. Try again later";

/// How long an ask stays open for a password after the check opened it or
/// last answered it.
const ASK_HOLDS: Duration = Duration::from_secs(5 * 60);

/// How many wrong passwords end an ask.
const TRIES: u8 = 3;

/// How many answers that the system could not check a password end an ask,
/// so that provoking them is no way to keep guessing.
const UNCHECKED_TRIES: u8 = 10;

/// Where PAM looks for a service's rules, in the order it looks.
#[cfg(any(target_os = "linux", test))]
const PAM_SERVICE_DIRS: [&str; 3] = ["/etc/pam.d", "/usr/lib/pam.d", "/usr/etc/pam.d"];

/// Files whose presence shuts logins.
#[cfg(target_os = "linux")]
const NOLOGIN_FILES: [&str; 2] = ["/run/nologin", "/etc/nologin"];

/// How long passwords are refused after an ask ended in a refusal: as long
/// as pam_faillock's default lock, so that Chord neither asks while the
/// account is locked nor lets a guess through more than a few times an
/// hour.
const REFUSED_FOR: Duration = Duration::from_secs(10 * 60);

/// How to check who is at the machine.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Polkit,
    Pam,
    AskPassword,
}

/// A password taken goes to PAM. Otherwise polkit asks where its action is
/// installed, and Chord asks for the password elsewhere.
fn first_step(password_taken: bool, action_installed: bool) -> Step {
    if password_taken {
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

/// Whether the user passed polkit's check: `Some` when polkit answered,
/// `None` when it could not ask and Chord must.
fn after_polkit(answer: PolkitAnswer) -> Option<bool> {
    match answer {
        PolkitAnswer::Authorized => Some(true),
        PolkitAnswer::NotAuthorized | PolkitAnswer::Dismissed => Some(false),
        PolkitAnswer::NoAgent | PolkitAnswer::Unavailable => None,
    }
}

/// What PAM answered of the password.
#[derive(Debug, PartialEq, Eq)]
enum PamAnswer {
    Passed,
    /// The password was wrong.
    Wrong,
    /// PAM itself refused further tries, whatever the password is.
    Locked,
    /// The password was not judged: PAM could not check it, or its answer
    /// says nothing of the password. The words say why, and what to look at.
    Failed(String),
}

/// The password ask open, if any, and how long passwords are refused.
#[derive(Debug, Default)]
struct Asks {
    open: Option<Open>,
    refused_until: Option<Instant>,
}

#[derive(Debug)]
struct Open {
    /// When the check opened it or last answered it.
    since: Instant,
    wrong: u8,
    /// How many answers said the password could not be checked.
    unchecked: u8,
}

impl Asks {
    fn refused(&self, now: Instant) -> bool {
        self.refused_until.is_some_and(|until| now < until)
    }

    /// Chord is to ask for the password: opens an ask, or keeps the one
    /// open with its wrong tries. Answers the error the check gives.
    fn needs_password(&mut self, now: Instant) -> String {
        if self.refused(now) {
            return SYSTEM_REFUSED.to_string();
        }
        match &mut self.open {
            Some(open) if now.duration_since(open.since) < ASK_HOLDS => open.since = now,
            _ => {
                self.open = Some(Open {
                    since: now,
                    wrong: 0,
                    unchecked: 0,
                })
            }
        }
        NEEDS_PASSWORD.to_string()
    }

    /// Whether a password given now is taken to PAM.
    fn takes_password(&mut self, now: Instant) -> bool {
        match &self.open {
            Some(open) if now.duration_since(open.since) < ASK_HOLDS && !self.refused(now) => true,
            _ => {
                self.open = None;
                false
            }
        }
    }

    /// What the check answers once PAM answered for the ask open.
    fn answered(&mut self, answer: PamAnswer, now: Instant) -> Result<bool, String> {
        match answer {
            PamAnswer::Passed => {
                self.open = None;
                Ok(true)
            }
            PamAnswer::Wrong => {
                let open = self.open.get_or_insert(Open {
                    since: now,
                    wrong: 0,
                    unchecked: 0,
                });
                open.wrong += 1;
                open.since = now;
                if open.wrong < TRIES {
                    return Err(WRONG_PASSWORD.to_string());
                }
                self.refuse(now);
                Err(SYSTEM_REFUSED.to_string())
            }
            PamAnswer::Locked => {
                self.refuse(now);
                Err(SYSTEM_REFUSED.to_string())
            }
            PamAnswer::Failed(why) => {
                let message = format!("the system cannot check the password: {why}");
                let open = self.open.get_or_insert(Open {
                    since: now,
                    wrong: 0,
                    unchecked: 0,
                });
                open.unchecked += 1;
                if open.unchecked >= UNCHECKED_TRIES {
                    self.refuse(now);
                }
                Err(message)
            }
        }
    }

    fn refuse(&mut self, now: Instant) {
        self.open = None;
        self.refused_until = Some(now + REFUSED_FOR);
    }
}

/// The asks of this process, locked across a PAM check so that checks run
/// one at a time.
#[cfg(target_os = "linux")]
static ASKS: std::sync::Mutex<Asks> = std::sync::Mutex::new(Asks {
    open: None,
    refused_until: None,
});

/// Asks who is at the machine: PAM with a password while an ask is open,
/// polkit otherwise. Answers whether the user passed; [`NEEDS_PASSWORD`]
/// when Chord must ask for the password itself. `say` is handed what PAM
/// says along the way, such as to place a finger on the reader, and
/// whether PAM said it as an error.
#[cfg(target_os = "linux")]
pub(super) fn ask(
    password: Option<Zeroizing<String>>,
    purpose: Purpose,
    say: &dyn Fn(&str, bool),
) -> Result<bool, String> {
    let installed = std::path::Path::new(ACTION_FILE).is_file();
    let mut asks = ASKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let taken = password.is_some() && asks.takes_password(Instant::now());
    match (first_step(taken, installed), password) {
        (Step::Pam, Some(password)) => {
            let answer = check_password(&password, say);
            asks.answered(answer, Instant::now())
        }
        (Step::Polkit, _) => {
            drop(asks);
            match after_polkit(ask_polkit(purpose)) {
                Some(passed) => Ok(passed),
                None => Err(ASKS
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .needs_password(Instant::now())),
            }
        }
        _ => Err(asks.needs_password(Instant::now())),
    }
}

/// Asks polkit whether this process may do what `purpose` says, letting the
/// authentication agent ask the user.
#[cfg(target_os = "linux")]
fn ask_polkit(purpose: Purpose) -> PolkitAnswer {
    use std::process::{Command, Stdio};
    let Some(subject) = process_subject() else {
        return PolkitAnswer::Unavailable;
    };
    let status = Command::new(PKCHECK)
        .args(["--action-id", action_id(purpose), "--process", &subject])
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

/// This process as polkit names it without a race: its id, start time
/// and user.
#[cfg(target_os = "linux")]
fn process_subject() -> Option<String> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let started = start_time(&stat)?;
    let uid = unsafe { libc::getuid() };
    Some(format!("{},{started},{uid}", std::process::id()))
}

/// The start time in `/proc/<pid>/stat`: its 22nd field, counted after the
/// command name, which may itself hold spaces and parentheses.
fn start_time(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(19)?.parse().ok()
}

/// Checks `password` as the login password of the user Chord runs as.
#[cfg(target_os = "linux")]
fn check_password(password: &Zeroizing<String>, say: &dyn Fn(&str, bool)) -> PamAnswer {
    let exists = |path: &str| std::path::Path::new(path).exists();
    if let Some(words) = missing_service(PAM_SERVICE, exists) {
        return PamAnswer::Failed(words);
    }
    let Some(user) = user_name() else {
        return PamAnswer::Failed("this user has no name".to_string());
    };
    let answer = pam::authenticate(PAM_SERVICE, &user, password, say);
    after_logins(answer, NOLOGIN_FILES.into_iter().find(|path| exists(path)))
}

/// Words for why PAM cannot check a password, when `service` has no file of
/// rules. PAM then falls back to its `other` service, which often denies
/// every password.
#[cfg(any(target_os = "linux", test))]
fn missing_service(service: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    let found = PAM_SERVICE_DIRS
        .iter()
        .any(|dir| exists(&format!("{dir}/{service}")));
    (!found).then(|| {
        format!(
            "{}/{service} is missing, so PAM has no rules for the {service} service",
            PAM_SERVICE_DIRS[0]
        )
    })
}

/// `answer` unless it says wrong while a file in `shut` shuts logins: some
/// PAM stacks answer every password as wrong then, so the password was not
/// judged.
#[cfg(any(target_os = "linux", test))]
fn after_logins(answer: PamAnswer, shut: Option<&str>) -> PamAnswer {
    match (answer, shut) {
        (PamAnswer::Wrong, Some(file)) => PamAnswer::Failed(format!(
            "{file} exists, which shuts logins until it is removed or the system has started"
        )),
        (answer, _) => answer,
    }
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

/// One PAM transaction that authenticates a user with a password, through
/// a libpam opened at runtime. The conversation writes the password into
/// the buffer PAM takes straight from the zeroized one it is given.
#[cfg(all(unix, any(target_os = "linux", test)))]
mod pam {
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::ptr;

    use zeroize::Zeroize;

    use super::PamAnswer;

    // Linux-PAM's values, from `_pam_types.h`.
    const PAM_SUCCESS: c_int = 0;
    const PAM_BUF_ERR: c_int = 5;
    const PAM_AUTH_ERR: c_int = 7;
    const PAM_MAXTRIES: c_int = 11;
    const PAM_CONV_ERR: c_int = 19;
    const PAM_PROMPT_ECHO_OFF: c_int = 1;
    const PAM_PROMPT_ECHO_ON: c_int = 2;
    const PAM_ERROR_MSG: c_int = 3;
    const PAM_TEXT_INFO: c_int = 4;

    #[repr(C)]
    struct Message {
        msg_style: c_int,
        msg: *const c_char,
    }

    #[repr(C)]
    struct Response {
        resp: *mut c_char,
        resp_retcode: c_int,
    }

    #[cfg(target_os = "linux")]
    type Converse =
        unsafe extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

    #[cfg(target_os = "linux")]
    #[repr(C)]
    struct Conversation {
        conv: Option<Converse>,
        appdata_ptr: *mut c_void,
    }

    /// What the conversation answers with, where it says PAM's words, and
    /// whether it refused a visible prompt.
    struct Answers<'a> {
        password: &'a [u8],
        say: &'a dyn Fn(&str, bool),
        asked_more: Cell<bool>,
    }

    /// Why the check fails when a module asked for more than the password.
    const ASKS_MORE: &str = "this system asks for more than a password";

    #[cfg(target_os = "linux")]
    type Start = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const Conversation,
        *mut *mut c_void,
    ) -> c_int;
    #[cfg(target_os = "linux")]
    type Step = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    #[cfg(target_os = "linux")]
    type StrError = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;

    /// The functions of the libpam the system has.
    #[cfg(target_os = "linux")]
    struct Library {
        start: Start,
        authenticate: Step,
        end: Step,
        strerror: StrError,
    }

    /// Opens the system's libpam once, kept open for the process's life.
    #[cfg(target_os = "linux")]
    fn library() -> Option<&'static Library> {
        static LIBRARY: std::sync::OnceLock<Option<Library>> = std::sync::OnceLock::new();
        LIBRARY
            .get_or_init(|| unsafe {
                let handle =
                    libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if handle.is_null() {
                    return None;
                }
                let symbol = |name: &CStr| {
                    let found = libc::dlsym(handle, name.as_ptr());
                    (!found.is_null()).then_some(found)
                };
                use std::mem::transmute;
                Some(Library {
                    start: transmute::<*mut c_void, Start>(symbol(c"pam_start")?),
                    authenticate: transmute::<*mut c_void, Step>(symbol(c"pam_authenticate")?),
                    end: transmute::<*mut c_void, Step>(symbol(c"pam_end")?),
                    strerror: transmute::<*mut c_void, StrError>(symbol(c"pam_strerror")?),
                })
            })
            .as_ref()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn authenticate(
        service: &str,
        user: &CStr,
        password: &zeroize::Zeroizing<String>,
        say: &dyn Fn(&str, bool),
    ) -> PamAnswer {
        // PAM takes the password as a C string.
        if password.as_bytes().contains(&0) {
            return PamAnswer::Wrong;
        }
        let Some(pam) = library() else {
            return PamAnswer::Failed("libpam cannot be opened".to_string());
        };
        let Ok(service) = std::ffi::CString::new(service) else {
            return PamAnswer::Failed("the PAM service name".to_string());
        };
        let answers = Answers {
            password: password.as_bytes(),
            say,
            asked_more: Cell::new(false),
        };
        let conversation = Conversation {
            conv: Some(converse),
            appdata_ptr: (&answers as *const Answers).cast_mut().cast(),
        };
        let mut handle: *mut c_void = ptr::null_mut();
        let started =
            unsafe { (pam.start)(service.as_ptr(), user.as_ptr(), &conversation, &mut handle) };
        if started != PAM_SUCCESS || handle.is_null() {
            return PamAnswer::Failed(format!("PAM did not start ({started})"));
        }
        let status = unsafe { (pam.authenticate)(handle, 0) };
        let answer = answer(status, answers.asked_more.get(), || unsafe {
            let words = (pam.strerror)(handle, status);
            if words.is_null() {
                format!("PAM error {status}")
            } else {
                CStr::from_ptr(words).to_string_lossy().into_owned()
            }
        });
        unsafe { (pam.end)(handle, status) };
        answer
    }

    /// What `status` says of the password, `words` naming a failure. A
    /// module that asked for more than the password, such as a one-time
    /// code, fails the stack with a status of its own choosing, often one
    /// that reads as wrong, so `asked_more` fails the check whatever the
    /// status.
    fn answer(status: c_int, asked_more: bool, words: impl FnOnce() -> String) -> PamAnswer {
        if asked_more {
            return PamAnswer::Failed(ASKS_MORE.to_string());
        }
        match status {
            PAM_SUCCESS => PamAnswer::Passed,
            PAM_AUTH_ERR => PamAnswer::Wrong,
            PAM_MAXTRIES => PamAnswer::Locked,
            _ => PamAnswer::Failed(words()),
        }
    }

    /// Copies `bytes` into a C string allocated as PAM frees it.
    fn reply(bytes: &[u8]) -> *mut c_char {
        let buffer = unsafe { libc::calloc(bytes.len() + 1, 1) }.cast::<u8>();
        if !buffer.is_null() {
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len()) };
        }
        buffer.cast()
    }

    /// Wipes and frees the first `count` replies and the array holding them.
    unsafe fn drop_replies(replies: *mut Response, count: usize) {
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

    /// PAM's conversation: the password to a hidden prompt, and a message
    /// handed on to be said. A visible prompt, which comes from a module
    /// asking for something other than the password, such as a one-time
    /// code, is marked and fails the conversation, as does anything else;
    /// its replies are wiped.
    unsafe extern "C" fn converse(
        count: c_int,
        messages: *mut *const Message,
        out: *mut *mut Response,
        appdata: *mut c_void,
    ) -> c_int {
        if count <= 0 || messages.is_null() || out.is_null() || appdata.is_null() {
            return PAM_CONV_ERR;
        }
        let answers = &*(appdata as *const Answers);
        let count = count as usize;
        let replies = libc::calloc(count, std::mem::size_of::<Response>()).cast::<Response>();
        if replies.is_null() {
            return PAM_BUF_ERR;
        }
        for index in 0..count {
            let message = *messages.add(index);
            if message.is_null() {
                drop_replies(replies, index);
                return PAM_CONV_ERR;
            }
            let text = match (*message).msg_style {
                PAM_PROMPT_ECHO_OFF => {
                    let text = reply(answers.password);
                    if text.is_null() {
                        drop_replies(replies, index);
                        return PAM_BUF_ERR;
                    }
                    text
                }
                style @ (PAM_TEXT_INFO | PAM_ERROR_MSG) => {
                    if !(*message).msg.is_null() {
                        let words = CStr::from_ptr((*message).msg).to_string_lossy();
                        let words = words.trim();
                        if !words.is_empty() {
                            (answers.say)(words, style == PAM_ERROR_MSG);
                        }
                    }
                    ptr::null_mut()
                }
                PAM_PROMPT_ECHO_ON => {
                    answers.asked_more.set(true);
                    drop_replies(replies, index);
                    return PAM_CONV_ERR;
                }
                _ => {
                    drop_replies(replies, index);
                    return PAM_CONV_ERR;
                }
            };
            (*replies.add(index)).resp = text;
            (*replies.add(index)).resp_retcode = 0;
        }
        *out = replies;
        PAM_SUCCESS
    }

    #[cfg(test)]
    mod tests {
        use std::cell::RefCell;
        use std::ffi::CString;

        use super::*;

        const PAM_PERM_DENIED: c_int = 6;
        const PAM_USER_UNKNOWN: c_int = 10;
        const PAM_ACCT_EXPIRED: c_int = 13;

        fn message(style: c_int, text: &CStr) -> Message {
            Message {
                msg_style: style,
                msg: text.as_ptr(),
            }
        }

        /// Runs the conversation over `list`, answering with `hunter2`;
        /// answers its status, its replies and whether it asked for more.
        fn converse_over(
            list: &mut [*const Message],
            said: &RefCell<Vec<(String, bool)>>,
        ) -> (c_int, *mut Response, bool) {
            let say = |words: &str, error: bool| said.borrow_mut().push((words.to_string(), error));
            let answers = Answers {
                password: b"hunter2",
                say: &say,
                asked_more: Cell::new(false),
            };
            let mut out: *mut Response = ptr::null_mut();
            let status = unsafe {
                converse(
                    list.len() as c_int,
                    list.as_mut_ptr(),
                    &mut out,
                    (&answers as *const Answers).cast_mut().cast(),
                )
            };
            (status, out, answers.asked_more.get())
        }

        #[test]
        fn the_password_answers_a_hidden_prompt_and_messages_are_said() {
            let prompt = CString::new("Password: ").unwrap();
            let finger = CString::new("Place your finger on the reader ").unwrap();
            let locked = CString::new("The account is locked").unwrap();
            let hidden = message(PAM_PROMPT_ECHO_OFF, &prompt);
            let info = message(PAM_TEXT_INFO, &finger);
            let error = message(PAM_ERROR_MSG, &locked);
            let said = RefCell::new(Vec::new());
            let (status, out, asked_more) = converse_over(&mut [&info, &hidden, &error], &said);
            assert_eq!(status, PAM_SUCCESS);
            assert!(!asked_more);
            unsafe {
                assert!((*out).resp.is_null());
                assert_eq!(CStr::from_ptr((*out.add(1)).resp).to_bytes(), b"hunter2");
                assert!((*out.add(2)).resp.is_null());
                drop_replies(out, 3);
            }
            assert_eq!(
                *said.borrow(),
                [
                    ("Place your finger on the reader".to_string(), false),
                    ("The account is locked".to_string(), true)
                ]
            );
        }

        #[test]
        fn a_visible_prompt_is_marked_and_fails_the_conversation() {
            let prompt = CString::new("Password: ").unwrap();
            let code = CString::new("Verification code: ").unwrap();
            let hidden = message(PAM_PROMPT_ECHO_OFF, &prompt);
            let visible = message(PAM_PROMPT_ECHO_ON, &code);
            let (status, out, asked_more) =
                converse_over(&mut [&hidden, &visible], &RefCell::new(Vec::new()));
            assert_eq!(status, PAM_CONV_ERR);
            assert!(out.is_null());
            assert!(asked_more);
        }

        #[test]
        fn an_unknown_prompt_fails_the_conversation() {
            let prompt = CString::new("?").unwrap();
            let hidden = message(PAM_PROMPT_ECHO_OFF, &prompt);
            let odd = message(99, &prompt);
            let (status, out, asked_more) =
                converse_over(&mut [&hidden, &odd], &RefCell::new(Vec::new()));
            assert_eq!(status, PAM_CONV_ERR);
            assert!(out.is_null());
            assert!(!asked_more);
        }

        #[test]
        fn statuses_read_as_passed_wrong_locked_or_failed() {
            let words = || "Conversation error".to_string();
            assert_eq!(answer(PAM_SUCCESS, false, words), PamAnswer::Passed);
            assert_eq!(answer(PAM_AUTH_ERR, false, words), PamAnswer::Wrong);
            assert_eq!(answer(PAM_MAXTRIES, false, words), PamAnswer::Locked);
            // Only a wrong password counts: a denied permission, an expired
            // account or an unknown user says nothing of the password.
            for unjudged in [PAM_PERM_DENIED, PAM_ACCT_EXPIRED, PAM_USER_UNKNOWN] {
                assert_eq!(
                    answer(unjudged, false, words),
                    PamAnswer::Failed("Conversation error".into())
                );
            }
            assert_eq!(
                answer(PAM_CONV_ERR, false, words),
                PamAnswer::Failed("Conversation error".into())
            );
        }

        #[test]
        fn a_module_asking_for_more_fails_the_check_whatever_the_status() {
            let words = || "Authentication failure".to_string();
            for status in [PAM_SUCCESS, PAM_AUTH_ERR, PAM_MAXTRIES, PAM_CONV_ERR] {
                assert_eq!(
                    answer(status, true, words),
                    PamAnswer::Failed(ASKS_MORE.into())
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_password_goes_to_pam() {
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
    fn only_authorized_passes_polkit_and_polkit_unable_to_ask_hands_over() {
        assert_eq!(after_polkit(PolkitAnswer::Authorized), Some(true));
        assert_eq!(after_polkit(PolkitAnswer::NotAuthorized), Some(false));
        assert_eq!(after_polkit(PolkitAnswer::Dismissed), Some(false));
        assert_eq!(after_polkit(PolkitAnswer::NoAgent), None);
        assert_eq!(after_polkit(PolkitAnswer::Unavailable), None);
    }

    #[test]
    fn the_start_time_is_read_past_a_name_with_spaces_and_parentheses() {
        let stat = "4242 (my (odd) app) S 1 4242 4242 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 9 0 987654 123456 789";
        assert_eq!(start_time(stat), Some(987654));
        assert_eq!(start_time("4242 (short) S 1"), None);
    }

    #[test]
    fn a_password_is_taken_only_while_an_ask_is_open() {
        let now = Instant::now();
        let mut asks = Asks::default();
        assert!(!asks.takes_password(now));
        assert_eq!(asks.needs_password(now), NEEDS_PASSWORD);
        assert!(asks.takes_password(now + Duration::from_secs(10)));
        assert!(!asks.takes_password(now + ASK_HOLDS));
        assert!(asks.open.is_none());
    }

    #[test]
    fn a_passed_password_ends_the_ask() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        assert_eq!(asks.answered(PamAnswer::Passed, now), Ok(true));
        assert!(!asks.takes_password(now));
    }

    #[test]
    fn three_wrong_passwords_end_the_ask_and_the_system_refuses_for_a_while() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        for _ in 0..TRIES - 1 {
            assert!(asks.takes_password(now));
            assert_eq!(
                asks.answered(PamAnswer::Wrong, now),
                Err(WRONG_PASSWORD.to_string())
            );
        }
        // Asking again keeps the wrong tries of the ask still open.
        assert_eq!(asks.needs_password(now), NEEDS_PASSWORD);
        assert_eq!(
            asks.answered(PamAnswer::Wrong, now),
            Err(SYSTEM_REFUSED.to_string())
        );
        assert!(!asks.takes_password(now));
        assert_eq!(asks.needs_password(now), SYSTEM_REFUSED);
        let later = now + REFUSED_FOR;
        assert_eq!(asks.needs_password(later), NEEDS_PASSWORD);
        assert!(asks.takes_password(later));
        assert_eq!(asks.open.as_ref().map(|open| open.wrong), Some(0));
    }

    #[test]
    fn a_locked_account_is_refused_not_wrong() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        assert_eq!(
            asks.answered(PamAnswer::Locked, now),
            Err(SYSTEM_REFUSED.to_string())
        );
        assert_eq!(asks.needs_password(now), SYSTEM_REFUSED);
    }

    #[test]
    fn a_pam_failure_says_why_and_counts_no_wrong_password() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        asks.answered(PamAnswer::Wrong, now).unwrap_err();
        assert_eq!(
            asks.answered(PamAnswer::Failed("Conversation error".into()), now),
            Err("the system cannot check the password: Conversation error".to_string())
        );
        assert_eq!(asks.open.as_ref().map(|open| open.wrong), Some(1));
        assert!(!asks.refused(now));
        assert!(asks.takes_password(now));
    }

    #[test]
    fn failures_never_reset_the_wrong_tries_of_an_ask() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        for _ in 0..TRIES - 1 {
            asks.answered(PamAnswer::Wrong, now).unwrap_err();
            asks.answered(PamAnswer::Failed("x".into()), now)
                .unwrap_err();
        }
        assert_eq!(
            asks.answered(PamAnswer::Wrong, now),
            Err(SYSTEM_REFUSED.to_string())
        );
    }

    #[test]
    fn a_run_of_failures_ends_the_ask_so_they_are_no_way_to_keep_guessing() {
        let now = Instant::now();
        let mut asks = Asks::default();
        asks.needs_password(now);
        for _ in 0..UNCHECKED_TRIES - 1 {
            asks.answered(PamAnswer::Failed("x".into()), now)
                .unwrap_err();
            assert!(!asks.refused(now));
        }
        asks.answered(PamAnswer::Failed("x".into()), now)
            .unwrap_err();
        assert!(asks.refused(now));
    }

    #[test]
    fn a_missing_service_file_names_the_file_to_look_at() {
        let found = |path: &str| path == "/usr/lib/pam.d/login";
        assert_eq!(missing_service("login", found), None);
        assert_eq!(missing_service("login", |_| true), None);
        assert_eq!(
            missing_service("login", |_| false),
            Some("/etc/pam.d/login is missing, so PAM has no rules for the login service".into())
        );
    }

    #[test]
    fn a_wrong_answer_while_logins_are_shut_is_not_a_judged_password() {
        let shut = after_logins(PamAnswer::Wrong, Some("/run/nologin"));
        assert!(
            matches!(&shut, PamAnswer::Failed(words) if words.starts_with("/run/nologin exists"))
        );
        assert_eq!(after_logins(PamAnswer::Wrong, None), PamAnswer::Wrong);
        assert_eq!(
            after_logins(PamAnswer::Passed, Some("/run/nologin")),
            PamAnswer::Passed
        );
        assert_eq!(
            after_logins(PamAnswer::Locked, Some("/run/nologin")),
            PamAnswer::Locked
        );
    }

    #[test]
    fn the_shipped_actions_ask_every_time() {
        let policy = include_str!("../../linux/com.elva-labs.agent-workbench.policy");
        for purpose in [Purpose::ShowKey, Purpose::AddPhone] {
            let id = action_id(purpose);
            let (_, action) = policy
                .split_once(&format!("<action id=\"{id}\">"))
                .unwrap_or_else(|| panic!("{id} is not shipped"));
            let (action, _) = action.split_once("</action>").unwrap();
            for default in ["allow_any", "allow_inactive", "allow_active"] {
                assert!(
                    action.contains(&format!("<{default}>auth_self</{default}>")),
                    "{default} of {id} should be auth_self"
                );
            }
        }
        assert!(!policy.contains("auth_self_keep"));
    }
}
