//! The listener the browser comes back to at the end of a sign-in, on
//! 127.0.0.1 and a port the operating system picks.
//!
//! It holds a few connections at most, reads no more than a request's head
//! of [`HEAD_LIMIT`] bytes from each, and drops one that has not sent its
//! head within [`READ_LIMIT`], so that another process on the machine can
//! neither hold it up nor feed it without limit. A request other than
//! `GET /callback` is answered 404, and a callback other than the one
//! awaited or a request whose `Host` is not the address bound 400, with a
//! line of text for the user. Neither ends the wait.
//!
//! The callback awaited sends the browser on to the issuer's `/signed-in`
//! page, or to `/cancelled` when it carries an error, or to `/unchanged` when
//! the error answers a sign-in that names its account. After the wait the
//! listener stays up for [`LINGER`] and sends any callback to
//! `/not-waiting`.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use url::Url;
use zeroize::Zeroizing;

use super::oauth::error_code;
use super::{Cancel, Error};

/// The most of a request's head that is read. The callback's URL carries a
/// self-contained code, and the browser sends every cookie it holds for
/// 127.0.0.1, whatever the port.
pub(super) const HEAD_LIMIT: usize = 32 * 1024;
/// How long a connection has to send its request's head.
const READ_LIMIT: Duration = Duration::from_secs(5);
/// How long an answer may take to write.
const WRITE_LIMIT: Duration = Duration::from_secs(2);
/// How many connections are held at once. A new one past this drops the
/// oldest.
const CONNECTIONS: usize = 16;
/// How often the listener looks for connections and what they sent.
const POLL: Duration = Duration::from_millis(20);
/// How long the listener stays up after the wait ends.
pub(super) const LINGER: Duration = Duration::from_secs(60);

/// The issuer's pages the browser is sent to.
#[derive(Clone)]
pub(super) struct Pages {
    signed_in: String,
    cancelled: String,
    unchanged: String,
    not_waiting: String,
}

impl Pages {
    pub fn new(issuer: &Url) -> Self {
        let page = |path: &str| {
            let mut url = issuer.clone();
            url.set_path(path);
            url.into()
        };
        Pages {
            signed_in: page("/signed-in"),
            cancelled: page("/cancelled"),
            unchanged: page("/unchanged"),
            not_waiting: page("/not-waiting"),
        }
    }
}

/// The callback a sign-in waits for.
pub(super) struct Expected<'a> {
    pub state: &'a str,
    pub issuer: &'a str,
    /// Whether the callback must carry `iss`.
    pub issuer_required: bool,
    /// Whether the sign-in names its account, which sends every error to
    /// the page that says nothing was changed.
    pub named: bool,
}

/// What the awaited callback brought.
pub(super) enum Answer {
    Code(Zeroizing<String>),
    /// `access_denied`: the user declined.
    Denied,
    /// Another OAuth error code.
    Error(String),
}

/// A request as the listener reads it.
enum Request {
    /// `GET /callback`, with its query's parameters.
    Callback(Vec<(String, Zeroizing<String>)>),
    /// Any other well-formed request.
    Other,
    Malformed,
}

enum Reply<'a> {
    Redirect(&'a str),
    NotFound,
    BadRequest,
}

pub(super) struct Loopback {
    listener: TcpListener,
    port: u16,
    connections: Vec<Connection>,
}

