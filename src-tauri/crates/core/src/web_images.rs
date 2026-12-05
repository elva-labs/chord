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

use std::time::Duration;

use base64::Engine;

use crate::show::{Media, MEDIA_CAP};

/// How long a fetch waits to connect.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a whole fetch may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// How many redirects are followed, as a browser would.
const REDIRECTS: u32 = 5;

/// Whether an address is one an image is fetched from.
fn on_the_web(address: &str) -> bool {
    let scheme = address.split(':').next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// The media type of an answer, when it says it is an image.
fn image_type(content_type: Option<&str>) -> Option<String> {
    let mime = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    (mime.starts_with("image/") && mime.len() > "image/".len()).then_some(mime)
}

/// Whether an address names this machine, which no proxy is asked for.
fn is_loopback(address: &str) -> bool {
    match url::Url::parse(address)
        .ok()
        .and_then(|url| url.host().map(|h| h.to_owned()))
    {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

fn agent(address: &str) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(FETCH_TIMEOUT))
        .max_redirects(REDIRECTS)
        .http_status_as_error(false)
        .tls_config(tls)
        .user_agent("Chord");
    // A proxy named in the environment is used, except for this machine.
    let config = if is_loopback(address) {
        config.proxy(None)
    } else {
        config
    };
    ureq::Agent::new_with_config(config.build())
}

/// The image at `address`, or why it was not fetched.
pub fn fetch(address: &str) -> Result<Media, String> {
    if !on_the_web(address) {
        return Err("is not an address on the web".to_string());
    }
    let response = agent(address)
        .get(address)
        .header("Accept", "image/*")
        .call()
        .map_err(|e| format!("could not be fetched: {e}"))?;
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
        assert_eq!(image_type(None), None);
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
