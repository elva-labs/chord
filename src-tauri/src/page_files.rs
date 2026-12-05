//! The files a presented HTML page loads from its own folder, served to
//! the window under a scheme of the app's own.
//!
//! The window asks for a base address each time it draws a page, and the
//! page's relative references resolve against it. The address names the
//! page by a token drawn at random, never by a path, so nothing that runs
//! in the window can name a folder of its choosing, and a token reaches the
//! one page's folder and nothing else. Only the main window's webview is
//! answered: a browser tab is a webview of its own and gets nothing. Which
//! files a page may load is the core's rule, applied where the files are, a
//! remote machine included.
//!
//! The documents the window draws in frames of their own, a presented page,
//! a plugin's page and the frame Mermaid lays diagrams out in, are served
//! under the same scheme. The window hands one over and is given its
//! address, under a token drawn at random, and the frame loads it from
//! there. A document loaded from an address of its own takes no policy from
//! the window, so the window's policy can be strict while the frames run
//! their own scripts. Each is answered with a policy that holds every frame
//! to the most any of them needs, and the document's own policy narrows it.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use chord_core::page_files::{PageFile, PageFileWire};
use chord_core::Core;
use serde_json::json;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, State, UriSchemeContext, UriSchemeResponder, Wry};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::remote::{route, Remotes, Route};

/// The scheme the files are served under.
pub const SCHEME: &str = "chord-page";

/// What a document served under the scheme may do, should one ever be
/// opened as a page of its own, an SVG above all: run nothing and load
/// nothing, in a sandbox with no origin.
const DOCUMENT_POLICY: &str =
    "default-src 'none'; img-src data:; style-src 'unsafe-inline'; sandbox";

/// The scheme as a source in a policy, as each platform's webview takes
/// it: the scheme itself, or the address Windows takes it at.
const PAGES: &str = if cfg!(any(windows, target_os = "android")) {
    "http://chord-page.localhost"
} else {
    "chord-page:"
};

/// What a frame's document may do at most: run the scripts it carries,
/// load images, media, fonts and styles from what it carries and from a
/// page's folder, and nothing from the network. It opens no frame, worker
/// or plugin, sends no form, and runs in a sandbox with no origin. The
/// document's own policy narrows this to what that frame needs. Kept one
/// directive a line with `PAGES` for the scheme, in a file the browser
/// tests serve their frames under too.
static FRAME_POLICY: LazyLock<String> = LazyLock::new(|| {
    include_str!("../frame-policy.txt")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.replace("PAGES", PAGES))
        .collect::<Vec<_>>()
        .join("; ")
});

/// What a frame is answered with when its document is no longer kept: a
/// page that tells the window its own address, so the window hands the
/// document over again. It runs only its own line of script.
const GONE: &str =
    "<!doctype html><script>parent.postMessage({workbenchFrameGone:location.href},\"*\")</script>";
const GONE_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; sandbox allow-scripts";

/// The path under the scheme that frames' documents are served at, before
/// each one's token. No drawing's token is this word.
const FRAMES: &str = "frame";

/// How many bytes of frames' documents are kept, and how many documents.
/// Past either, the oldest goes. A frame loads its document again when its
/// element is moved or it reloads, and one that finds it gone is answered
/// with `GONE`.
const FRAME_BYTES: usize = 64 * 1024 * 1024;
const FRAMES_KEPT: usize = 256;

/// How many of one drawing's files are read at once. The rest wait their
/// turn, so a page that asks for files over and over holds no more than
/// this many reads, and their bytes, in the app or on the wire, and keeps
/// no other page waiting.
const READS_AT_ONCE: usize = 4;

/// How many of one drawing's requests may wait for a turn; one more is
/// refused at once. A page asks for every picture it holds as it loads, so
/// the line holds a gallery of screenshots, while a page asking for files
/// over and over is turned away rather than queued without end.
const READS_WAITING: usize = 2048;

/// How long the webview may reuse an answer. A page is drawn under a fresh
/// token each time, so an answer is never reused past the drawing it was
/// for, and a file changed on disk shows when the page is drawn again.
const KEPT: &str = "private, max-age=3600";

/// One drawing of a page: the page, and its reads under way and waiting.
struct Drawing {
    page: String,
    reads: Semaphore,
    waiting: AtomicUsize,
    waiting_at_most: usize,
}

impl Drawing {
    fn new(page: &str, at_once: usize, waiting_at_most: usize) -> Self {
        Drawing {
            page: page.to_string(),
            reads: Semaphore::new(at_once),
            waiting: AtomicUsize::new(0),
            waiting_at_most,
        }
    }