impl Loopback {
    pub fn bind() -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        // The issuer ignores a loopback redirect's port only when it is not
        // the scheme's default.
        if port == 80 {
            return Err(std::io::Error::other("the system picked port 80"));
        }
        Ok(Loopback {
            listener,
            port,
            connections: Vec::new(),
        })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// Waits for the callback `expected` describes and answers the browser.
    pub fn wait(
        &mut self,
        expected: &Expected,
        pages: &Pages,
        deadline: Instant,
        cancel: &Cancel,
    ) -> Result<Answer, Error> {
        loop {
            if let Some(answer) = self.step(|request| awaited(request, expected, pages)) {
                return Ok(answer);
            }
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(Error::Expired);
            }
            thread::sleep(POLL);
        }
    }

    /// Keeps the listener up for [`LINGER`] on a thread of its own, sending
    /// every callback to `/not-waiting`.
    pub fn linger(mut self, pages: Pages) {
        let _ = thread::Builder::new()
            .name("sign-in listener".into())
            .spawn(move || {
                let until = Instant::now() + LINGER;
                while Instant::now() < until {
                    self.step::<()>(|request| {
                        let reply = match request {
                            Request::Callback(_) => Reply::Redirect(&pages.not_waiting),
                            Request::Other => Reply::NotFound,
                            Request::Malformed => Reply::BadRequest,
                        };
                        (reply, None)
                    });
                    thread::sleep(POLL);
                }
            });
    }

    /// Takes the connections waiting, reads what has come in on each, and
    /// answers every request whose head is complete as `handle` says,
    /// stopping at the first that `handle` gives an outcome for.
    fn step<'p, T>(
        &mut self,
        mut handle: impl FnMut(&Request) -> (Reply<'p>, Option<T>),
    ) -> Option<T> {
        self.accept();
        let mut index = 0;
        while index < self.connections.len() {
            match self.connections[index].read() {
                Progress::Reading => index += 1,
                Progress::Gone => {
                    self.connections.remove(index);
                }
                Progress::TooLong => {
                    let connection = self.connections.remove(index);
                    write(connection.stream, &Reply::BadRequest);
                }
                Progress::Head => {
                    let connection = self.connections.remove(index);
                    let (reply, outcome) = handle(&parse(&connection.head, self.port));
                    write(connection.stream, &reply);
                    if outcome.is_some() {
                        return outcome;
                    }
                }
            }
        }
        None
    }

    /// Takes at most [`CONNECTIONS`] of the connections waiting, so that a
    /// step ends however fast connections come, and says how many it took.
    fn accept(&mut self) -> usize {
        let mut taken = 0;
        while taken < CONNECTIONS {
            // An error other than there being nothing to take, such as
            // running out of file handles, is tried again at the next step.
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            taken += 1;
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            if self.connections.len() == CONNECTIONS {
                self.connections.remove(0);
            }
            self.connections.push(Connection {
                stream,
                head: Zeroizing::new(Vec::with_capacity(HEAD_LIMIT + CHUNK)),
                since: Instant::now(),
            });
        }
        taken
    }
}

/// How the callback awaited is answered, and what it brought.
fn awaited<'p>(
    request: &Request,
    expected: &Expected,
    pages: &'p Pages,
) -> (Reply<'p>, Option<Answer>) {
    let Request::Callback(parameters) = request else {
        let reply = match request {
            Request::Malformed => Reply::BadRequest,
            _ => Reply::NotFound,
        };
        return (reply, None);
    };
    match answer(parameters, expected) {
        Some(answer) => {
            let page = match answer {
                Answer::Code(_) => &pages.signed_in,
                Answer::Denied | Answer::Error(_) if expected.named => &pages.unchanged,
                Answer::Denied | Answer::Error(_) => &pages.cancelled,
            };
            (Reply::Redirect(page), Some(answer))
        }
        None => (Reply::BadRequest, None),
    }
}

/// What a callback brought, when it is the one awaited: it carries the
/// state sent, names the issuer when it must or does, and has a code or an
/// error. A parameter given twice makes it not the one.
fn answer(parameters: &[(String, Zeroizing<String>)], expected: &Expected) -> Option<Answer> {
    let one = |name: &str| {
        let mut values = parameters.iter().filter(|(key, _)| key == name);
        match (values.next(), values.next()) {
            (Some((_, value)), None) => Ok(Some(value.as_str())),
            (None, _) => Ok(None),
            (Some(_), Some(_)) => Err(()),
        }
    };
    if one("state").ok()?? != expected.state {
        return None;
    }
    match one("iss").ok()? {
        Some(issuer) if issuer != expected.issuer => return None,
        None if expected.issuer_required => return None,
        _ => {}
    }
    match (one("error").ok()?, one("code").ok()?) {
        (Some("access_denied"), _) => Some(Answer::Denied),
        (Some(error), _) => Some(Answer::Error(error_code(error))),
        (None, Some(code)) if !code.is_empty() => {
            Some(Answer::Code(Zeroizing::new(code.to_string())))
        }
        (None, _) => None,
    }
}

