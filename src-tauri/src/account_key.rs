//! Showing and saving the account key, behind the operating system's
//! check of who is at the machine.
//!
//! On macOS every showing asks for the user's password or Touch ID
//! (LocalAuthentication's device owner policy). Saving the key to a file
//! asks again unless the last answer is under a minute old. A machine with
//! no password set has nothing to ask, and the key shows at once; any
//! other reason the policy cannot be asked refuses.
//!
//! On Windows every showing asks Windows Hello (`UserConsentVerifier`)
//! the same way, for the PIN, face or fingerprint. A user who has not set
//! Windows Hello up has nothing to ask, and the key shows at once; Hello
//! disabled by policy, with no verifier on the machine, or busy refuses.
//!
//! On Linux every showing asks polkit, whose action shipped with the
//! package asks the user's own password through the desktop's
//! authentication agent. Where the action is not installed, as in the
//! AppImage, or polkit cannot ask, the check answers that Chord must ask
//! for the login password itself, and asked again with it checks it
//! through PAM, three wrong tries at most. No password set is not an
//! accepted failure there, since it cannot be read without root.
//!
//! Adding a phone to the account, which hands it the account key, asks the
//! same way every time, and its answer covers nothing else.
//!
//! The key made here while it waits to be shown is handed out through the
//! core's shown-once mark, so that once the user has kept it the setting
//! up never shows it again; the account key group shows it whatever the
//! mark says.
//!
//! A copied key is marked concealed on macOS, so that clipboard history
//! tools pass it over. It is taken off the clipboard when the window hides
//! it, and at the latest a minute after it was copied, if the clipboard
//! still holds it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Window};
use zeroize::Zeroizing;

#[cfg(any(target_os = "linux", test))]
mod linux;

/// How long an answer covers saving the key after showing it.
const ANSWER_HOLDS: Duration = Duration::from_secs(60);

/// When the user last answered the check.
static ANSWERED: Mutex<Option<Instant>> = Mutex::new(None);

fn answered_lately() -> bool {
    ANSWERED
        .lock()
        .ok()
        .and_then(|answered| *answered)
        .is_some_and(|at| at.elapsed() < ANSWER_HOLDS)
}

fn note_answer() {
    if let Ok(mut answered) = ANSWERED.lock() {
        *answered = Some(Instant::now());
    }
}

/// What the user is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    ShowKey,
    SaveKey,
    CopyKey,
    AddPhone,
}

impl Purpose {
    /// As the system's sheet words it on macOS and Windows.
    #[cfg(not(target_os = "linux"))]
    fn reason(self) -> &'static str {
        match self {
            Purpose::ShowKey => "show your Chord account key",
            Purpose::SaveKey => "save your Chord account key",
            Purpose::CopyKey => "copy your Chord account key",
            Purpose::AddPhone => "add a phone to your Chord account",
        }
    }
}

/// Asks who is at the machine for `purpose`, over `window` where the system
/// takes one. Answers whether the user passed; an error when it could not be
/// asked. `password` is the login password Chord asked for itself, which only
/// Linux takes.
#[cfg(target_os = "macos")]
fn ask_owner(
    _window: &Window,
    purpose: Purpose,
    _password: Option<Zeroizing<String>>,
) -> Result<bool, String> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    let (send, receive) = std::sync::mpsc::channel::<bool>();
    let context = unsafe { LAContext::new() };
    let policy = LAPolicy::DeviceOwnerAuthentication;
    if let Err(error) = unsafe { context.canEvaluatePolicy_error(policy) } {
        // LAErrorPasscodeNotSet: no password is set, so nothing can be
        // asked.
        const PASSCODE_NOT_SET: isize = -5;
        if error.code() == PASSCODE_NOT_SET {
            return Ok(true);
        }
        return Err(format!(
            "the system cannot ask who is at the machine: {}",
            error.localizedDescription()
        ));
    }
    let reply = RcBlock::new(move |passed: Bool, _error: *mut NSError| {
        let _ = send.send(passed.as_bool());
    });
    let reason = NSString::from_str(purpose.reason());
    unsafe { context.evaluatePolicy_localizedReason_reply(policy, &reason, &reply) };
    receive
        .recv()
        .map_err(|_| "the system did not answer".to_string())
}

