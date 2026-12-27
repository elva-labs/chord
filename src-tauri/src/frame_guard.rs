//! Only the main webview hosts Chord's sandboxed frames. A plugin's
//! initialization script would also run in the embedded browser's tabs.
use tauri::Manager;
use tokio::sync::watch;

pub struct Guard(watch::Receiver<bool>);

impl Guard {
    // Compilation is asynchronous. Dropping the sender without installing
    // the filter refuses both pending and subsequent frame requests.
    pub async fn ready(&self) -> Result<(), String> {
        self.0
            .clone()
            .wait_for(|installed| *installed)
            .await
            .map(|_| ())
            .map_err(|_| "Could not install the frame network rules".into())
    }
}

pub fn create_main(app: &tauri::App) -> tauri::Result<()> {
    let (installed, ready) = watch::channel(false);
    app.manage(Guard(ready));
    let main = tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
        .initialization_script_for_all_frames(include_str!("frame_guard.js"))
        .build()?;
    #[cfg(target_os = "linux")]
    let path = app.path().app_cache_dir()?.join("frame-filters");
    main.with_webview(move |view| {
        #[cfg(target_os = "macos")]
        install(view, installed);
        #[cfg(target_os = "linux")]
        install(view, path, installed);
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            // WebView2 has no child-frame filter for speculative connects.
            let _ = view;
            let _ = installed.send(true);
        }
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
const RULES: &str = include_str!("frame_rules.json");

#[cfg(target_os = "macos")]
fn install(view: tauri::webview::PlatformWebview, installed: watch::Sender<bool>) {
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSError, NSString};
    use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKWebView};

    // with_webview and WebKit's completion block run on the main thread.
    unsafe {
        let Some(store) = WKContentRuleListStore::defaultStore(MainThreadMarker::new().unwrap())
        else {
            return;
        };
        let webview = &*view.inner().cast::<WKWebView>();
        let controller = webview.configuration().userContentController();
        let done =
            block2::RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
                if let Some(list) = list.as_ref() {
                    controller.addContentRuleList(list);
                    let _ = installed.send(true);
                } else {
                    eprintln!("frame network rules: {:?}", error.as_ref());
                }
            });
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str("ChordFrames")),
            Some(&NSString::from_str(RULES)),
            Some(&done),
        );
    }
}

#[cfg(target_os = "linux")]
fn install(
    view: tauri::webview::PlatformWebview,
    path: std::path::PathBuf,
    installed: watch::Sender<bool>,
) {
    use std::ffi::CString;
    use std::ptr;
    use webkit2gtk::glib::{gobject_ffi, translate::ToGlibPtr, Bytes};
    use webkit2gtk::{ffi, gio, UserContentManager, WebViewExt};

    // The Rust bindings expose content filters only through the C API.
    // GIO keeps the store alive until it calls saved on this main context.
    type Pending = (UserContentManager, watch::Sender<bool>);
    unsafe extern "C" fn saved(
        store: *mut gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        data: *mut std::ffi::c_void,
    ) {
        let (manager, installed) = *Box::from_raw(data.cast::<Pending>());
        let filter = ffi::webkit_user_content_filter_store_save_finish(
            store.cast(),
            result,
            ptr::null_mut(),
        );
        if filter.is_null() {
            eprintln!("could not compile frame network rules");
            return;
        }
        ffi::webkit_user_content_manager_add_filter(manager.to_glib_none().0, filter);
        ffi::webkit_user_content_filter_unref(filter);
        let _ = installed.send(true);
    }

    let Some(manager) = view.inner().user_content_manager() else {
        return;
    };
    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return;
    };
    let source = Bytes::from_static(RULES.as_bytes());
    unsafe {
        let store = ffi::webkit_user_content_filter_store_new(path.as_ptr());
        if store.is_null() {
            return;
        }
        let pending = Box::new((manager, installed));
        ffi::webkit_user_content_filter_store_save(
            store,
            c"ChordFrames".as_ptr(),
            source.to_glib_none().0,
            ptr::null_mut(),
            Some(saved),
            Box::into_raw(pending).cast(),
        );
        gobject_ffi::g_object_unref(store.cast());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use tauri::async_runtime::block_on;

    #[test]
    fn waits_for_installation_and_refuses_frames_on_failure() {
        for success in [true, false] {
            let (sender, receiver) = watch::channel(false);
            let guard = Guard(receiver);
            let mut first = std::pin::pin!(guard.ready());
            let mut context = Context::from_waker(Waker::noop());
            assert_eq!(first.as_mut().poll(&mut context), Poll::Pending);
            if success {
                sender.send(true).unwrap();
            }
            drop(sender);
            assert_eq!(block_on(first).is_ok(), success);
            assert_eq!(block_on(guard.ready()).is_ok(), success);
        }
    }
}
