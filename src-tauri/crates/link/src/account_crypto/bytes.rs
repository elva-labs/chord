//! The byte strings that are signed, hashed or authenticated: `lp(x)` is a
//! 4-byte big-endian length and then the bytes, and integers are big-endian.

#[derive(Default)]
pub(crate) struct ByteString(Vec<u8>);

impl ByteString {
    pub(crate) fn lp(mut self, bytes: &[u8]) -> Self {
        let len = u32::try_from(bytes.len()).expect("a field fits in a u32 length");
        self.0.extend_from_slice(&len.to_be_bytes());
        self.0.extend_from_slice(bytes);
        self
    }

    pub(crate) fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    pub(crate) fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    pub(crate) fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub(crate) fn u64(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.0
    }
}