/// Reads a request's head. One whose `Host` is not the address the
/// listener is bound to, as a page reached by another name for this
/// machine would send, is malformed.
fn parse(head: &[u8], port: u16) -> Request {
    let Ok(text) = std::str::from_utf8(head) else {
        return Request::Malformed;
    };
    let mut lines = text.split("\r\n");
    let line = lines.next().unwrap_or_default();
    let mut hosts = lines.filter_map(|header| {
        let (name, value) = header.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    let bound = format!("127.0.0.1:{port}");
    match (hosts.next(), hosts.next()) {
        (Some(host), None) if host == bound => {}
        _ => return Request::Malformed,
    }
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Request::Malformed;
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Request::Malformed;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method != "GET" || path != "/callback" {
        return Request::Other;
    }
    let parameters = url::form_urlencoded::parse(query.as_bytes())
        .map(|(name, value)| (name.into_owned(), Zeroizing::new(value.into_owned())))
        .collect();
    Request::Callback(parameters)
}

/// What the browser shows for a request the listener does not take.
pub(super) const NOT_TAKEN: &str =
    "Chord is not waiting for this request. If you were signing in, start again from Chord.\n";

fn write(mut stream: TcpStream, reply: &Reply) {
    let (status, headers, body) = match reply {
        Reply::Redirect(to) => ("302 Found", format!("Location: {to}\r\n"), ""),
        Reply::NotFound => ("404 Not Found", String::new(), ""),
        Reply::BadRequest => (
            "400 Bad Request",
            "Content-Type: text/plain; charset=utf-8\r\n".to_string(),
            NOT_TAKEN,
        ),
    };
    let text = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // An answer that cannot be written is dropped with its connection.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(WRITE_LIMIT));
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.shutdown(Shutdown::Write);
}

/// How much is read from a connection at a time.
const CHUNK: usize = 1024;

struct Connection {
    stream: TcpStream,
    /// What has come in, up to the end of the head once it has.
    head: Zeroizing<Vec<u8>>,
    since: Instant,
}

enum Progress {
    Reading,
    Head,
    TooLong,
    /// Closed, failed, or out of time.
    Gone,
}

impl Connection {
    fn read(&mut self) -> Progress {
        let mut chunk = Zeroizing::new([0u8; CHUNK]);
        loop {
            match self.stream.read(&mut *chunk) {
                Ok(0) => return Progress::Gone,
                Ok(read) => {
                    self.head.extend_from_slice(&chunk[..read]);
                    let end = self.head.windows(4).position(|w| w == b"\r\n\r\n");
                    if end.unwrap_or(self.head.len()) > HEAD_LIMIT {
                        return Progress::TooLong;
                    }
                    if let Some(end) = end {
                        self.head.truncate(end);
                        return Progress::Head;
                    }
                    if self.head.len() > HEAD_LIMIT {
                        return Progress::TooLong;
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return if self.since.elapsed() > READ_LIMIT {
                        Progress::Gone
                    } else {
                        Progress::Reading
                    };
                }
                Err(_) => return Progress::Gone,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_takes_a_bounded_number_of_connections() {
        let mut loopback = Loopback::bind().unwrap();
        let address = (Ipv4Addr::LOCALHOST, loopback.port);
        let waiting: Vec<_> = (0..CONNECTIONS * 2 + 3)
            .map(|_| TcpStream::connect(address).unwrap())
            .collect();
        // Connected sockets reach the listener's queue a moment after
        // `connect` returns on some systems.
        thread::sleep(Duration::from_millis(200));

        assert_eq!(loopback.accept(), CONNECTIONS);
        assert_eq!(loopback.accept(), CONNECTIONS);
        assert_eq!(loopback.accept(), 3);
        assert_eq!(loopback.connections.len(), CONNECTIONS);
        drop(waiting);
    }

    /// A listener waiting on a thread of its own until `cancel` is set,
    /// and its port.
    fn waiting(cancel: &Cancel) -> (u16, thread::JoinHandle<()>) {
        let mut loopback = Loopback::bind().unwrap();
        let port = loopback.port;
        let cancel = cancel.clone();
        let waiting = thread::spawn(move || {
            let issuer = Url::parse("https://chord.elva.land/").unwrap();
            let expected = Expected {
                state: "state",
                issuer: issuer.as_str(),
                issuer_required: true,
                named: false,
            };
            let deadline = Instant::now() + Duration::from_secs(60);
            let ended = loopback.wait(&expected, &Pages::new(&issuer), deadline, &cancel);
            assert!(matches!(ended, Err(Error::Cancelled)));
        });
        (port, waiting)
    }

    /// Whether the listener has closed `stream`, waiting up to `within`. A
    /// read a signal interrupts, as a child process of another test ending
    /// can, is taken up again for the time left.
    fn closed_within(stream: &mut TcpStream, within: Duration) -> bool {
        let until = Instant::now() + within;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            stream.set_read_timeout(Some(left)).unwrap();
            match stream.read(&mut [0u8; 16]) {
                Ok(0) => return true,
                Ok(_) => return false,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    return !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                }
            }
        }
    }

    #[test]
    fn a_connection_that_sends_no_head_is_dropped_after_the_read_limit() {
        let cancel = Cancel::new();
        let (port, waiting) = waiting(&cancel);
        let started = Instant::now();
        let mut idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        idle.write_all(b"GET /callback?state=").unwrap();

        assert!(closed_within(
            &mut idle,
            READ_LIMIT + Duration::from_secs(5)
        ));
        let held = started.elapsed();
        assert!(held >= READ_LIMIT, "dropped after {held:?}");

        cancel.cancel();
        waiting.join().unwrap();
    }

    #[test]
    fn the_oldest_connection_gives_way_to_one_past_the_limit() {
        let cancel = Cancel::new();
        let (port, waiting) = waiting(&cancel);
        let address = (Ipv4Addr::LOCALHOST, port);
        let mut oldest = TcpStream::connect(address).unwrap();
        thread::sleep(Duration::from_millis(200));
        let mut newer: Vec<_> = (0..CONNECTIONS)
            .map(|_| TcpStream::connect(address).unwrap())
            .collect();

        assert!(closed_within(&mut oldest, Duration::from_secs(2)));
        let newest = newer.last_mut().unwrap();
        assert!(!closed_within(newest, Duration::from_millis(200)));

        cancel.cancel();
        waiting.join().unwrap();
    }

    #[test]
    fn a_flood_of_connections_does_not_hold_off_the_cancel() {
        let mut loopback = Loopback::bind().unwrap();
        let address = (Ipv4Addr::LOCALHOST, loopback.port);
        let flooding = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flooders: Vec<_> = (0..2)
            .map(|_| {
                let flooding = flooding.clone();
                thread::spawn(move || {
                    while flooding.load(std::sync::atomic::Ordering::SeqCst) {
                        let _ = TcpStream::connect(address);
                    }
                })
            })
            .collect();
        let issuer = Url::parse("https://chord.elva.land/").unwrap();
        let expected = Expected {
            state: "state",
            issuer: issuer.as_str(),
            issuer_required: true,
            named: false,
        };
        let cancel = Cancel::new();
        let canceller = {
            let cancel = cancel.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(100));
                cancel.cancel();
            })
        };

        let started = Instant::now();
        let ended = loopback.wait(
            &expected,
            &Pages::new(&issuer),
            Instant::now() + Duration::from_secs(60),
            &cancel,
        );

        flooding.store(false, std::sync::atomic::Ordering::SeqCst);
        canceller.join().unwrap();
        for flooder in flooders {
            flooder.join().unwrap();
        }
        assert!(matches!(ended, Err(Error::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