    /// A turn to read, at once or after those ahead in line; None when the
    /// line is full.
    async fn turn(&self) -> Option<SemaphorePermit<'_>> {
        if let Ok(turn) = self.reads.try_acquire() {
            return Some(turn);
        }
        if self.waiting.fetch_add(1, Ordering::SeqCst) >= self.waiting_at_most {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        let turn = self.reads.acquire().await.ok();
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        turn
    }
}

/// The documents frames load, by token, oldest first.
#[derive(Default)]
struct Frames {
    kept: VecDeque<(String, Arc<str>)>,
    bytes: usize,
}

impl Frames {
    fn keep(&mut self, token: String, document: Arc<str>, bytes_at_most: usize, at_most: usize) {
        self.bytes += document.len();
        self.kept.push_back((token, document));
        while self.kept.len() > 1 && (self.bytes > bytes_at_most || self.kept.len() > at_most) {
            if let Some((_, gone)) = self.kept.pop_front() {
                self.bytes -= gone.len();
            }
        }
    }

    fn get(&self, token: &str) -> Option<Arc<str>> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == token)
            .map(|(_, document)| Arc::clone(document))
    }

    fn forget(&mut self, token: &str) {
        if let Some(at) = self.kept.iter().position(|(kept, _)| kept == token) {
            if let Some((_, gone)) = self.kept.remove(at) {
                self.bytes -= gone.len();
            }
        }
    }
}

/// The drawings of pages, and the documents of frames, by token.
#[derive(Default)]
pub struct Pages {
    known: Mutex<HashMap<String, Arc<Drawing>>>,
    frames: Mutex<Frames>,
}

impl Pages {
    /// A token for one drawing of a page.
    fn give(&self, page: &str) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let drawing = Drawing::new(page, READS_AT_ONCE, READS_WAITING);
        self.known
            .lock()
            .expect("pages lock")
            .insert(token.clone(), Arc::new(drawing));
        token
    }

    fn drawing(&self, token: &str) -> Option<Arc<Drawing>> {
        self.known.lock().expect("pages lock").get(token).cloned()
    }

    /// A token for a frame's document.
    fn frame(&self, document: String) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.frames.lock().expect("frames lock").keep(
            token.clone(),
            Arc::from(document),
            FRAME_BYTES,
            FRAMES_KEPT,
        );
        token
    }

    fn frame_document(&self, token: &str) -> Option<Arc<str>> {
        self.frames.lock().expect("frames lock").get(token)
    }

    fn forget_frame(&self, token: &str) {
        self.frames.lock().expect("frames lock").forget(token);
    }
}

/// The scheme's root, as each platform's webview takes a custom one. On
/// Windows it is `http://`, as the window's own address is while no window
/// asks for `https://`, which a test holds to.
fn root() -> String {
    if cfg!(any(windows, target_os = "android")) {
        format!("http://{SCHEME}.localhost/")
    } else {
        format!("{SCHEME}://localhost/")
    }
}

/// The address a page's relative references resolve against: the scheme's
/// root and the page's token.
fn base(token: &str) -> String {
    format!("{}{token}/", root())
}

/// The address a frame loads its document from.
fn frame_address(token: &str) -> String {
    format!("{}{FRAMES}/{token}", root())
}

/// The base address for a drawing of a page, `page` as the window names
/// it, a remote one with its host.
#[tauri::command]
pub async fn page_files_base(pages: State<'_, Arc<Pages>>, page: String) -> Result<String, String> {
    Ok(base(&pages.give(&page)))
}

/// The address of a document for a frame of the window's, `html` as the
/// frame is to show it.
#[tauri::command]
pub async fn page_frame(pages: State<'_, Arc<Pages>>, html: String) -> Result<String, String> {
    Ok(frame_address(&pages.frame(html)))
}

/// Lets a frame's document go once its frame is gone.
#[tauri::command]
pub async fn forget_page_frame(
    pages: State<'_, Arc<Pages>>,
    address: String,
) -> Result<(), String> {
    if let Some(token) = address
        .strip_prefix(&root())
        .and_then(|rest| rest.strip_prefix(FRAMES))
        .and_then(|rest| rest.strip_prefix('/'))
    {
        pages.forget_frame(token);
    }
    Ok(())
}

/// `%XX` escapes decoded, the result read as UTF-8. A `%` with no two hex
/// digits after it is refused rather than guessed at.
fn decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A `Range` header's one range, `bytes=a-b` or `bytes=a-`; anything else
/// is read as no range, and the whole file is answered.
fn range(request: &Request<Vec<u8>>) -> Option<(u64, Option<u64>)> {
    let value = request.headers().get(header::RANGE)?.to_str().ok()?;
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    if to.contains(',') {
        return None;
    }
    let from = from.trim().parse().ok()?;
    let to = match to.trim() {
        "" => None,
        to => Some(to.parse().ok()?),
    };
    Some((from, to))
}

