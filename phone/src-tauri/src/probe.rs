//! Probes for the checks that run the app on an emulator and a simulator,
//! in debug builds only. One wraps a key and finds it again after the app
//! restarts, and one makes a TLS connection checked against the trust
//! store. The probe's key is made for the probe and is no secret. Two are
//! for a simulator: one enters a pairing code, where nothing can type, and
//! one has the app open nothing, see [`CLOSED`].
//!
//! The release's check of the APK looks for [`CODE`] in the library, so a
//! release that held this module would not go out.

use std::fs;
use std::path::Path;

use serde::Serialize;
use zeroize::Zeroizing;

use crate::platform::{Platform, PlatformError, Wrapped};

/// What the key probe found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyProbe {
    /// There was no probe key: one was wrapped and kept.
    Made,
    /// The probe key kept before unwrapped to what it was.
    Kept,
    /// The probe key kept before did not unwrap, or not to what it was.
    Lost,
}

const WRAPPED: &str = "probe-wrapped";
const KEY: &str = "probe-key";

/// Finds the probe key kept in `folder`, or wraps and keeps a new one.
pub fn key(platform: &dyn Platform, folder: &Path) -> Result<KeyProbe, PlatformError> {
    let written = |error: std::io::Error| PlatformError::Refused(error.to_string());
    match (fs::read(folder.join(WRAPPED)), fs::read(folder.join(KEY))) {
        (Ok(wrapped), Ok(key)) => Ok(match platform.unwrap(&Wrapped(wrapped)) {
            Ok(unwrapped) if *unwrapped == key => KeyProbe::Kept,
            Ok(_) | Err(PlatformError::KeyGone) => KeyProbe::Lost,
            Err(error) => return Err(error),
        }),
        _ => {
            let mut key = Zeroizing::new(vec![0u8; 32]);
            getrandom::fill(&mut key)
                .map_err(|_| PlatformError::Refused("no random bytes".into()))?;
            let wrapped = platform.wrap(&key)?;
            fs::create_dir_all(folder).map_err(written)?;
            fs::write(folder.join(KEY), &*key).map_err(written)?;
            fs::write(folder.join(WRAPPED), &wrapped.0).map_err(written)?;
            Ok(KeyProbe::Made)
        }
    }
}

/// Names the pairing code to enter, in the environment the app is launched
/// with.
pub const CODE: &str = "CHORD_PROBE_CODE";

/// Set in the environment of an app that is to open nothing, as one iOS
/// starts while the iPhone is locked.
pub const CLOSED: &str = "CHORD_PROBE_CLOSED";

/// What the page runs to enter the code named by [`CODE`], or none when the
/// app was launched without one.
pub fn code_script(code: Option<String>) -> Option<String> {
    let code = serde_json::Value::from(code?);
    Some(format!("({})({code})", include_str!("probe_code.js")))
}

/// Makes a TLS 1.3 connection to `host` at `port`, checked against the
/// trust store, and answers whether it was verified or, if not, why.
#[cfg(target_os = "android")]
pub fn tls(host: &str, port: u16) -> Result<(), String> {
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::time::Duration;

    use rustls_platform_verifier::BuilderVerifierExt;

    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .and_then(|builder| builder.with_platform_verifier())
        .map_err(|error| error.to_string())?
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|error| error.to_string())?;
    let mut connection =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|error| error.to_string())?;
    let mut socket = TcpStream::connect((host, port)).map_err(|error| error.to_string())?;
    socket
        .set_read_timeout(Some(Duration::from_secs(20)))
        .map_err(|error| error.to_string())?;
    while connection.is_handshaking() {
        connection
            .complete_io(&mut socket)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::StandIn;
    use chord_link::scratch::Scratch;

    #[test]
    fn a_code_is_entered_only_when_the_launch_names_one() {
        assert_eq!(code_script(None), None);
        let script = code_script(Some("HX4F\"9KQ2".into())).unwrap();
        assert!(script.ends_with(r#")("HX4F\"9KQ2")"#), "{script}");
    }

    #[test]
    fn a_kept_key_is_found_again_and_a_forgotten_one_is_lost() {
        let scratch = Scratch::new("probe");
        let platform = StandIn::default();
        assert_eq!(key(&platform, scratch.path()), Ok(KeyProbe::Made));
        assert_eq!(key(&platform, scratch.path()), Ok(KeyProbe::Kept));
        platform.forget_keys();
        assert_eq!(key(&platform, scratch.path()), Ok(KeyProbe::Lost));
    }
}
