//! A phone view has its own document and never moves the desktop tab.
use super::*;
use chord_core::browser_stream::{Capture, End, Picture, Viewport};
use objc2::Message;
use objc2_app_kit::{NSBitmapImageFileType, NSEvent};
use objc2_core_graphics::{CGEvent, CGScrollEventUnit};
use objc2_foundation::{NSNumber, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};
use std::sync::mpsc;

pub fn install(app: AppHandle, core: &chord_core::Core) {
    core.browser_source(move |source, size| open(&app, source, size));
}

struct Parked(Webview<Wry>, TabId);

impl Parked {
    fn watching(&self, started: bool) {
        let app = self.0.app_handle();
        if let Some(browser) = app.try_state::<Arc<Browser>>() {
            let snapshot = {
                let mut tabs = browser.tabs.lock().unwrap();
                tabs.watching(self.1, started);
                tabs.snapshot()
            };
            emit_snapshot(app, &snapshot);
        }
    }
}
impl Drop for Parked {
    fn drop(&mut self) {
        self.watching(false);
        let _ = self.0.close();
    }
}

fn open(app: &AppHandle, source: &str, size: Viewport) -> Result<Capture, End> {
    let browser = app
        .try_state::<Arc<Browser>>()
        .ok_or(End::Closed)?
        .inner()
        .clone();
    let (id, address) = browser
        .shown
        .lock()
        .unwrap()
        .get(source)
        .cloned()
        .ok_or(End::Closed)?;
    let url = Url::parse(&address).map_err(|_| End::Closed)?;
    let current = move || {
        if browser
            .tabs
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|tab| tab.url == address && tab.error.is_none())
        {
            Ok(())
        } else {
            Err(End::Closed)
        }
    };
    current()?;
    let window = app.get_window("main").ok_or(End::Closed)?;
    let (sent, loaded) = mpsc::sync_channel(1);
    let builder = WebviewBuilder::new(
        format!("phone-page-{}", uuid::Uuid::new_v4()),
        WebviewUrl::External(url.clone()),
    )
    .on_navigation(navigation_allowed)
    .on_new_window(|_, _| NewWindowResponse::Deny)
    .on_page_load(move |_, event| {
        if matches!(event.event(), PageLoadEvent::Finished) {
            let _ = sent.try_send(());
        }
    });
    let view = Parked(
        window
            .add_child(
                apply_platform(builder),
                LogicalPosition::new(-f64::from(size.width) - 32., 0.),
                LogicalSize::new(f64::from(size.width), f64::from(size.height)),
            )
            .map_err(|_| End::Stalled)?,
        id,
    );
    view.watching(true);
    capture::paint_while_covered(&view.0).map_err(|_| End::Stalled)?;
    loaded
        .recv_timeout(Duration::from_secs(8))
        .map_err(|_| End::Stalled)?;
    let mut tall = false;
    let mut first = true;
    Ok(Box::new(move |dy| {
        current()?;
        let mut picture = view.picture(dy, size)?;
        let expand = first && !size.direct && picture.tall;
        first = false;
        if expand || (tall && !picture.tall) {
            tall = expand;
            view.resize(size, tall)?;
            picture = view.picture(0, size)?;
            if tall && !picture.tall {
                tall = false;
                view.resize(size, false)?;
                picture = view.picture(0, size)?;
            }
        }
        picture.tall = tall;
        current()?;
        if view.0.url().map_err(|_| End::Closed)? != url {
            return Err(End::Closed);
        }
        Ok(picture)
    }))
}

impl Parked {
    fn resize(&self, size: Viewport, tall: bool) -> Result<(), End> {
        self.0
            .set_size(LogicalSize::new(
                size.width,
                size.height * if tall { 2 } else { 1 },
            ))
            .map_err(|_| End::Stalled)
    }

    fn picture(&self, dy: i32, size: Viewport) -> Result<Picture, End> {
        let (send, recv) = mpsc::sync_channel(1);
        self.0
            .with_webview(move |platform| {
                // The WKWebView and its snapshot callbacks stay on the main thread.
                let view = unsafe { &*(platform.inner() as *const WKWebView) };
                let state = capture::native::window_state(view);
                if view.isHidden() || !state.visible || state.minimised || state.display_asleep {
                    return;
                }
                if dy != 0 {
                    let Some(event) = CGEvent::new_scroll_wheel_event2(
                        None,
                        CGScrollEventUnit::Pixel,
                        1,
                        -dy,
                        0,
                        0,
                    )
                    .and_then(|event| NSEvent::eventWithCGEvent(&event)) else {
                        return;
                    };
                    view.scrollWheel(&event);
                }
                unsafe {
                    after_paint(view, size, send);
                }
            })
            .map_err(|_| End::Stalled)?;
        recv.recv_timeout(Duration::from_secs(2))
            .map_err(|_| End::Stalled)
    }
}

// Only the private content world produces the layout string. An absent
// animation callback expires the capture instead of reusing stale pixels.
unsafe fn after_paint(view: &WKWebView, size: Viewport, send: mpsc::SyncSender<Picture>) {
    let mtm = objc2::MainThreadMarker::new().unwrap();
    let world =
        WKContentWorld::worldWithName(&NSString::from_str(crate::browser_page::APP_WORLD), mtm);
    let retained = view.retain();
    let painted = block2::RcBlock::new(
        move |value: *mut objc2::runtime::AnyObject, error: *mut objc2_foundation::NSError| {
            if !error.is_null() || value.is_null() {
                return;
            }
            let Ok(layout) = serde_json::from_str::<serde_json::Value>(
                &(*(value as *const NSString)).to_string(),
            ) else {
                return;
            };
            let top = layout["top"].as_i64().unwrap_or_default() as i32;
            let tall = layout["safe"] == true;
            snapshot(&retained, size, top, tall, send.clone());
        },
    );
    let script = if size.direct {
        "await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))); return JSON.stringify({top:Math.round(scrollY)});"
    } else {
        include_str!("viewport.js")
    };
    view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
        &NSString::from_str(script),
        None,
        None,
        &world,
        Some(&painted),
    );
}

unsafe fn snapshot(
    view: &WKWebView,
    size: Viewport,
    top: i32,
    tall: bool,
    answer: mpsc::SyncSender<Picture>,
) {
    let block = block2::RcBlock::new(
        move |image: *mut objc2_app_kit::NSImage, error: *mut objc2_foundation::NSError| {
            if let Ok(jpeg) = capture::native::encode(image, error, NSBitmapImageFileType::JPEG) {
                let _ = answer.try_send(Picture { jpeg, top, tall });
            }
        },
    );
    let config = WKSnapshotConfiguration::new(objc2::MainThreadMarker::new().unwrap());
    config.setAfterScreenUpdates(true);
    if !size.direct {
        config.setSnapshotWidth(Some(&NSNumber::new_f64(f64::from(size.width) * 0.6)));
    }
    view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
}
