//! Images from the web that a drawn Markdown document names, fetched for
//! the window once the user loads them.
//!
//! The window's policy lets it load no image from the web itself, so an
//! address a document carries never reaches the network unless the user
//! asked for it. Once they have, the image is fetched here and handed to
//! the window as bytes, which it draws from a `data:` address. Only an
//! address on `http` or `https` is fetched, only an answer that says it is
//! an image is taken, and no more of it is read than the viewer shows of a
//! file.
//!
//! Where an image may come from is judged by the address each step of the
//! fetch connects to, as resolved for that step. A link-local address, a
//! cloud's metadata service and any other address that routes nowhere are
//! never fetched. This machine and its private networks are fetched when
//! the address the user loaded names them, as a dev server's screenshot
//! does, but a redirect from a host on the internet into them is refused.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::show::{Media, MEDIA_CAP};

/// How long a fetch waits to connect.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a whole fetch may take, its redirects included.
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// How many redirects are followed, as a browser would.
const REDIRECTS: u32 = 5;

/// Where an address is, as far as fetching from it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    /// On the internet.
    Public,
    /// This machine or a private network it is on.
    Local,
    /// Link-local, a metadata service, or nowhere a fetch should go.
    Never,
}

fn reach_v4(ip: Ipv4Addr) -> Reach {
    let [a, b, c, _] = ip.octets();
    // Alibaba Cloud's metadata service sits in the carrier-grade range.
    if ip == Ipv4Addr::new(100, 100, 100, 200)
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b & 0xfe) == 18)
    {
        Reach::Never
    } else if ip.is_loopback() || ip.is_private() || (a == 100 && (b & 0xc0) == 64) {
        Reach::Local
    } else {
        Reach::Public
    }
}

fn reach(ip: IpAddr) -> Reach {
    match ip {
        IpAddr::V4(ip) => reach_v4(ip),
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return reach_v4(v4);
            }
            let first = ip.segments()[0];
            // AWS's metadata service over IPv6 sits among the unique local
            // addresses.
            if ip == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254)
                || ip.is_unspecified()
                || ip.is_multicast()
                || (first & 0xffc0) == 0xfe80
            {
                Reach::Never
            } else if ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfec0 {
                Reach::Local
            } else {
                Reach::Public
            }
        }
    }
}

/// Why an address is not fetched from, for the step it was reached at.
fn refusal(found: Reach, local: bool) -> Option<&'static str> {
    match found {
        Reach::Never => Some("is at an address images are never fetched from"),
        Reach::Local if !local => {
            Some("was redirected from the internet to this machine or its network")
        }
        _ => None,
    }
}

/// Resolves one step's host, and refuses it when it resolves to an address
/// the step may not reach. The addresses it hands back are the ones
/// connected to, so the host cannot answer differently between the check
/// and the fetch. Under a proxy the host is resolved by the proxy and this
/// is not asked; `fetch` then checks the host as this machine resolves it.
#[derive(Debug)]
struct Checked {
    /// Whether this step may reach this machine and its networks.
    local: bool,
    /// The farthest the step's addresses reached, and why it was refused.
    found: Arc<Mutex<(Option<Reach>, Option<&'static str>)>>,
}

impl Resolver for Checked {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        let farthest = addresses.iter().map(|at| reach(at.ip())).max();
        let why = farthest.and_then(|found| refusal(found, self.local));
        *self.found.lock().expect("resolver lock") = (farthest, why);
        match why {
            Some(why) => Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                why,
            ))),
            None => Ok(addresses),
        }
    }
}

