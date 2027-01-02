//! A stream borrows the session tab. Only a hidden view changes size.
use super::quality::{Detail, Height};
use super::*;
use chord_core::browser::capture::Frame;
use chord_core::browser_stream::{Capture, End, Picture, Viewport, Wheel};
use objc2::Message;
use objc2_app_kit::NSBitmapImageFileType;
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

pub fn install(app: AppHandle, core: &chord_core::Core) {
    core.browser_source(move |source, device, size| open(&app, source, device, size));
}

struct Watch {
    browser: Arc<Browser>,
    tab: Webview<Wry>,
    id: TabId,
    key: u64,
}

fn restore(tab: &Webview<Wry>, frame: Frame) {
    let _ = tab.with_webview(move |platform| {
        let view = unsafe { &*(platform.inner() as *const WKWebView) };
        native_view::restore(
            view,
            NSRect::new(
                NSPoint::new(frame.x, frame.y),
                NSSize::new(frame.width, frame.height),
            ),
        );
    });
}

pub(super) fn show(browser: &Browser, id: TabId, tab: &Webview<Wry>) {
    let frame = browser
        .parked
        .lock()
        .unwrap()
        .get_mut(&id)
        .and_then(|entry| entry.show());
    if let Some(frame) = frame {
        restore(tab, frame);
    }
}

pub(super) fn agent(browser: &Browser, id: TabId, tab: &Webview<Wry>) {
    let mut entries = browser.parked.lock().unwrap();
    let Some(entry) = entries.get_mut(&id) else {
        return;
    };
    let frame = entry.take_idle();
    drop(entries);
    if let Some(frame) = frame {
        restore(tab, frame);
    } else {
        let _ = with_native_webview(tab, |view| {
            native_view::script(view, "globalThis.endWheel?.()")
        });
    }
}

impl Watch {
    fn watching(&self, start: bool) {
        let snapshot = {
            let mut tabs = self.browser.tabs.lock().unwrap();
            tabs.watching(self.id, start);
            if tabs.get(self.id).is_some_and(|t| t.watchers == 0) {
                tabs.watch_width(self.id, None);
            }
            tabs.snapshot()
        };
        emit_snapshot(self.tab.app_handle(), &snapshot);
    }
    fn picture(
        &self,
        wheel: Wheel,
        size: Viewport,
        tall: bool,
        detail: Detail,
    ) -> Result<Picture, End> {
        let id = self.id;
        let key = self.key;
        let browser = self.browser.clone();
        let app = self.tab.app_handle().clone();
        let (send, recv) = mpsc::sync_channel(1);
        let guard = tauri::async_runtime::block_on(self.browser.views.lock());
        if browser.tabs.lock().unwrap().get(id).is_none() {
            return Err(End::Closed);
        }
        self.tab
            .with_webview(move |platform| {
                let view = unsafe { &*(platform.inner() as *const WKWebView) };
                let shown = browser.active() == Some(id) && browser.place.lock().unwrap().showing;
                let f = view.frame();
                let frame = Frame {
                    x: f.origin.x,
                    y: f.origin.y,
                    width: f.size.width,
                    height: f.size.height,
                };
                let mut entries = browser.parked.lock().unwrap();
                let Some(plan) = entries.get_mut(&id).and_then(|p| p.plan(key, shown, frame))
                else {
                    return;
                };
                let state = capture::native::window_state(view);
                let paused = state.display_asleep || !state.visible || state.minimised;
                let expand = plan.leader && plan.park && !size.direct && !paused;
                if plan.park && (plan.leader || plan.first) {
                    let height = f64::from(plan.size.height) * if expand && tall { 2. } else { 1. };
                    native_view::park(view, f64::from(plan.size.width), height, paused, plan.first);
                }
                drop(entries);
                let mut tabs = browser.tabs.lock().unwrap();
                let width = view.bounds().size.width.round() as u32;
                let changed = tabs.watch_width(id, Some(width)).then(|| tabs.snapshot());
                drop(tabs);
                if let Some(snapshot) = changed {
                    emit_snapshot(&app, &snapshot);
                }
                if wheel.dy != 0 && plan.leader && !paused {
                    native_view::scroll(view, wheel, size);
                }
                let options = Options {
                    size,
                    tall,
                    expand,
                    paused,
                    leader: plan.leader,
                    detail,
                };
                unsafe {
                    snapshot(view, options, send);
                }
            })
            .map_err(|_| End::Stalled)?;
        drop(guard);
        let (tiff, mut picture) = recv
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| End::Stalled)?;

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
            Err(End::TooLarge)
        })?;
        Ok(picture)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _guard = tauri::async_runtime::block_on(self.browser.views.lock());
        let id = self.id;
        let key = self.key;
        let idle = self
            .browser
            .parked
            .lock()
            .unwrap()
            .get_mut(&id)
            .is_some_and(|p| p.leave(key));
        if idle {
            let browser = self.browser.clone();
            let tab = self.tab.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(12)).await;
                let _guard = browser.views.lock().await;
                let mut entries = browser.parked.lock().unwrap();
                if entries.get(&id).is_some_and(|p| p.expired(key)) {
                    let frame = entries.remove(&id).and_then(|mut p| p.show());
                    drop(entries);
                    if let Some(frame) = frame {
                        restore(&tab, frame);
                    }
                }
            });
        }
        self.watching(false);
    }
}

fn open(app: &AppHandle, source: &str, device: &str, size: Viewport) -> Result<Capture, End> {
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
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    browser
        .parked
        .lock()
        .unwrap()
        .entry(id)
        .or_default()
        .join(key, size, device);
    let watch = Watch {
        browser,
        tab,
        id,
        key,
    };
    watch.watching(true);
    let mut height = Height::default();
    let mut last_input = Instant::now();
    let mut ceiling = Detail::Sharp;
    Ok(Box::new(move |wheel| {
        if wheel.dy != 0 {
            last_input = Instant::now();
            ceiling = Detail::Sharp;
        }
        height.capture(wheel, |input, tall| {
            let take = |input, detail| watch.picture(input, size, tall, detail);
            if size.direct {
                take(input, Detail::Sharp)
            } else if last_input.elapsed() < Duration::from_millis(650) {
                take(input, Detail::Soft)
            } else {
                ceiling.capture(input, take)
            }
        })
    }))
}

pub async fn paused_card(tab: &Webview<Wry>) -> Result<Vec<u8>, String> {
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

struct Options {
    size: Viewport,
    tall: bool,
    expand: bool,
    paused: bool,
    leader: bool,
    detail: Detail,
}
unsafe fn snapshot(
    view: &WKWebView,
    options: Options,
    answer: mpsc::SyncSender<(Vec<u8>, Picture)>,
) {
    let Options {
        size,
        tall,
        expand,
        paused,
        leader,
        detail,
    } = options;
    let mtm = objc2::MainThreadMarker::new().unwrap();
    let world = WKContentWorld::defaultClientWorld(mtm);
    let width = view.bounds().size.width;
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
                                details:serde_json::json!({"paused":paused,"leader":leader,"title":layout["title"],"areas":layout["areas"]}),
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
            config.setSnapshotWidth(Some(&NSNumber::new_f64(detail.width(width, size.width))));
            retained.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block);
        },
    );
    let mut script = format!("const extended={}, probing={};", expand && tall, expand);
    if !paused {
        script.push_str("await new Promise(r=>{requestAnimationFrame(()=>requestAnimationFrame(r));setTimeout(r,500)});");
    }
    script.push_str(include_str!("viewport.js"));
    view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
        &NSString::from_str(&script),
        None,
        None,
        &world,
        Some(&layout),
    );
}