fn refused(status: StatusCode, why: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(why.as_bytes().to_vec())
        .expect("a plain response")
}

fn answered(file: PageFile, ranged: bool) -> Response<Vec<u8>> {
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, &file.mime)
        .header(header::CONTENT_SECURITY_POLICY, DOCUMENT_POLICY)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, KEPT)
        .header(header::ACCEPT_RANGES, "bytes");
    // A font is fetched with CORS, from a frame with no origin; nothing
    // else is, so the bytes of an image or a stylesheet stay unreadable to
    // a page's script.
    if file.mime.starts_with("font/") {
        response = response.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    }
    if ranged {
        let last = file.start + (file.bytes.len() as u64).saturating_sub(1);
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {}-{last}/{}", file.start, file.total),
        );
    }
    response.body(file.bytes).expect("a file response")
}

/// The file a request names, read where the page is.
async fn read(
    app: AppHandle,
    page: String,
    file: String,
    range: Option<(u64, Option<u64>)>,
) -> Result<PageFile, String> {
    let core = Arc::clone(&app.state::<Arc<Core>>());
    let remotes = Arc::clone(&app.state::<Arc<Remotes>>());
    crate::blocking(move || match route(&page) {
        Route::Local(page) => core.read_page_file(Path::new(&page), &file, range),
        Route::Remote { host, rest } => {
            let answer = remotes.connection(&host)?.call(
                "read_page_file",
                json!({ "page": rest, "file": file, "from": range.map(|r| r.0), "to": range.and_then(|r| r.1) }),
            )?;
            let wire: PageFileWire = serde_json::from_value(answer)
                .map_err(|e| format!("came back unreadable: {e}"))?;
            PageFile::try_from(wire)
        }
    })
    .await
}

/// A frame's document, under the policy every frame is held to.
fn framed(document: &str) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CONTENT_SECURITY_POLICY, FRAME_POLICY.as_str())
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .body(document.as_bytes().to_vec())
        .expect("a frame's document")
}

/// The answer for a frame whose document is no longer kept.
fn gone() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CONTENT_SECURITY_POLICY, GONE_POLICY)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .body(GONE.as_bytes().to_vec())
        .expect("a gone frame's answer")
}

async fn answer(app: AppHandle, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() != "GET" {
        return refused(StatusCode::METHOD_NOT_ALLOWED, "only read");
    }
    let path = request.uri().path().trim_start_matches('/');
    let (token, rest) = path.split_once('/').unwrap_or((path, ""));
    if token == FRAMES {
        return match app.state::<Arc<Pages>>().frame_document(rest) {
            Some(document) => framed(&document),
            None => gone(),
        };
    }
    let Some(drawing) = app.state::<Arc<Pages>>().drawing(token) else {
        return refused(StatusCode::NOT_FOUND, "is outside the page's folder");
    };
    let Some(file) = decoded(rest) else {
        return refused(StatusCode::NOT_FOUND, "is not a plain relative path");
    };
    let range = range(&request);
    let Some(_turn) = drawing.turn().await else {
        return refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "was not read: the page asked for too many files at once",
        );
    };
    match read(app, drawing.page.clone(), file, range).await {
        Ok(file) => answered(file, range.is_some()),
        Err(why) => refused(StatusCode::NOT_FOUND, &why),
    }
}

