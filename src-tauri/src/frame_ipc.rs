//! Holds the IPC to the main frame of each webview, on macOS.
//!
//! WebKit lets every frame of a page post to the page's script message
//! handlers, and wry hands Tauri each message with the address of the frame
//! that sent it. Tauri counts any address on a scheme the app registered as
//! local, and a local message reaches every command with no check beyond
//! the invoke key. The frames the window draws pages in are served from
//! the app's own scheme, so a frame's message would arrive as local.
//!
//! Tauri offers no hook ahead of that judgement, so the message handler wry
//! installs is wrapped where WebKit calls it: a message from any frame but
//! the main one is dropped before wry or Tauri see it. Only the main frame
//! holds the invoke key, so nothing the app does is lost.
//!
//! On Linux wry reports the main frame's address for every message, so
//! there a frame's message counts as local whatever this does; on Windows
//! the frames have no handler to post to.

use std::sync::OnceLock;

use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};

/// The name of wry's handler class, which goes on with wry's version.
const HANDLER: &[u8] = b"wry::wkwebview::class::wry_web_view_delegate::WryWebViewDelegate";

/// wry's own implementation, called for a main frame's message.
static WRY: OnceLock<Imp> = OnceLock::new();

type Receive = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

unsafe extern "C-unwind" fn receive(
    this: *mut AnyObject,
    cmd: Sel,
    controller: *mut AnyObject,
    message: *mut AnyObject,
) {
    let main = unsafe {
        let frame: *mut AnyObject = msg_send![message, frameInfo];
        !frame.is_null() && {
            let main: Bool = msg_send![frame, isMainFrame];
            main.as_bool()
        }
    };
    if !main {
        eprintln!("ipc: refused a message from a frame");
        return;
    }
    if let Some(wry) = WRY.get() {
        let wry: Receive = unsafe { std::mem::transmute::<Imp, Receive>(*wry) };
        unsafe { wry(this, cmd, controller, message) };
    }
}

/// Wraps wry's handler. Called as a page starts loading, once a webview
/// exists, since wry declares its class with the first one; every webview,
/// earlier or later, goes through the wrapper. A build where the class or method is gone
/// cannot hold frames back, so a debug build stops there.
pub fn install() {
    if WRY.get().is_some() {
        return;
    }
    let method = AnyClass::classes()
        .iter()
        .find(|class| class.name().to_bytes().starts_with(HANDLER))
        .and_then(|class| {
            class.instance_method(sel!(userContentController:didReceiveScriptMessage:))
        });
    let Some(method) = method else {
        let error = "ipc: wry's message handler was not found, frames are not held back";
        if cfg!(debug_assertions) {
            panic!("{error}");
        }
        eprintln!("{error}");
        return;
    };
    let _ = WRY.set(method.implementation());
    let ours = unsafe { std::mem::transmute::<Receive, Imp>(receive) };
    unsafe { method.set_implementation(ours) };
}

#[cfg(test)]
mod tests {
    /// The wrap reaches into wry's own class, so it is checked against one
    /// wry release. A release build where the class is gone runs with frames
    /// not held back, so moving wry fails here until the wrap is checked
    /// again against the new release and this version is moved with it.
    #[test]
    fn wry_is_the_release_the_wrap_was_checked_against() {
        let lock = include_str!("../Cargo.lock");
        let wry = lock
            .split("[[package]]")
            .find(|package| package.contains("\nname = \"wry\"\n"))
            .and_then(|package| {
                package
                    .lines()
                    .find_map(|line| line.strip_prefix("version = \""))
                    .map(|version| version.trim_end_matches('"'))
            });
        assert_eq!(wry, Some("0.57.3"));
    }
}
