//! What Settings last showed: the account's profile and devices, with the
//! profile picture's own bytes, so that they show without a connection.

use base64::{engine::general_purpose::STANDARD, Engine};
use chord_link::account_signin::http::{Http, Method, Request};
use serde_json::Value;
use std::time::Duration;
use zeroize::Zeroizing;

/// The one web host pictures come from.
const AVATARS: &str = "https://avatars.githubusercontent.com/";
/// The most of a picture that is kept.
const PICTURE_LIMIT: usize = 256 * 1024;
const PICTURE_TIMEOUT: Duration = Duration::from_secs(8);

/// `fresh` as the account told it, made into what is shown and kept. Its
/// picture's address is replaced by the picture itself as a data URL. A
/// picture that cannot be fetched keeps the one `kept` has of the same
/// address. Notification choices that could not be read keep the kept ones.
pub fn merged(http: &dyn Http, mut fresh: Value, kept: Option<Value>) -> Value {
    let kept = kept.unwrap_or_default();
    let address = fresh["picture"].as_str().map(str::to_owned);
    let picture = address.as_deref().and_then(|address| {
        picture(http, address).or_else(|| {
            (kept["pictureFrom"].as_str() == Some(address))
                .then(|| kept["picture"].as_str().map(str::to_owned))
                .flatten()
        })
    });
    fresh["picture"] = picture.map_or(Value::Null, Value::String);
    fresh["pictureFrom"] = address
        .filter(|address| address.starts_with(AVATARS))
        .map_or(Value::Null, Value::String);
    if fresh.get("notifications").is_none() {
        if let Some(choices) = kept.get("notifications") {
            fresh["notifications"] = choices.clone();
        }
    }
    fresh
}

/// The picture at `address` as a data URL: a raster data URL as it is, or
/// one of GitHub's avatars fetched at the size the screens draw.
fn picture(http: &dyn Http, address: &str) -> Option<String> {
    if address.starts_with("data:") {
        let raster = ["png", "jpeg", "webp", "gif"]
            .iter()
            .any(|kind| address.starts_with(&format!("data:image/{kind};base64,")));
        return (raster && address.len() <= PICTURE_LIMIT).then(|| address.to_owned());
    }
    if !address.starts_with(AVATARS) {
        return None;
    }
    let joined = if address.contains('?') { '&' } else { '?' };
    let answer = http
        .send(&Request {
            method: Method::Get,
            url: format!("{address}{joined}s=128"),
            headers: vec![("Accept".into(), Zeroizing::new("image/*".into()))],
            body: None,
            limit: PICTURE_LIMIT as u64,
            timeout: PICTURE_TIMEOUT,
        })
        .ok()
        .filter(|answer| answer.status == 200 && answer.body.len() <= PICTURE_LIMIT)?;
    let kind = match answer.body.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        _ => return None,
    };
    Some(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(answer.body.as_slice())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_link::account_signin::http::{Failure, Response};
    use serde_json::json;
    use std::sync::Mutex;

    struct Answers(Option<(u16, Vec<u8>)>, Mutex<Vec<String>>);
    impl Http for Answers {
        fn send(&self, request: &Request) -> Result<Response, Failure> {
            self.1.lock().unwrap().push(request.url.clone());
            match &self.0 {
                Some((status, body)) => Ok(Response {
                    status: *status,
                    body: Zeroizing::new(body.clone()),
                }),
                None => Err(Failure("offline".into())),
            }
        }
    }
    fn answering(answer: Option<(u16, &[u8])>) -> Answers {
        Answers(answer.map(|(s, b)| (s, b.to_vec())), Mutex::default())
    }
    const URL: &str = "https://avatars.githubusercontent.com/u/1?v=4";
    const PNG: &[u8] = b"\x89PNG\r\n";

    #[test]
    fn a_github_avatar_is_kept_as_its_bytes() {
        let http = answering(Some((200, PNG)));
        let shown = merged(&http, json!({"picture": URL}), None);
        assert_eq!(shown["picture"], "data:image/png;base64,iVBORw0K");
        assert_eq!(shown["pictureFrom"], URL);
        assert_eq!(*http.1.lock().unwrap(), [format!("{URL}&s=128")]);
    }

    #[test]
    fn a_picture_that_cannot_be_fetched_keeps_the_one_of_the_same_address() {
        let kept = json!({"picture": "data:image/png;base64,AAAA", "pictureFrom": URL});
        let http = answering(None);
        let same = merged(&http, json!({"picture": URL}), Some(kept.clone()));
        assert_eq!(same["picture"], "data:image/png;base64,AAAA");
        let other = json!({"picture": format!("{AVATARS}u/2")});
        assert_eq!(
            merged(&http, other, Some(kept.clone()))["picture"],
            Value::Null
        );
        let none = merged(&http, json!({"picture": null}), Some(kept));
        assert_eq!(none["picture"], Value::Null);
    }

    #[test]
    fn other_addresses_and_other_bytes_are_refused() {
        let http = answering(Some((200, b"<svg/>")));
        for address in [
            "https://avatars.githubusercontent.com.example/a",
            "https://user@avatars.githubusercontent.com/a",
            "http://avatars.githubusercontent.com/a",
            "data:image/svg+xml;base64,AAAA",
        ] {
            assert_eq!(
                merged(&http, json!({"picture": address}), None)["picture"],
                Value::Null
            );
        }
        assert!(http.1.lock().unwrap().is_empty());
        assert_eq!(
            merged(&http, json!({"picture": URL}), None)["picture"],
            Value::Null
        );
        let big = vec![0x89; PICTURE_LIMIT + 1];
        let http = answering(Some((200, &big)));
        assert_eq!(
            merged(&http, json!({"picture": URL}), None)["picture"],
            Value::Null
        );
    }

    #[test]
    fn unread_notification_choices_keep_the_kept_ones() {
        let kept = json!({"notifications": {"choices": 1}});
        let http = answering(None);
        let unread = merged(&http, json!({}), Some(kept.clone()));
        assert_eq!(unread["notifications"], kept["notifications"]);
        let gone = merged(&http, json!({"notifications": null}), Some(kept));
        assert_eq!(gone["notifications"], Value::Null);
        assert!(merged(&http, json!({}), None)
            .get("notifications")
            .is_none());
    }
}