/// Answers a request under the scheme, off the main thread.
pub fn handle(
    ctx: UriSchemeContext<'_, Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if ctx.webview_label() != "main" {
        responder.respond(refused(StatusCode::FORBIDDEN, "not for this webview"));
        return;
    }
    let app = ctx.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        responder.respond(answer(app, request).await);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_escapes_and_refuses_a_broken_one() {
        assert_eq!(decoded("shots/b%20c.jpg").as_deref(), Some("shots/b c.jpg"));
        assert_eq!(
            decoded("%2e%2e%2fsecret.png").as_deref(),
            Some("../secret.png")
        );
        assert_eq!(decoded("caf%C3%A9.png").as_deref(), Some("café.png"));
        assert_eq!(decoded("a%2"), None);
        assert_eq!(decoded("a%zz"), None);
        assert_eq!(decoded("%ff"), None);
    }

    #[test]
    fn reads_one_range_and_no_other_kind() {
        let with = |value: &str| {
            Request::builder()
                .header(header::RANGE, value)
                .body(Vec::new())
                .unwrap()
        };
        assert_eq!(range(&with("bytes=0-1")), Some((0, Some(1))));
        assert_eq!(range(&with("bytes=100-")), Some((100, None)));
        assert_eq!(range(&with("bytes=-100")), None);
        assert_eq!(range(&with("bytes=0-1,4-5")), None);
        assert_eq!(range(&with("items=0-1")), None);
        assert_eq!(range(&Request::builder().body(Vec::new()).unwrap()), None);
    }

    #[test]
    fn gives_each_drawing_its_own_token_and_answers_none_it_did_not_give() {
        let pages = Pages::default();
        let first = pages.give("/p/site/page.html");
        let again = pages.give("/p/site/page.html");
        assert_ne!(again, first);
        let page = |token: &str| pages.drawing(token).map(|drawing| drawing.page.clone());
        assert_eq!(page(&first).as_deref(), Some("/p/site/page.html"));
        assert_eq!(page(&again).as_deref(), Some("/p/site/page.html"));
        assert_eq!(page("up.png"), None);
        assert!(base(&first).ends_with(&format!("/{first}/")));
    }

    #[test]
    fn keeps_frames_documents_by_token_until_forgotten_or_crowded_out() {
        let pages = Pages::default();
        let first = pages.frame("<p>one</p>".into());
        let second = pages.frame("<p>two</p>".into());
        assert_ne!(first, second);
        assert_ne!(first, FRAMES);
        assert_eq!(pages.frame_document(&first).as_deref(), Some("<p>one</p>"));
        assert!(frame_address(&first).ends_with(&format!("/{FRAMES}/{first}")));
        assert_eq!(pages.drawing(FRAMES).map(|_| ()), None);

        pages.forget_frame(&first);
        assert_eq!(pages.frame_document(&first), None);
        assert_eq!(pages.frame_document(&second).as_deref(), Some("<p>two</p>"));

        // Past the bytes or the count kept, the oldest goes, never the
        // newest.
        let mut frames = Frames::default();
        frames.keep("a".into(), Arc::from("12345"), 8, 3);
        frames.keep("b".into(), Arc::from("1234"), 8, 3);
        assert!(frames.get("a").is_none());
        assert!(frames.get("b").is_some());
        frames.keep("c".into(), Arc::from("123456789"), 8, 3);
        assert!(frames.get("b").is_none());
        assert!(frames.get("c").is_some());
        frames.keep("d".into(), Arc::from(""), 100, 1);
        assert!(frames.get("c").is_none());
        assert_eq!(frames.bytes, 0);
    }

    #[test]
    fn holds_a_frame_to_no_network_and_a_sandbox() {
        let response = framed("<p>page</p>");
        let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.starts_with("default-src 'none';"));
        assert!(policy.contains("connect-src 'none'"));
        assert!(policy.contains("frame-src 'none'"));
        assert!(policy.ends_with("sandbox allow-scripts"));
        assert!(!policy.contains("https:"));
        assert!(!policy.contains("PAGES"));
        assert!(policy.contains(&format!("img-src {PAGES} data: blob:")));
        if cfg!(windows) {
            assert!(!policy.contains("chord-page:"));
        } else {
            assert!(!policy.contains("http:"));
        }
    }

    #[test]
    fn answers_a_frame_whose_document_is_gone_with_its_address() {
        let response = gone();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.starts_with("default-src 'none';"));
        assert!(policy.ends_with("sandbox allow-scripts"));
        let body = String::from_utf8(response.into_body()).unwrap();
        assert!(body.contains("workbenchFrameGone:location.href"));
    }

    /// The scheme's root is taken as `http://` on Windows, which holds only
    /// while no window asks for `https://`: a window on `https://` would
    /// refuse every frame as mixed content.
    #[test]
    fn no_window_takes_its_pages_over_https() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for window in config["app"]["windows"].as_array().unwrap() {
            assert_ne!(window["useHttpsScheme"], serde_json::json!(true));
        }
    }

    #[test]
    fn reads_a_drawing_a_few_at_a_time_and_turns_away_past_a_short_line() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        use tauri::async_runtime::block_on;

        let drawing = Drawing::new("/p/site/page.html", 1, 1);
        let other = Drawing::new("/p/other/page.html", 1, 1);

        let first = block_on(drawing.turn());
        assert!(first.is_some());
        // The next waits in line.
        let mut second = Box::pin(drawing.turn());
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(second.as_mut().poll(&mut cx), Poll::Pending));
        // One past the line is turned away at once, and another drawing
        // reads as if this one were idle.
        assert!(block_on(drawing.turn()).is_none());
        assert!(block_on(other.turn()).is_some());
        // When the first is done, the one in line reads.
        drop(first);
        assert!(block_on(second).is_some());
        assert_eq!(drawing.waiting.load(Ordering::SeqCst), 0);
    }
}
