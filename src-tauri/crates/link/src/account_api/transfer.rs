//! Putting a segment or an asset to the presigned address the API handed
//! out, and fetching one back. These calls go to the storage, not the API:
//! they carry no token and no `Chord-Version`, are made once, and keep the
//! address out of every error, since until it expires it is a credential.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use url::{Host, Url};
use zeroize::Zeroizing;

use super::{ApiClient, Error, CALL_TIMEOUT, TRANSFER_LIMIT};
use crate::account_crypto::wire::{Download, Upload};
use crate::account_signin::http::{Method, Request};

/// How much a transfer is given beyond [`CALL_TIMEOUT`]: a second for each
/// this many bytes, which is a link of about a megabit.
pub const TRANSFER_RATE: u64 = 128 * 1024;
/// The same for a part of a message, which a phone may have to send over a
/// poor mobile link.
pub const PART_RATE: u64 = 8 * 1024;
/// The most of the storage's answer to an upload that is read.
const UPLOAD_ANSWER_LIMIT: u64 = 64 * 1024;

/// The text of every failure to reach the storage, which says nothing of
/// the address.
const UNREACHABLE: &str = "the storage could not be reached";

impl ApiClient<'_> {
    /// Puts `bytes` to the address [`ApiClient::begin_segment`] or
    /// [`ApiClient::begin_asset`] handed out, with the headers it named. The
    /// upload is used once: after a failure, begin it again for a new
    /// address. The length must be the one the upload was begun with.
    pub fn upload(&self, upload: Upload, bytes: &[u8]) -> Result<(), Error> {
        self.check_address(&upload.url)?;
        if upload.expires <= now() {
            return Err(Error::Expired);
        }
        self.put(upload, bytes, TRANSFER_RATE)
    }

    /// Puts a sealed part of a message to the address its deposit was
    /// answered with. When the address stops working is the storage's to
    /// say, since the clock of the device that sends it may be off.
    pub fn upload_part(&self, upload: Upload, bytes: &[u8]) -> Result<(), Error> {
        self.put(upload, bytes, PART_RATE)
    }

    fn put(&self, upload: Upload, bytes: &[u8], rate: u64) -> Result<(), Error> {
        self.check_address(&upload.url)?;
        if bytes.len() as u64 > TRANSFER_LIMIT {
            return Err(Error::NotSent("bytes over the largest object"));
        }
        let mut headers = Vec::with_capacity(upload.headers.len());
        for (name, value) in upload.headers {
            match name.to_ascii_lowercase().as_str() {
                // The HTTP crate writes these from the address and the body.
                "host" => {}
                "content-length" => {
                    if value.trim().parse::<u64>().ok() != Some(bytes.len() as u64) {
                        return Err(Error::NotSent(
                            "bytes of another length than the upload was begun with",
                        ));
                    }
                }
                _ => headers.push((name, Zeroizing::new(value))),
            }
        }
        let request = Request {
            method: Method::Put,
            url: upload.url,
            headers,
            body: Some(Zeroizing::new(bytes.to_vec())),
            limit: UPLOAD_ANSWER_LIMIT,
            timeout: transfer_timeout(bytes.len() as u64, rate),
        };
        let answer = self.http.send(&request);
        drop(Zeroizing::new(request.url));
        let response = answer.map_err(|_| Error::Unreachable(UNREACHABLE.into()))?;
        match response.status {
            200..=299 => Ok(()),
            status => Err(Error::Storage(status)),
        }
    }

    /// Fetches the bytes at the address [`ApiClient::segment`] or [`ApiClient::asset`]
    /// handed out, which are `size` bytes, as the transcript or the asset
    /// list says. More is not read; fewer is [`Error::Invalid`]. The bytes
    /// are an envelope, checked and opened by the caller.
    pub fn download(&self, download: Download, size: u64) -> Result<Vec<u8>, Error> {
        self.check_address(&download.url)?;
        if download.expires <= now() {
            return Err(Error::Expired);
        }
        self.get(download, size, TRANSFER_RATE)
    }

    /// Fetches a sealed part of a message from the address
    /// [`ApiClient::message_part`] handed out, which works for two minutes
    /// by the storage's clock.
    pub fn download_part(&self, download: Download, size: u64) -> Result<Vec<u8>, Error> {
        self.get(download, size, PART_RATE)
    }

    fn get(&self, download: Download, size: u64, rate: u64) -> Result<Vec<u8>, Error> {
        self.check_address(&download.url)?;
        if size > TRANSFER_LIMIT {
            return Err(Error::Invalid("a download listed over the largest object"));
        }
        let request = Request {
            method: Method::Get,
            url: download.url,
            headers: Vec::new(),
            body: None,
            limit: size,
            timeout: transfer_timeout(size, rate),
        };
        let answer = self.http.send(&request);
        drop(Zeroizing::new(request.url));
        let mut response = answer.map_err(|_| Error::Unreachable(UNREACHABLE.into()))?;
        if !(200..300).contains(&response.status) {
            return Err(Error::Storage(response.status));
        }
        if response.body.len() as u64 != size {
            return Err(Error::Invalid("a download of another size than listed"));
        }
        Ok(std::mem::take(&mut *response.body))
    }

    /// A presigned address is https. It is plain http on a loopback address
    /// only when the API itself is a plain http origin, which the API's own
    /// address allows on loopback only. The address itself is never repeated.
    fn check_address(&self, address: &str) -> Result<(), Error> {
        let refused = || Error::Address("a transfer's address is not https".into());
        let url = Url::parse(address).map_err(|_| refused())?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(refused());
        }
        let local_api = self.base.starts_with("http://");
        match (url.scheme(), url.host()) {
            ("https", Some(_)) => Ok(()),
            ("http", Some(Host::Ipv4(ip))) if local_api && ip.is_loopback() => Ok(()),
            ("http", Some(Host::Ipv6(ip))) if local_api && ip.is_loopback() => Ok(()),
            _ => Err(refused()),
        }
    }
}

fn transfer_timeout(bytes: u64, rate: u64) -> Duration {
    CALL_TIMEOUT + Duration::from_secs(bytes / rate)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}
