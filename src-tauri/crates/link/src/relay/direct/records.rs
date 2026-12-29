//! One ask or offer in an ordinary data record. A bad body costs the
//! attempt only. The session's framing rules still apply to the envelope.

use std::net::{Ipv4Addr, SocketAddrV4};

use zeroize::Zeroizing;

use crate::account_crypto::wire::{write_record, DataRecord, RecordType};

const DIRECT: u8 = 5;
const VERSION: u8 = 1;
const ASK: u8 = 1;
const OFFER: u8 = 2;
const TCP_IPV4: u8 = 1;
const MAX_BODY: usize = 512;
pub const MAX_SECONDS: u16 = 15;

/// The listener key is the 32-byte Ed25519 public key without its DER wrapper.
/// No record has a debug representation, since an offer carries a secret.
#[derive(PartialEq, Eq)]
pub enum Record {
    Ask {
        ask_id: [u8; 16],
        address: Ipv4Addr,
    },
    Offer {
        ask_id: [u8; 16],
        link_id: [u8; 16],
        secret: Zeroizing<[u8; 32]>,
        public_key: [u8; 32],
        seconds: u16,
        address: SocketAddrV4,
    },
}

impl Record {
    fn valid(&self) -> bool {
        match self {
            Self::Ask { address, .. } => address.is_private(),
            Self::Offer {
                address, seconds, ..
            } => {
                address.ip().is_private()
                    && address.port() >= 1024
                    && (1..=MAX_SECONDS).contains(seconds)
            }
        }
    }

    /// The whole record for the packer, including its type and length.
    pub fn encode(&self) -> Option<Zeroizing<Vec<u8>>> {
        if !self.valid() {
            return None;
        }
        let mut body = Zeroizing::new(Vec::with_capacity(MAX_BODY));
        body.push(VERSION);
        let address = match self {
            Self::Ask { ask_id, address } => {
                body.push(ASK);
                body.extend_from_slice(ask_id);
                SocketAddrV4::new(*address, 0)
            }
            Self::Offer {
                ask_id,
                link_id,
                secret,
                public_key,
                seconds,
                address,
            } => {
                body.push(OFFER);
                body.extend_from_slice(ask_id);
                body.extend_from_slice(link_id);
                body.extend_from_slice(secret.as_ref());
                body.extend_from_slice(public_key);
                body.extend_from_slice(&seconds.to_be_bytes());
                *address
            }
        };
        body.extend_from_slice(&[1, TCP_IPV4, 6]);
        body.extend_from_slice(&address.ip().octets());
        body.extend_from_slice(&address.port().to_be_bytes());

        let mut out = Zeroizing::new(Vec::new());
        write_record(&mut out, RecordType::from(DIRECT), &body);
        Some(out)
    }

    /// Reads a bounded body without allocating. The caller still checks the
    /// peer against the current local network and the outstanding attempt.
    pub fn decode(record: DataRecord<'_>) -> Option<Self> {
        let mut bytes = record.bytes;
        if record.kind != RecordType::from(DIRECT) || bytes.len() > MAX_BODY {
            return None;
        }
        let [version, kind] = take(&mut bytes)?;
        if version != VERSION {
            return None;
        }
        let ask_id = take(&mut bytes)?;
        let result = match kind {
            ASK => {
                let address = read_address(bytes)?;
                if address.port() != 0 {
                    return None;
                }
                Self::Ask {
                    ask_id,
                    address: *address.ip(),
                }
            }
            OFFER => Self::Offer {
                ask_id,
                link_id: take(&mut bytes)?,
                secret: Zeroizing::new(take(&mut bytes)?),
                public_key: take(&mut bytes)?,
                seconds: u16::from_be_bytes(take(&mut bytes)?),
                address: read_address(bytes)?,
            },
            _ => return None,
        };
        result.valid().then_some(result)
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (field, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(*field)
}

/// Unknown address kinds still have a length and count towards the total.
/// There must be exactly one address we can use, in any position.
fn read_address(mut bytes: &[u8]) -> Option<SocketAddrV4> {
    let [count] = take(&mut bytes)?;
    let mut address = None;
    for _ in 0..count {
        let [kind, length] = take(&mut bytes)?;
        let (value, rest) = bytes.split_at_checked(usize::from(length))?;
        bytes = rest;
        if kind == TCP_IPV4 {
            let &[a, b, c, d, hi, lo] = value else {
                return None;
            };
            if address.is_some() {
                return None;
            }
            address = Some(SocketAddrV4::new(
                Ipv4Addr::new(a, b, c, d),
                u16::from_be_bytes([hi, lo]),
            ));
        }
    }
    if !bytes.is_empty() {
        return None;
    }
    address
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
