//! A frame can block the window's JavaScript event loop, including its
//! timers. Only the trusted window page can register frames or send beats.
//! Each desktop owns its own main webview, including a desktop following
//! another machine. Nothing here travels to the machine serving the file.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{State, Webview};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

type Recovery = (Vec<String>, String, String);

const LIMIT: Duration = Duration::from_secs(15);
const SAMPLE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Watch(Mutex<Window>);

#[derive(Default)]
struct Window {
    document: String,
    revision: u64,
    live: Vec<String>,
    snapshot: String,
    images: String,
    recovery: Option<Recovery>,
    asleep: bool,
    clock: Clock,
    worker: bool,
}

#[derive(Default)]
struct Clock {
    previous: Option<Instant>,
    silence: Duration,
    beat: u64,
}

impl Clock {
    fn reset(&mut self) {
        self.previous = None;
        self.silence = Duration::ZERO;
        self.beat += 1;
    }

    fn sample(&mut self, now: Instant, eligible: bool) -> bool {
        if !eligible {
            self.reset();
            return false;
        }
        let Some(last) = self.previous.replace(now) else {
            return false;
        };
        let elapsed = now.saturating_duration_since(last);
        // A stalled native event loop or a suspended machine supplies no
        // evidence about the page during the gap.
        if elapsed > SAMPLE * 2 {
            self.reset();
            return false;
        }
        self.silence += elapsed;
        self.silence >= LIMIT
    }
}

impl Window {
    fn stop(&mut self, beat: u64) -> bool {
        if self.live.is_empty() || self.asleep || self.clock.beat != beat {
            return false;
        }
        // Any live frame could have entered a loop after initialization.
        // Keep all of them stopped until an explicit retry.
        self.recovery = Some((
            std::mem::take(&mut self.live),
            std::mem::take(&mut self.snapshot),
            std::mem::take(&mut self.images),
        ));
        self.document.clear();
        self.clock.reset();
        true
    }
}

impl Watch {
    pub fn power(&self, asleep: bool) {
        self.power_event(asleep, cfg!(target_os = "macos"));
    }

    fn power_event(&self, asleep: bool, paired_wake: bool) {
        let mut state = self.0.lock().unwrap();
        // Clock-based wake detection can miss short suspends.
        state.asleep = asleep && paired_wake;
        state.clock.reset();
    }

    pub fn navigating(&self) {
        let mut state = self.0.lock().unwrap();
        state.live.clear();
        state.snapshot.clear();
        state.images = String::new();
        state.document.clear();
        state.clock.reset();
    }
}

#[tauri::command]
pub fn page_recovery(
    webview: Webview,
    watch: State<'_, Arc<Watch>>,
) -> Result<(String, Option<Recovery>), String> {
    if webview.label() != "main" {
        return Err("Not the main window".into());
    }
    let mut state = watch.0.lock().unwrap();
    state.document = uuid::Uuid::new_v4().to_string();
    state.revision = 0;
    Ok((state.document.clone(), state.recovery.take()))
}

#[tauri::command]
pub fn page_watch(
    webview: Webview,
    watch: State<'_, Arc<Watch>>,
    document: String,
    revision: u64,
    live: Vec<String>,
    snapshot: String,
    images: Option<String>,
) -> Result<(), String> {
    let mut state = watch.0.lock().unwrap();
    if webview.label() != "main"
        || document.is_empty()
        || document != state.document
        || revision <= state.revision
    {
        return Err("Page no longer current".into());
    }
    state.revision = revision;
    state.live = live;
    state.snapshot = snapshot;
    if state.live.is_empty() {
        state.images = String::new();
    } else if let Some(images) = images {
        state.images = images;
    }
    state.clock.reset();
    if !state.live.is_empty() && !state.worker {
        state.worker = true;
        let watch = Arc::clone(&watch);
        std::thread::spawn(move || monitor(webview, watch));
    }
    Ok(())
}

#[tauri::command]
pub fn page_beat(webview: Webview, watch: State<'_, Arc<Watch>>, document: String) {
    let mut state = watch.0.lock().unwrap();
    if webview.label() == "main" && document == state.document && !state.live.is_empty() {
        state.clock.reset();
    }
}

#[cfg(target_os = "macos")]
fn exposed(state: objc2_app_kit::NSWindowOcclusionState, asleep: bool) -> bool {
    state.contains(objc2_app_kit::NSWindowOcclusionState::Visible) && !asleep
}

#[cfg(target_os = "macos")]
fn on_screen(view: &Webview) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    // AppKit owns both the occlusion state and the screen of the window.
    let _ = view.with_webview(move |platform| {
        let wk = unsafe { &*platform.inner().cast::<objc2_web_kit::WKWebView>() };
        let visible = wk.window().is_some_and(|window| {
            exposed(
                window.occlusionState(),
                crate::browser::capture::display_asleep(&window),
            )
        });
        let _ = tx.send(visible);
    });
    rx.recv_timeout(SAMPLE).unwrap_or(false)
}

