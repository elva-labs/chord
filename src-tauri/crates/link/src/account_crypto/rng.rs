//! Where random values come from. Public functions draw from the operating
//! system's generator; the `*_with` variants inside the module take any
//! cryptographic generator, which is how the tests pin their vectors.

use rand_core::{CryptoRng, UnwrapErr};

/// The operating system's generator. A failure to draw from it panics, as
/// nothing can be sealed without it.
pub(crate) fn os() -> UnwrapErr<getrandom::SysRng> {
    UnwrapErr(getrandom::SysRng)
}

pub(crate) fn bytes<const N: usize>(rng: &mut impl CryptoRng) -> [u8; N] {
    let mut out = [0u8; N];
    rng.fill_bytes(&mut out);
    out
}

/// A generator lent to `spake2` 0.4, which takes the rand_core 0.6 traits.
pub(crate) struct Rng06<'a, R: CryptoRng>(pub(crate) &'a mut R);

impl<R: CryptoRng> rand_core_06::RngCore for Rng06<'_, R> {
    fn next_u32(&mut self) -> u32 {
        self.0.next_u32()
    }

    fn next_u64(&mut self) -> u64 {
        self.0.next_u64()
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.fill_bytes(dest);
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core_06::Error> {
        self.0.fill_bytes(dest);
        Ok(())
    }
}

impl<R: CryptoRng> rand_core_06::CryptoRng for Rng06<'_, R> {}

/// A generator that hands out the bytes it is given, in order, and panics
/// once they run out, so every random value a vector uses is written down.
#[cfg(test)]
pub(crate) struct Fixed {
    queue: std::collections::VecDeque<u8>,
}

#[cfg(test)]
impl Fixed {
    pub(crate) fn new(bytes: &[u8]) -> Self {
        Fixed {
            queue: bytes.iter().copied().collect(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    fn next_byte(&mut self) -> u8 {
        self.queue
            .pop_front()
            .expect("the vector supplies every random byte it uses")
    }
}

#[cfg(test)]
impl rand_core::TryRng for Fixed {
    type Error = core::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut b = [0u8; 4];
        self.try_fill_bytes(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut b = [0u8; 8];
        self.try_fill_bytes(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        for byte in dst {
            *byte = self.next_byte();
        }
        Ok(())
    }
}

#[cfg(test)]
impl rand_core::TryCryptoRng for Fixed {}
