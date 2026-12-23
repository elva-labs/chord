//! Pictures in paged histories. Only the host resolves a session token to
//! a transcript. An id names one attachment and its exact contents.
use crate::{
    integrated::{Event, History, Image},
    Core,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, ImageDecoder, ImageReader};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::Cursor,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

const PART: usize = 32 * 1024;
const MAX_PIXELS: u64 = 24_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    id: String,
    width: u32,
    height: u32,
}

fn identity(at: &str, data: &str) -> String {
    let digest = Sha256::new()
        .chain_update(at)
        .chain_update([0])
        .chain_update(data)
        .finalize();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

impl Image {
    pub(crate) fn separate(&mut self, at: String) {
        let data = std::mem::take(&mut self.data);
        let (width, height) = dimensions(&data).unwrap_or_default();
        self.picture = Some(Picture {
            id: identity(&at, &data),
            width,
            height,
        });
        self.at = Some(at);
    }
}

// The decoder may inflate embedded profiles before reporting dimensions.
fn decoder(data: &str) -> Option<impl ImageDecoder + 'static> {
    let bytes = STANDARD.decode(data).ok()?;
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(4 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    reader.into_decoder().ok()
}

fn dimensions(data: &str) -> Option<(u32, u32)> {
    Some(decoder(data)?.dimensions())
}

fn thumbnail(data: &str) -> Option<String> {
    let mut decoder = decoder(data)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    for side in [320, 200, 128] {
        if picture.width().max(picture.height()) > side {
            picture = picture.thumbnail(side, side);
        }
        let mut bytes = vec![];
        JpegEncoder::new_with_quality(&mut bytes, 76)
            .encode_image(&picture.to_rgb8())
            .ok()?;
        let encoded = STANDARD.encode(bytes);
        if encoded.len() <= PART {
            return Some(encoded);
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    token: String,
    picture: String,
    full: bool,
    offset: usize,
}

#[derive(PartialEq, Eq)]
struct Source {
    connection: Option<crate::caller::By>,
    token: String,
    session: String,
    project: String,
    cwd: Option<String>,
    agent: String,
    account: Option<String>,
    picture: String,
}

struct Transfer {
    source: Source,
    image: Image,
    used: Instant,
}

/// A short-lived continuation avoids starting Codex or scanning Claude's
/// transcript for every part. The current held row must still match.
#[derive(Default)]
pub(crate) struct Transfers(Mutex<Vec<Transfer>>);

impl Transfers {
    pub(crate) fn read(&self, core: &Core, request: Request) -> Result<Value, String> {
        let Request {
            token,
            picture,
            full,
            offset,
        } = request;
        if picture.len() != 43
            || !offset.is_multiple_of(PART)
            || offset >= History::IMAGE_KEEP
            || (!full && offset != 0)
        {
            return Err("Invalid picture request.".into());
        }
        let Some(row) = core
            .sessions_held()
            .into_iter()
            .find(|row| row.token == token && !row.terminal)
        else {
            return Err("The conversation is unavailable.".into());
        };
        let Some(session) = row.conversation else {
            return Err("The conversation is unavailable.".into());
        };
        let source = Source {
            connection: crate::caller::current(),
            token,
            picture,
            session,
            project: row.project,
            cwd: row.cwd,
            agent: row.harness,
            account: row.harness_account,
        };
        if offset != 0 {
            let mut active = self.0.lock().unwrap();
            active.retain(|t| t.used.elapsed() < Duration::from_secs(30));
            if let Some(index) = active.iter().position(|t| t.source == source) {
                let t = &mut active[index];
                t.used = Instant::now();
                let answer = part(&t.image, offset)?;
                if offset + PART >= t.image.data.len() {
                    active.remove(index);
                }
                return Ok(answer);
            }
            return Err("The image transfer expired.".into());
        }
        let Some(image) = source.load(core)? else {
            return Ok(Value::Null);
        };
        if !full {
            return Ok(match thumbnail(&image.data) {
                Some(data) => json!({"mediaType":"image/jpeg","data":data,"total":data.len()}),
                None => return Err("Cannot decode this image.".into()),
            });
        }
        let answer = part(&image, 0)?;
        if image.data.len() > PART {
            let mut active = self.0.lock().unwrap();
            active.retain(|t| t.source != source && t.used.elapsed() < Duration::from_secs(30));
            if active.len() >= 4 {
                active.remove(0);
            }
            active.push(Transfer {
                source,
                image,
                used: Instant::now(),
            });
        }
        Ok(answer)
    }
}

impl Source {
    fn load(&self, core: &Core) -> Result<Option<Image>, String> {
        let config = self
            .account
            .as_deref()
            .map(|name| core.account_dir(name, &self.agent))
            .transpose()?
            .flatten();
        let project = Path::new(&self.project);
        let cwd = self.cwd.as_deref().map(Path::new);
        let history = core
            .integrated_history_apart(&self.agent, project, cwd, &self.session, config.as_deref())?
            .ok_or("The history is unavailable.")?;
        let Some((picture, reference)) = history.items.iter().find_map(|said| {
            let Event::Message { images, .. } = &said.event else {
                return None;
            };
            images.iter().find_map(|image| {
                let picture = image.picture.as_ref()?;
                (picture.id == self.picture).then_some((picture, &image.at))
            })
        }) else {
            return Ok(None);
        };
        let pixels = u64::from(picture.width) * u64::from(picture.height);
        if pixels == 0 || pixels > MAX_PIXELS {
            return Err("Unsupported picture dimensions.".into());
        }
        let reference = reference.as_ref().ok_or("Missing picture reference.")?;
        let Some(image) = core
            .history_images(
                &self.agent,
                project,
                cwd,
                &self.session,
                config.as_deref(),
                std::slice::from_ref(reference),
            )?
            .pop()
            .flatten()
        else {
            return Ok(None);
        };
        if identity(reference, &image.data) != self.picture {
            return Ok(None);
        }
        if !matches!(
            image.media_type.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        ) {
            return Err("Unsupported picture type.".into());
        }
        Ok(Some(image))
    }
}

fn part(image: &Image, offset: usize) -> Result<Value, String> {
    let total = image.data.len();
    let data = image
        .data
        .get(offset..total.min(offset + PART))
        .filter(|s| !s.is_empty())
        .ok_or("Invalid image offset.")?;
    Ok(json!({"mediaType":image.media_type, "data":data, "total":total}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};

    #[test]
    fn picture_headers_do_not_expand_large_colour_profiles() {
        let mut bytes = vec![];
        let mut png = PngEncoder::new(&mut bytes);
        png.set_icc_profile(vec![1; 5 * 1024 * 1024]).unwrap();
        png.write_image(&[1, 2, 3], 1, 1, ExtendedColorType::Rgb8)
            .unwrap();
        let data = STANDARD.encode(bytes);
        assert!(decoder(&data)
            .and_then(|mut d| d.icc_profile().ok().flatten())
            .is_none());
    }
}