fn monitor(view: Webview, watch: Arc<Watch>) {
    let window = view.window();
    loop {
        std::thread::sleep(SAMPLE);
        let foreground = window.is_focused().unwrap_or(false)
            && window.is_visible().unwrap_or(false)
            && !window.is_minimized().unwrap_or(true);
        #[cfg(target_os = "macos")]
        let foreground = foreground && on_screen(&view);
        let beat = {
            let mut state = watch.0.lock().unwrap();
            if state.live.is_empty() {
                state.worker = false;
                return;
            }
            let eligible = foreground && !state.asleep;
            if !state.clock.sample(Instant::now(), eligible) {
                continue;
            }
            state.clock.beat
        };
        // A finite task can look exactly like a loop. The user decides,
        // and a beat while the question is open cancels the stop.
        let stop = view
            .dialog()
            .message(
                "A page or app may still be busy. Reloading stops the pages and apps in this window. Sessions keep running, but unsaved file edits will be lost.",
            )
            .title("This window isn’t answering")
            .parent(&window)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Stop and reload".into(),
                "Keep waiting".into(),
            ))
            .blocking_show();
        let mut state = watch.0.lock().unwrap();
        if stop && state.stop(beat) {
            drop(state);
            recover(&view);
        } else {
            state.clock.reset();
        }
    }
}

#[cfg(target_os = "macos")]
fn recover(view: &Webview) {
    use objc2::{
        msg_send,
        runtime::{AnyObject, Bool},
        sel,
    };
    let _ = view.with_webview(|webview| unsafe {
        // WKWebView reload queues behind a stuck script. This private
        // selector resets this view. Tauri's termination handler reloads it.
        let v = webview.inner() as *mut AnyObject;
        let available: Bool =
            msg_send![v, respondsToSelector:sel!(_killWebContentProcessAndResetState)];
        if available.as_bool() {
            let _: () = msg_send![v, _killWebContentProcessAndResetState];
        } else {
            let _: *mut AnyObject = msg_send![v, reload];
        }
    });
}

#[cfg(target_os = "linux")]
fn recover(view: &Webview) {
    use webkit2gtk::WebViewExt;
    let _ = view.with_webview(|webview| {
        webview.inner().terminate_web_process();
        webview.inner().reload();
    });
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn recover(view: &Webview) {
    // WebView2 can share renderer processes. Reload just this control.
    let _ = view.reload();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn covered_or_sleeping_displays_do_not_count() {
        use objc2_app_kit::NSWindowOcclusionState as State;
        assert!(exposed(State::Visible, false));
        assert!(!exposed(State::empty(), false));
        assert!(!exposed(State::Visible, true));
    }

    #[test]
    fn only_consecutive_foreground_samples_count() {
        let mut clock = Clock::default();
        let start = Instant::now();
        for n in 0..15 {
            assert!(!clock.sample(start + SAMPLE * n, true));
        }
        assert!(!clock.sample(start + LIMIT, false));
        for n in 16..31 {
            assert!(!clock.sample(start + SAMPLE * n, true));
        }
        assert!(!clock.sample(start + SAMPLE * 200, true));
        for n in 201..216 {
            assert!(!clock.sample(start + SAMPLE * n, true));
        }
        assert!(clock.sample(start + SAMPLE * 216, true));
    }

    #[test]
    fn short_suspend_without_a_wake_notification_starts_a_fresh_wait() {
        let watch = Watch::default();
        for paired in [true, false] {
            watch.power_event(true, paired);
            let state = watch.0.lock().unwrap();
            assert_eq!(state.asleep, paired);
            assert!(state.clock.previous.is_none());
            assert_eq!(state.clock.silence, Duration::ZERO);
        }
    }

    #[test]
    fn late_beat_sleep_and_navigation_cancel_a_pending_stop() {
        let watch = Watch::default();
        {
            let mut s = watch.0.lock().unwrap();
            s.live.push("page".into());
            s.clock.reset();
            assert!(!s.stop(0));
        }
        watch.power(true);
        assert!(!watch.0.lock().unwrap().stop(1));
        watch.power(false);
        assert!(!watch.0.lock().unwrap().stop(2));
        watch.navigating();
        assert!(!watch.0.lock().unwrap().stop(3));
    }

    #[test]
    fn recovery_is_local_and_cannot_repeat_without_new_registration() {
        let window = || Window {
            live: vec!["page".into(), "app".into()],
            snapshot: "draft".into(),
            images: "attachment".into(),
            ..Window::default()
        };
        let mut first = window();
        let second = window();
        assert!(first.stop(0));
        assert!(!first.stop(1));
        assert_eq!(
            first.recovery.take(),
            Some((second.live, "draft".into(), "attachment".into()))
        );
        assert!(second.recovery.is_none());
    }
}