#[cfg(windows)]
fn ask_owner(
    window: &Window,
    purpose: Purpose,
    _password: Option<Zeroizing<String>>,
) -> Result<bool, String> {
    let hwnd = window
        .hwnd()
        .map_err(|error| format!("the system cannot ask who is at the machine: {error}"))?;
    ask_hello(hwnd.0, purpose.reason())
}

/// Asks Windows Hello, its prompt owned by the window `hwnd` so that it
/// opens over Chord.
#[cfg(windows)]
fn ask_hello(hwnd: *mut std::ffi::c_void, reason: &str) -> Result<bool, String> {
    use windows::core::{factory, HSTRING};
    use windows::Foundation::IAsyncOperation;
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;

    let availability = UserConsentVerifier::CheckAvailabilityAsync()
        .and_then(|operation| operation.join())
        .map_err(|error| format!("the system cannot ask who is at the machine: {error}"))?;
    let ready = match availability {
        UserConsentVerifierAvailability::Available => HelloReady::Available,
        UserConsentVerifierAvailability::NotConfiguredForUser => HelloReady::NotSetUp,
        UserConsentVerifierAvailability::DisabledByPolicy => HelloReady::DisabledByPolicy,
        UserConsentVerifierAvailability::DeviceNotPresent => HelloReady::NoVerifier,
        UserConsentVerifierAvailability::DeviceBusy => HelloReady::Busy,
        _ => HelloReady::Unknown,
    };
    match before_asking(ready) {
        BeforeAsking::Ask => {}
        BeforeAsking::NothingToAsk => return Ok(true),
        BeforeAsking::Refuse(why) => return Err(why),
    }
    let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
        .map_err(|error| format!("the system cannot ask who is at the machine: {error}"))?;
    let message = HSTRING::from(hello_message(reason));
    let result = unsafe {
        interop.RequestVerificationForWindowAsync::<IAsyncOperation<UserConsentVerificationResult>>(
            HWND(hwnd),
            &message,
        )
    }
    .and_then(|operation| operation.join())
    .map_err(|error| format!("the system did not answer: {error}"))?;
    // A cancel, too many tries, or Hello changing under the request: the
    // user did not pass.
    Ok(result == UserConsentVerificationResult::Verified)
}

/// What PAM says while it checks the password, such as to place a finger
/// on the reader, goes to the asking window alone as `account_key_said`,
/// with whether PAM said it as an error.
#[cfg(target_os = "linux")]
fn ask_owner(
    window: &Window,
    purpose: Purpose,
    password: Option<Zeroizing<String>>,
) -> Result<bool, String> {
    use tauri::Emitter;
    linux::ask(password, purpose, &|words, error| {
        let said = serde_json::json!({ "words": words, "error": error });
        let _ = window.emit_to(window.label(), "account_key_said", said);
    })
}

/// What Windows Hello says of itself before it is asked.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelloReady {
    Available,
    /// The user has set up no PIN, face or fingerprint.
    NotSetUp,
    DisabledByPolicy,
    /// The machine has nothing Hello can verify with.
    NoVerifier,
    Busy,
    Unknown,
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum BeforeAsking {
    Ask,
    NothingToAsk,
    Refuse(String),
}

/// Whether to ask Windows Hello. Hello not set up for the user is the one
/// accepted failure, as a Mac with no password set is: nothing can be
/// asked, so the key shows at once. Every other reason refuses.
#[cfg(any(windows, test))]
fn before_asking(ready: HelloReady) -> BeforeAsking {
    let why = match ready {
        HelloReady::Available => return BeforeAsking::Ask,
        HelloReady::NotSetUp => return BeforeAsking::NothingToAsk,
        HelloReady::DisabledByPolicy => "Windows Hello is turned off by policy",
        HelloReady::NoVerifier => "this machine has nothing Windows Hello can verify with",
        HelloReady::Busy => "Windows Hello is busy, try again",
        HelloReady::Unknown => "Windows Hello answered in a way Chord does not know",
    };
    BeforeAsking::Refuse(format!(
        "the system cannot ask who is at the machine: {why}"
    ))
}

