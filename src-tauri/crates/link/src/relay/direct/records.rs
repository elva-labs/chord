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
        secret: Box<Zeroizing<[u8; 32]>>,
        public_key: [u8; 32],
        seconds: u16,
        address: SocketAddrV4,
    },
}

fn valid_offer(address: SocketAddrV4, seconds: u16) -> bool {
    address.ip().is_private() && address.port() >= 1024 && (1..=MAX_SECONDS).contains(&seconds)
}

impl Record {
    /// The whole record for the packer, including its type and length.
    pub fn encode(&self) -> Option<Zeroizing<Vec<u8>>> {
        let mut body = Zeroizing::new(Vec::with_capacity(MAX_BODY));
        body.push(VERSION);
        let address = match self {
            Self::Ask { ask_id, address } => {
                if !address.is_private() {
                    return None;
                }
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
                if !valid_offer(*address, *seconds) {
                    return None;
                }
                body.push(OFFER);
                body.extend_from_slice(ask_id);
                body.extend_from_slice(link_id);
                body.extend_from_slice(secret.as_slice());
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

    /// Only a validated offer allocates storage for its secret. The caller checks the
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
        match kind {
            ASK => {
                let address = read_address(bytes)?;
                if address.port() != 0 || !address.ip().is_private() {
                    return None;
                }
                Some(Self::Ask {
                    ask_id,
                    address: *address.ip(),
                })
            }
            OFFER => {
                let link_id = take(&mut bytes)?;
                let (source, mut bytes) = bytes.split_first_chunk::<32>()?;
                let public_key = take(&mut bytes)?;
                let seconds = u16::from_be_bytes(take(&mut bytes)?);
                let address = read_address(bytes)?;
                if !valid_offer(address, seconds) {
                    return None;
                }
                // Moving the record moves only the pointer to the secret.
                let mut secret = Box::new(Zeroizing::new([0; 32]));
                secret.copy_from_slice(source);
                Some(Self::Offer {
                    ask_id,
                    link_id,
                    secret,
                    public_key,
                    seconds,
                    address,
                })
            }
            _ => None,
        }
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
