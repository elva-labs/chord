use webview2_com::{
    CapturePreviewCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    },
};
use windows_webview::Win32::{
    System::Com::{STREAM_SEEK_END, STREAM_SEEK_SET},
    UI::Shell::SHCreateMemStream,
};

pub fn start(controller: ICoreWebView2Controller, send: std::sync::mpsc::Sender<Vec<u8>>) {
    // WebView2 owns the completion handler until the PNG is in the stream.
    unsafe {
        let Ok(view) = controller.CoreWebView2() else {
            return;
        };
        let Some(stream) = SHCreateMemStream(None) else {
            return;
        };
        let output = stream.clone();
        let done = CapturePreviewCompletedHandler::create(Box::new(move |status| {
            status?;
            let mut size = 0;
            output.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            if size == 0 || size > 8 * 1024 * 1024 {
                return Ok(());
            }
            output.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0; size as usize];
            let mut read = 0;
            output
                .Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
                .ok()?;
            if read as u64 == size {
                let _ = send.send(bytes);
            }
            Ok(())
        }));
        let _ = view.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &done,
        );
    }
}