/// The line Windows Hello's prompt shows, naming Chord and what the
/// answer is for. `reason` reads as on macOS: "show your Chord account
/// key".
#[cfg(any(windows, test))]
fn hello_message(reason: &str) -> String {
    format!("Chord needs to know it is you before it can {reason}.")
}

/// The account key in its written form once the user passed the check;
/// none when they did not or this machine holds no key. With `first`, only
/// the key made here while it waits to be shown.
pub fn show(
    window: &Window,
    account: &chord_core::account_here::AccountHere,
    first: bool,
    password: Option<Zeroizing<String>>,
) -> Result<Option<String>, String> {
    if !ask_owner(window, Purpose::ShowKey, password)? {
        return Ok(None);
    }
    note_answer();
    Ok(key(account, first)?.map(|text| text.to_string()))
}

/// Adds the phone of `pairing` to the account once the user passed the
/// check; none when they did not. A phone that no longer asks is said
/// before the user is asked, and checked again after.
pub fn add_phone(
    window: &Window,
    account: &chord_core::account_here::AccountHere,
    pairing: &str,
    digits: &str,
    password: Option<Zeroizing<String>>,
) -> Result<Option<chord_core::account_here::Overview>, String> {
    account.phone_asks(pairing)?;
    if !ask_owner(window, Purpose::AddPhone, password)? {
        return Ok(None);
    }
    account.phone_add(pairing, digits).map(Some)
}

fn key(
    account: &chord_core::account_here::AccountHere,
    first: bool,
) -> Result<Option<Zeroizing<String>>, String> {
    if first {
        account.key_to_show()
    } else {
        account.key_text()
    }
}

/// Saves the account key to a file the user picks. With `first`, only the
/// key made here while it waits to be shown. Answers whether it was saved.
pub fn save(
    app: &AppHandle,
    window: &Window,
    account: &chord_core::account_here::AccountHere,
    first: bool,
    password: Option<Zeroizing<String>>,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    if !answered_lately() {
        if !ask_owner(window, Purpose::SaveKey, password)? {
            return Ok(false);
        }
        note_answer();
    }
    let Some(text) = key(account, first)? else {
        return Ok(false);
    };
    let Some(path) = app
        .dialog()
        .file()
        .set_file_name("Chord account key.txt")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|error| error.to_string())?;
    let body = Zeroizing::new(format!(
        "Chord account key\n\n{}\n\nKeep it somewhere safe. With it a new machine joins your Chord account.\n",
        text.as_str()
    ));
    write_private(&path, body.as_bytes()).map_err(|error| {
        format!(
            "could not save the key to {}: {}",
            path.display(),
            error.kind()
        )
    })?;
    Ok(true)
}

/// How long a copied key stays on the clipboard at most.
const COPY_HOLDS: Duration = Duration::from_secs(60);

/// What was copied, to tell whether the clipboard still holds it: the
/// pasteboard's change count on macOS, the text elsewhere. Each copy has
/// a number, so a later copy is not cleared by an earlier one's timer.
struct Copied {
    number: u64,
    #[cfg(target_os = "macos")]
    change_count: isize,
    #[cfg(not(target_os = "macos"))]
    text: Zeroizing<String>,
}

