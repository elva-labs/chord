//! A fixed outer document gives the sandbox its own response policy.
//! The protocol never receives or stores presentation data.
use tauri::http::{Method, Request, Response};

const POLICY: &str = include_str!("page-policy.txt");
const SHELL: &[u8] = include_bytes!("page-shell.html");

pub fn shell(request: Request<Vec<u8>>) -> Response<&'static [u8]> {
    let uri = request.uri();
    let allowed = request.method() == Method::GET
        && uri.authority().is_some_and(|host| host == "localhost")
        && uri.path() == "/frame"
        && uri.query().is_none();
    Response::builder()
        .status(if allowed { 200 } else { 404 })
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Content-Security-Policy", POLICY.trim())
        .header("X-DNS-Prefetch-Control", "off")
        .header("Referrer-Policy", "no-referrer")
        .header("Cache-Control", "no-store")
        .header("Permissions-Policy", "camera=(), microphone=(), geolocation=(), clipboard-read=(), clipboard-write=(), accelerometer=(), gyroscope=(), magnetometer=(), payment=(), usb=()")
        .body(if allowed { SHELL } else { &[] })
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_fixed_frame_is_served() {
        for (method, path, status) in [
            ("GET", "localhost/frame", 200),
            ("POST", "localhost/frame", 404),
            ("GET", "other/frame", 404),
            ("GET", "localhost/frame?file=x", 404),
            ("GET", "localhost/elsewhere", 404),
        ] {
            let response = shell(
                Request::builder()
                    .method(method)
                    .uri(format!("chordpage://{path}"))
                    .body(vec![])
                    .unwrap(),
            );
            assert_eq!(response.status(), status);
            assert_eq!(response.body().is_empty(), status != 200);
            assert_eq!(response.headers()["Cache-Control"], "no-store");
            assert_eq!(response.headers()["Referrer-Policy"], "no-referrer");
            assert_eq!(response.headers()["X-DNS-Prefetch-Control"], "off");
            let permissions = response.headers()["Permissions-Policy"].to_str().unwrap();
            for permission in [
                "camera",
                "microphone",
                "geolocation",
                "clipboard-read",
                "clipboard-write",
                "accelerometer",
                "gyroscope",
                "magnetometer",
                "payment",
                "usb",
            ] {
                assert!(permissions
                    .split(", ")
                    .any(|rule| rule == format!("{permission}=()")));
            }
            let policy = response.headers()["Content-Security-Policy"]
                .to_str()
                .unwrap();
            for expected in [
                "script-src 'unsafe-inline' 'unsafe-eval'",
                "style-src 'unsafe-inline'",
                "img-src data: blob:",
                "font-src data: blob:",
                "media-src data: blob:",
                "webrtc 'block'",
            ] {
                assert!(policy.split("; ").any(|rule| rule == expected));
            }
            for name in [
                "default-src",
                "connect-src",
                "frame-src",
                "worker-src",
                "child-src",
                "object-src",
                "form-action",
                "base-uri",
            ] {
                assert!(policy
                    .split("; ")
                    .any(|rule| rule == format!("{name} 'none'")));
            }
        }
    }
}
