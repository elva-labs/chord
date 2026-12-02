//! Showing and saving the account key, behind the operating system's
//! check of who is at the machine.
//!
//! On macOS every showing asks for the user's password or Touch ID
//! (LocalAuthentication's device owner policy). Saving the key to a file
//! asks again unless the last answer is under a minute old. Elsewhere no
//! such check is made yet and the key shows at once.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::AppHandle;
use zeroize::Zeroizing;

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

/// Asks who is at the machine, `reason` worded as the system's sheet
/// shows it. Answers whether the user passed; an error when it could not
/// be asked.
#[cfg(target_os = "macos")]
fn ask_owner(reason: &str) -> Result<bool, String> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    let (send, receive) = std::sync::mpsc::channel::<bool>();
    let context = unsafe { LAContext::new() };
    let policy = LAPolicy::DeviceOwnerAuthentication;
    if unsafe { context.canEvaluatePolicy_error(policy) }.is_err() {
        // No password is set on the machine: nothing can be asked.
        return Ok(true);
    }
    let reply = RcBlock::new(move |passed: Bool, _error: *mut NSError| {
        let _ = send.send(passed.as_bool());
    });
    let reason = NSString::from_str(reason);
    unsafe { context.evaluatePolicy_localizedReason_reply(policy, &reason, &reply) };
    receive
        .recv()
        .map_err(|_| "the system did not answer".to_string())
}

#[cfg(not(target_os = "macos"))]
fn ask_owner(_reason: &str) -> Result<bool, String> {
    Ok(true)
}

/// The account key in its written form once the user passed the check;
/// none when they did not or this machine holds no key.
pub fn show(account: &chord_core::account_here::AccountHere) -> Result<Option<String>, String> {
    if !ask_owner("show your Chord account key")? {
        return Ok(None);
    }
    note_answer();
    Ok(account.key_text()?.map(|text| text.to_string()))
}

/// Saves the account key to a file the user picks. Answers whether it was
/// saved.
pub fn save(
    app: &AppHandle,
    account: &chord_core::account_here::AccountHere,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    if !answered_lately() {
        if !ask_owner("save your Chord account key")? {
            return Ok(false);
        }
        note_answer();
    }
    let Some(text) = account.key_text()? else {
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
    file.write_all(bytes)?;
    file.sync_all()
}
