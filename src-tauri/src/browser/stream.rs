//! A stream borrows the session tab. Only a hidden view changes size.
use super::*;
use chord_core::browser_stream::{Capture, End, Picture, Viewport, Wheel};
use objc2::Message;
use objc2_app_kit::{NSBitmapImageFileType, NSEvent, NSScreen};
use objc2_core_graphics::{CGEvent, CGScrollEventUnit};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};
use std::sync::mpsc;

pub fn install(app: AppHandle, core: &chord_core::Core) {
    core.browser_source(move |source, size| open(&app, source, size));
}

struct Watch {
    browser: Arc<Browser>,
    tab: Webview<Wry>,
    id: TabId,
}

impl Watch {
    fn watching(&self, start: bool) {
        let mut tabs = self.browser.tabs.lock().unwrap();
        tabs.watching(self.id, start);
        let last = tabs.get(self.id).is_none_or(|t| t.watchers == 0);
        let snapshot = tabs.snapshot();
        drop(tabs);
        if last {
            if let Some((x, y, w, h)) = self.browser.parked.lock().unwrap().remove(&self.id) {
                let _ = self.tab.with_webview(move |platform| {
                    let view = unsafe { &*(platform.inner() as *const WKWebView) };
                    if view.isHidden() {
                        view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
                    }
                });
            }
        }
        emit_snapshot(self.tab.app_handle(), &snapshot);
    }
    fn picture(&self, wheel: Wheel, size: Viewport, tall: bool) -> Result<Picture, End> {
        let _guard = tauri::async_runtime::block_on(self.browser.views.lock());
        let id = self.id;
        if self.browser.tabs.lock().unwrap().get(id).is_none() {
            return Err(End::Closed);
        }
        let browser = self.browser.clone();
        let (send, recv) = mpsc::sync_channel(1);
        self.tab
            .with_webview(move |platform| {
                let view = unsafe { &*(platform.inner() as *const WKWebView) };
                let hidden = view.isHidden();
                if hidden {
                    let f = view.frame();
                    browser.parked.lock().unwrap().entry(id).or_insert((
                        f.origin.x,
                        f.origin.y,
                        f.size.width,
                        f.size.height,
                    ));
                    let w = f64::from(size.width);
                    let h = f64::from(size.height) * if tall { 2. } else { 1. };
                    let rect = NSRect::new(NSPoint::new(-w - 32., 0.), NSSize::new(w, h));
                    if f != rect {
                        view.setFrame(rect);
                    }
                }
                if wheel.dy != 0 {
                    scroll(view, wheel, size);
                }
                unsafe {
                    snapshot(view, size, hidden && tall, hidden && !size.direct, send);
                }
            })
            .map_err(|_| End::Stalled)?;
        let (tiff, mut picture) = recv
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| End::Stalled)?;
        drop(_guard);
        // Only owned bitmap bytes cross the main-thread boundary.
        picture.jpeg = objc2::rc::autoreleasepool(|_| unsafe {
            let data = objc2_foundation::NSData::from_vec(tiff);
            let bitmap =
                objc2_app_kit::NSBitmapImageRep::imageRepWithData(&data).ok_or(End::Stalled)?;
            let limit = if size.direct { 512 * 1024 } else { 180 * 1024 };
            for quality in [0.7, 0.42, 0.2] {
                let quality = NSNumber::new_f64(quality);
                let properties = objc2_foundation::NSDictionary::from_slices(
                    &[objc2_app_kit::NSImageCompressionFactor],
                    &[&*quality as &objc2::runtime::AnyObject],
                );
                let bytes = bitmap
                    .representationUsingType_properties(NSBitmapImageFileType::JPEG, &properties)
                    .ok_or(End::Stalled)?;
                if bytes.len() <= limit {
                    return Ok(bytes.to_vec());
                }
            }
            Err(End::Stalled)
        })?;
        Ok(picture)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _guard = tauri::async_runtime::block_on(self.browser.views.lock());
        self.watching(false);
    }
}

fn open(app: &AppHandle, source: &str, size: Viewport) -> Result<Capture, End> {
    let browser = app
        .try_state::<Arc<Browser>>()
        .ok_or(End::Closed)?
        .inner()
        .clone();
    let id = *browser
        .shown
        .lock()
        .unwrap()
        .get(source)
        .ok_or(End::Closed)?;
    let tab = app.get_webview(&id.label()).ok_or(End::Closed)?;
    let watch = Watch { browser, tab, id };
    watch.watching(true);
    let mut tall = false;
    Ok(Box::new(move |wheel| {
        let mut picture = watch.picture(wheel, size, tall)?;
        if picture.tall != tall {
            tall = picture.tall;
            picture = watch.picture(Wheel::default(), size, tall)?;
            if tall && !picture.tall {
                tall = false;
                picture = watch.picture(Wheel::default(), size, false)?;
            }
        }
        picture.tall = tall;
        Ok(picture)
    }))
}