static COPIED: Mutex<Option<Copied>> = Mutex::new(None);
static COPIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Puts the account key this machine holds on the clipboard, and takes
/// it off again after [`COPY_HOLDS`] if it is still there. The user is
/// asked first unless they answered within [`ANSWER_HOLDS`], as when the
/// key was just shown. Answers whether it was copied.
pub fn copy(
    app: &AppHandle,
    window: &Window,
    account: &chord_core::account_here::AccountHere,
    password: Option<Zeroizing<String>>,
) -> Result<bool, String> {
    if !answered_lately() {
        if !ask_owner(window, Purpose::CopyKey, password)? {
            return Ok(false);
        }
        note_answer();
    }
    let Some(text) = account.key_text()? else {
        return Ok(false);
    };
    let number = COPIES.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let copied = put_on_clipboard(app, &text, number)?;
    if let Ok(mut held) = COPIED.lock() {
        *held = Some(copied);
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("account-key-copy".into())
        .spawn(move || {
            std::thread::sleep(COPY_HOLDS);
            let _ = end_copy(&app, Some(number));
        });
    Ok(true)
}

/// Takes the copied key off the clipboard if the clipboard still holds
/// it; with `number`, only that copy's.
pub fn end_copy(app: &AppHandle, number: Option<u64>) -> Result<(), String> {
    let copied = {
        let Ok(mut held) = COPIED.lock() else {
            return Ok(());
        };
        if number.is_some_and(|number| held.as_ref().is_some_and(|c| c.number != number)) {
            return Ok(());
        }
        held.take()
    };
    match copied {
        Some(copied) => clear_if_held(app, &copied),
        None => Ok(()),
    }
}

#[cfg(target_os = "macos")]
fn put_on_clipboard(_app: &AppHandle, text: &str, number: u64) -> Result<Copied, String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::{NSArray, NSString};

    let board = NSPasteboard::generalPasteboard();
    let concealed = NSString::from_str("org.nspasteboard.ConcealedType");
    let string_type: &NSString = unsafe { NSPasteboardTypeString };
    let types = NSArray::from_slice(&[string_type, &*concealed]);
    board.clearContents();
    unsafe { board.declareTypes_owner(&types, None) };
    let put = board.setString_forType(&NSString::from_str(text), string_type);
    let marked = board.setString_forType(&NSString::from_str(""), &concealed);
    if !put || !marked {
        return Err("the clipboard did not take the key".to_string());
    }
    Ok(Copied {
        number,
        change_count: board.changeCount(),
    })
}

#[cfg(target_os = "macos")]
fn clear_if_held(_app: &AppHandle, copied: &Copied) -> Result<(), String> {
    use objc2_app_kit::NSPasteboard;
    let board = NSPasteboard::generalPasteboard();
    if board.changeCount() == copied.change_count {
        board.clearContents();
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn put_on_clipboard(app: &AppHandle, text: &str, number: u64) -> Result<Copied, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(text.to_string())
        .map_err(|error| error.to_string())?;
    Ok(Copied {
        number,
        text: Zeroizing::new(text.to_string()),
    })
}

#[cfg(not(target_os = "macos"))]
fn clear_if_held(app: &AppHandle, copied: &Copied) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let held = app.clipboard().read_text().map(Zeroizing::new);
    if held.is_ok_and(|held| *held == *copied.text) {
        app.clipboard().clear().map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Writes `bytes` to `path`, readable by the user alone where the system
/// has such permissions.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    // A file that was there keeps its mode through the open: set it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_available_is_asked() {
        assert_eq!(before_asking(HelloReady::Available), BeforeAsking::Ask);
    }

    #[test]
    fn hello_not_set_up_shows_the_key_without_asking() {
        assert_eq!(
            before_asking(HelloReady::NotSetUp),
            BeforeAsking::NothingToAsk
        );
    }

    #[test]
    fn every_other_hello_state_refuses() {
        for ready in [
            HelloReady::DisabledByPolicy,
            HelloReady::NoVerifier,
            HelloReady::Busy,
            HelloReady::Unknown,
        ] {
            let BeforeAsking::Refuse(why) = before_asking(ready) else {
                panic!("{ready:?} should refuse");
            };
            assert!(why.starts_with("the system cannot ask who is at the machine: "));
        }
    }

    #[test]
    fn hello_message_names_chord_and_the_reason() {
        assert_eq!(
            hello_message("show your Chord account key"),
            "Chord needs to know it is you before it can show your Chord account key."
        );
    }
}