/// Whether an address is one an image is fetched from.
fn on_the_web(address: &str) -> bool {
    let scheme = address.split(':').next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// The media type of an answer, when it says it is an image.
fn image_type(content_type: Option<&str>) -> Option<String> {
    let mime = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    let subtype = mime.strip_prefix("image/")?;
    let token = !subtype.is_empty()
        && subtype
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
    token.then_some(mime)
}

/// Whether an address names this machine, which no proxy is asked for.
fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// How far a host reaches as this machine resolves it, when it does.
fn resolved_reach(url: &url::Url) -> Option<Reach> {
    let host = url
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let port = url.port_or_known_default()?;
    (host, port)
        .to_socket_addrs()
        .ok()?
        .map(|at| reach(at.ip()))
        .max()
}

fn agent(url: &url::Url, resolver: Checked, timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(tls)
        .user_agent("Chord");
    // A proxy named in the environment is used, except for this machine.
    let config = if is_loopback(url) {
        config.proxy(None)
    } else {
        config
    };
    ureq::Agent::with_parts(config.build(), DefaultConnector::new(), resolver)
}

/// One step of a fetch: the answer from `url`, which may reach this
/// machine and its networks when `local` is set, and how far it reached.
fn step(
    url: &url::Url,
    local: bool,
    timeout: Duration,
) -> Result<(ureq::http::Response<ureq::Body>, Reach), String> {
    // Through a proxy the resolver is never asked, so the host is checked
    // as this machine resolves it; one it cannot resolve is left to the
    // proxy.
    let ahead = resolved_reach(url);
    if let Some(why) = ahead.and_then(|found| refusal(found, local)) {
        return Err(why.to_string());
    }
    let found = Arc::new(Mutex::new((None, None)));
    let checked = Checked {
        local,
        found: Arc::clone(&found),
    };
    let answer = agent(url, checked, timeout)
        .get(url.as_str())
        .header("Accept", "image/*")
        .call();
    let (reached, why) = *found.lock().expect("resolver lock");
    if let Some(why) = why {
        return Err(why.to_string());
    }
    let answer = answer.map_err(|e| format!("could not be fetched: {e}"))?;
    Ok((answer, reached.or(ahead).unwrap_or(Reach::Public)))
}

/// The image at `address`, or why it was not fetched.
pub fn fetch(address: &str) -> Result<Media, String> {
    if !on_the_web(address) {
        return Err("is not an address on the web".to_string());
    }
    let mut url = url::Url::parse(address).map_err(|_| "is not an address on the web")?;
    let started = std::time::Instant::now();
    // The address loaded may name this machine or its networks; once a step
    // has reached the internet, no later one may.
    let mut local = true;
    let mut redirects = 0;
    let response = loop {
        let left = FETCH_TIMEOUT
            .checked_sub(started.elapsed())
            .ok_or("could not be fetched: it took too long")?;
        let (response, reached) = step(&url, local, left)?;
        local &= reached != Reach::Public;
        let status = response.status().as_u16();
        if !(300..400).contains(&status) || status == 304 {
            break response;
        }
        let Some(location) = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
        else {
            break response;
        };
        redirects += 1;
        if redirects > REDIRECTS {
            return Err(format!(
                "could not be fetched: more than {REDIRECTS} redirects"
            ));
        }
        url = url
            .join(location)
            .ok()
            .filter(|next| on_the_web(next.as_str()))
            .ok_or("could not be fetched: it was redirected off the web")?;
    };
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!(
            "could not be fetched: the server answered {status}"
        ));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok());
    let mime = image_type(content_type).ok_or_else(|| "is not an image".to_string())?;
    let bytes = response
        .into_body()
        .with_config()
        .limit(MEDIA_CAP)
        .read_to_vec()
        .map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => format!(
                "is more than the {} MB shown here",
                MEDIA_CAP / (1024 * 1024)
            ),
            e => format!("could not be fetched: {e}"),
        })?;
    Ok(Media {
        mime,
        size: bytes.len() as u64,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A server on this machine that answers one request with `answer`.
    fn serve(answer: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/i.png", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(&answer);
        });
        address
    }

    fn answer(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut answer = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend_from_slice(body);
        answer
    }

    #[test]
    fn fetches_only_from_the_web() {
        assert!(on_the_web("https://a.example/i.png"));
        assert!(on_the_web("HTTP://a.example/i.png"));
        assert!(!on_the_web("file:///etc/passwd"));
        assert!(!on_the_web("chord-page://localhost/x"));
        assert!(!on_the_web("/etc/passwd"));
        assert_eq!(
            fetch("file:///etc/passwd").unwrap_err(),
            "is not an address on the web"
        );
    }

    #[test]
    fn takes_only_an_answer_that_says_it_is_an_image() {
        assert_eq!(
            image_type(Some("image/PNG; charset=x")).as_deref(),
            Some("image/png")
        );
        assert_eq!(
            image_type(Some("image/svg+xml")).as_deref(),
            Some("image/svg+xml")
        );
        assert_eq!(image_type(Some("text/html")), None);
        assert_eq!(image_type(Some("image/")), None);
        assert_eq!(image_type(Some("image/png x")), None);
        assert_eq!(image_type(Some("image/\"png")), None);
        assert_eq!(image_type(None), None);
    }

    #[test]
    fn knows_where_an_address_is() {
        let at = |text: &str| reach(text.parse().unwrap());
        for public in ["93.184.216.34", "2606:2800:220:1::1", "100.63.0.1"] {
            assert_eq!(at(public), Reach::Public, "{public}");
        }
        for local in [
            "127.0.0.1",
            "::1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.20",
            "100.64.0.1",
            "fd12::1",
            "::ffff:192.168.1.20",
        ] {
            assert_eq!(at(local), Reach::Local, "{local}");
        }
        for never in [
            "169.254.169.254",
            "169.254.1.1",
            "fe80::1",
            "fd00:ec2::254",
            "100.100.100.200",
            "0.0.0.0",
            "::",
            "255.255.255.255",
            "224.0.0.1",
            "ff02::1",
            "240.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            assert_eq!(at(never), Reach::Never, "{never}");
        }
    }

    #[test]
    fn never_fetches_from_a_link_local_or_metadata_address() {
        assert_eq!(
            fetch("http://169.254.169.254/latest/meta-data").unwrap_err(),
            "is at an address images are never fetched from"
        );
        assert_eq!(
            fetch("http://[fe80::1]/i.png").unwrap_err(),
            "is at an address images are never fetched from"
        );
    }

    #[test]
    fn follows_a_redirect_on_this_machine_but_not_into_it_from_the_internet() {
        let image = serve(answer("200 OK", "image/png", b"\x89PNG"));
        let redirect = format!(
            "HTTP/1.1 302 Found\r\nLocation: {image}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let fetched = fetch(&serve(redirect.into_bytes())).unwrap();
        assert_eq!(fetched.mime, "image/png");

        // A step after one that reached the internet may not reach here.
        let here = url::Url::parse(&serve(answer("200 OK", "image/png", b"x"))).unwrap();
        assert_eq!(
            step(&here, false, FETCH_TIMEOUT).unwrap_err(),
            "was redirected from the internet to this machine or its network"
        );
    }

    #[test]
    fn hands_back_an_image_and_refuses_what_is_not_one() {
        let image = fetch(&serve(answer("200 OK", "image/png", b"\x89PNG"))).unwrap();
        assert_eq!(image.mime, "image/png");
        assert_eq!(image.size, 4);
        assert_eq!(image.data, "iVBORw==");

        let page = fetch(&serve(answer("200 OK", "text/html", b"<p>hi</p>")));
        assert_eq!(page.unwrap_err(), "is not an image");

        let gone = fetch(&serve(answer("404 Not Found", "image/png", b"")));
        assert_eq!(
            gone.unwrap_err(),
            "could not be fetched: the server answered 404"
        );
    }
}