// A CG-backed NSEvent has no window. Its locationInWindow is the global
// point with the primary screen's Y axis flipped.
fn scroll(view: &WKWebView, wheel: Wheel, size: Viewport) {
    let scale = view.bounds().size.width / f64::from(size.width);
    let point = NSPoint::new(f64::from(wheel.x) * scale, f64::from(wheel.y) * scale);
    let mut at = view.convertPoint_toView(point, None);
    let screens = NSScreen::screens(objc2::MainThreadMarker::new().unwrap());
    let Some(screen) = screens.firstObject() else {
        return;
    };
    at.y = screen.frame().size.height - at.y;
    let dy = (f64::from(wheel.dy) * scale).round().clamp(-10000., 10000.) as i32;
    if let Some(event) =
        CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, -dy, 0, 0)
    {
        CGEvent::set_location(Some(&event), at);
        if let Some(event) = NSEvent::eventWithCGEvent(&event) {
            view.scrollWheel(&event);
        }
    }
}

pub async fn card(tab: &Webview<Wry>) -> Result<Vec<u8>, String> {
    let (send, recv) = mpsc::sync_channel(1);
    tab.with_webview(move |platform| unsafe {
        let view = &*(platform.inner() as *const WKWebView);
        let frame = view.frame();
        let resize = view.isHidden() && frame.size.width < 2.;
        if resize {
            view.setFrame(NSRect::new(
                NSPoint::new(-832., 0.),
                NSSize::new(800., 600.),
            ));
        }
        let retained = view.retain();
        let block = block2::RcBlock::new(
            move |image: *mut objc2_app_kit::NSImage, error: *mut objc2_foundation::NSError| {
                if resize && retained.isHidden() && retained.frame().origin.x == -832. {
                    retained.setFrame(frame);
                }
                let _ = send.try_send(capture::native::encode(
                    image,
                    error,
                    NSBitmapImageFileType::PNG,
                ));
            },
        );
        let config = WKSnapshotConfiguration::new(objc2::MainThreadMarker::new().unwrap());
        config.setAfterScreenUpdates(false);
        config.setSnapshotWidth(Some(&NSNumber::new_f64(view.bounds().size.width.min(800.))));
        view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
    })
    .map_err(|e| e.to_string())?;
    crate::blocking(move || {
        recv.recv_timeout(Duration::from_secs(4))
            .map_err(|_| "No picture from WebKit.")?
    })
    .await
}

unsafe fn snapshot(
    view: &WKWebView,
    size: Viewport,
    tall: bool,
    expand: bool,
    answer: mpsc::SyncSender<(Vec<u8>, Picture)>,
) {
    let mtm = objc2::MainThreadMarker::new().unwrap();
    let world =
        WKContentWorld::worldWithName(&NSString::from_str(crate::browser_page::APP_WORLD), mtm);
    let retained = view.retain();
    let layout = block2::RcBlock::new(
        move |value: *mut objc2::runtime::AnyObject, error: *mut objc2_foundation::NSError| {
            if !error.is_null() || value.is_null() {
                return;
            }
            let Ok(layout) = serde_json::from_str::<serde_json::Value>(
                &(*(value as *const NSString)).to_string(),
            ) else {
                return;
            };
            let answer = answer.clone();
            let block = block2::RcBlock::new(
                move |image: *mut objc2_app_kit::NSImage, error: *mut objc2_foundation::NSError| {
                    if !error.is_null() || image.is_null() {
                        return;
                    }
                    if let Some(tiff) = (*image).TIFFRepresentation() {
                        let _ = answer.try_send((
                            tiff.to_vec(),
                            Picture {
                                jpeg: Vec::new(),
                                top: layout["top"].as_i64().unwrap_or_default() as i32,
                                address: layout["address"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .chars()
                                    .take(2048)
                                    .collect(),
                                bottom: layout["bottom"] == true,
                                tall: expand
                                    && layout["safe"] == true
                                    && (tall || layout["room"] == true),
                            },
                        ));
                    }
                },
            );
            let config = WKSnapshotConfiguration::new(mtm);
            config.setAfterScreenUpdates(false);
            config.setSnapshotWidth(Some(&NSNumber::new_f64(
                f64::from(size.width) * if size.direct { 1. } else { 0.6 },
            )));
            retained.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
        },
    );
    view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
        &NSString::from_str(include_str!("viewport.js")),
        None,
        None,
        &world,
        Some(&layout),
    );
}
