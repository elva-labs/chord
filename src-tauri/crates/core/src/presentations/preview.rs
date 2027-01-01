use super::{BUSY, INVALID, PART};
use crate::history_picture::{bounded_thumbnail, presented_preview, thumbnail, UNSHOWABLE};
use base64::{engine::general_purpose::STANDARD, Engine};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn make(mime: &'static str, data: Vec<u8>) -> Result<(&'static str, Vec<u8>), String> {
    if mime == "text/html" {
        let bytes = if data.len() <= PART {
            data
        } else {
            presented_preview(move || Some(page(&String::from_utf8_lossy(&data)))).ok_or(BUSY)?
        };
        return Ok((mime, bytes));
    }
    if !mime.starts_with("image/") {
        return Err(INVALID.into());
    }
    let jpeg = presented_preview(move || thumbnail(&STANDARD.encode(data))).ok_or(UNSHOWABLE)?;
    Ok(("image/jpeg", STANDARD.decode(jpeg).map_err(|_| INVALID)?))
}

/// The most `sized` adds to a picture.
const FRAME: usize = 384;

/// A page can leave a picture at its own size, so the small one states the
/// size of the whole and the page is laid out the same around it. Escaped,
/// it fits inside either quote and a stylesheet's `url()`.
fn sized(jpeg: &str, width: u32, height: u32) -> String {
    format!(
        "data:image/svg+xml,%3Csvg%20xmlns=%22http://www.w3.org/2000/svg%22%20width=%22{width}%22%20height=%22{height}%22%20viewBox=%220%200%20{width}%20{height}%22%20preserveAspectRatio=%22none%22%3E%3Cimage%20width=%22{width}%22%20height=%22{height}%22%20preserveAspectRatio=%22none%22%20href=%22data:image/jpeg;base64,{jpeg}%22/%3E%3C/svg%3E"
    )
}

// Work on embedded data only. The phone applies the same page sandbox
// to this prefix as to a complete document.
fn page(source: &str) -> Vec<u8> {
    static DATA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)data:([^,\s"'()<>]{0,128}),[^\s"'()<>]*"#).unwrap());
    let mut html = String::with_capacity(PART);
    let mut start = 0;
    let mut attempts = 0;
    for captures in DATA.captures_iter(source) {
        let uri = captures.get(0).unwrap();
        if uri.start() - start >= PART - html.len() {
            break;
        }
        html.push_str(&source[start..uri.start()]);
        start = uri.end();
        let kind = captures[1].to_ascii_lowercase();
        // Never cut through an image. Keep space for the end of its tag.
        let room = (PART - html.len()).saturating_sub(128);
        if uri.len() <= room
            && (uri.len() <= 2048 || (kind.starts_with("image/") && uri.len() <= 8192))
        {
            html.push_str(uri.as_str());
        } else if kind.starts_with("image/")
            && kind.ends_with(";base64")
            && attempts < 4
            && room > 2048
        {
            attempts += 1;
            let (_, encoded) = uri.as_str().split_once(',').unwrap();
            let limit = (room - FRAME).min(12 * 1024);
            if let Some((jpeg, (width, height))) = bounded_thumbnail(encoded, limit) {
                html.push_str(&sized(&jpeg, width, height));
            }
        }
    }
    let rest = &source[start..];
    html.push_str(&rest[..rest.floor_char_boundary(PART - html.len())]);
    html.into_bytes()
}

#[test]
fn a_small_picture_keeps_the_size_of_the_whole_within_its_allowance() {
    let most = sized("", u32::MAX, u32::MAX);
    assert!(most.len() <= FRAME, "{}", most.len());
    assert!(!most.contains(['"', '\'', '(', ')', '<', '>', ' ']));
}

#[test]
fn preview_stops_at_a_character_boundary_and_skips_partial_images() {
    let source = format!(
        "{}<img src=\"data:image/png;base64,{}\">{}",
        "x".repeat(PART - 100),
        "A".repeat(200),
        "🚢".repeat(100)
    );
    let bytes = page(&source);
    assert!((PART - 3..=PART).contains(&bytes.len()));
    assert!(String::from_utf8(bytes)
        .unwrap()
        .contains(r#"<img src="">"#));
}
