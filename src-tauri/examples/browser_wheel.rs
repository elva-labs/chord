//! A small bridge for the macOS WebKit integration probe.
#![cfg(target_os = "macos")]
#[path = "../src/browser/native_view.rs"]
mod native_view;

/// # Safety
/// Swift passes a live WKWebView on the main thread.
#[no_mangle]
pub unsafe extern "C" fn browser_probe(view: *const objc2_web_kit::WKWebView, step: u32) {
    use chord_core::browser_stream::{Viewport, Wheel};
    let view = &*view;
    match step {
        0 => native_view::park(view, 400., 600., false, true),
        1 => native_view::scroll(
            view,
            Wheel {
                x: 80,
                y: 900,
                dy: 100,
            },
            Viewport {
                width: 400,
                height: 600,
                direct: true,
            },
        ),
        _ => native_view::restore(
            view,
            objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(0., 0.),
                objc2_foundation::NSSize::new(500., 500.),
            ),
        ),
    }
}
