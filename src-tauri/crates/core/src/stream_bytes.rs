//! Bounded compression for encrypted transcript streams.
use std::io::{self, Read, Write};

pub(crate) fn compress(reader: &mut impl Read, length: u64) -> io::Result<Vec<u8>> {
    let mut encoder = zstd::stream::write::Encoder::new(
        Vec::new(),
        crate::account_crypto::envelope::SEGMENT_ZSTD_LEVEL,
    )?;
    let copied = io::copy(&mut reader.take(length), &mut encoder)?;
    if copied != length {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "stream changed while reading",
        ));
    }
    encoder.flush()?;
    encoder.finish()
}
