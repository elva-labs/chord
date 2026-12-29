//! Darwin's IPv4 routing table, read without sending anything to the peer.

use std::mem::size_of;
use std::net::Ipv4Addr;
use std::ptr;

use libc::{rt_msghdr2, RTF_HOST, RTF_IFSCOPE};

/// A directly connected interface, for use as the lookup in `mac_address`.
/// A failed or changing snapshot leaves the session on the relay.
pub fn route_interface(peer: Ipv4Addr) -> Option<u32> {
    if !peer.is_private() {
        return None;
    }
    let mut mib = [
        libc::CTL_NET,
        libc::PF_ROUTE,
        0,
        libc::AF_INET,
        libc::NET_RT_DUMP2,
        0,
    ];
    let mut read = |out: *mut libc::c_void, len: &mut usize| {
        // SAFETY: mib supplies six integers. The size query uses a null
        // buffer and the second call has exactly *len writable bytes.
        unsafe { libc::sysctl(mib.as_mut_ptr(), 6, out, len, ptr::null_mut(), 0) == 0 }
    };
    let mut len = 0;
    if !read(ptr::null_mut(), &mut len) || !(1..=4 * 1024 * 1024).contains(&len) {
        return None;
    }
    let mut table = vec![0u8; len];
    if !read(table.as_mut_ptr().cast(), &mut len) {
        return None;
    }
    lookup(table.get(..len)?, peer)
}

struct Route {
    index: u32,
    flags: i32,
    prefix: u32,
}

fn lookup(mut table: &[u8], peer: Ipv4Addr) -> Option<u32> {
    let mut matches = Vec::new();
    while !table.is_empty() {
        let header = table.first_chunk::<{ size_of::<rt_msghdr2>() }>()?;
        // SAFETY: the header fits, and all fields (including the route
        // metrics) are integers. Messages need not be aligned.
        let header = unsafe { header.as_ptr().cast::<rt_msghdr2>().read_unaligned() };
        if i32::from(header.rtm_version) != libc::RTM_VERSION
            || i32::from(header.rtm_type) != libc::RTM_GET2
        {
            return None;
        }
        let (message, rest) = table.split_at_checked(usize::from(header.rtm_msglen))?;
        table = rest;
        let fields = message.get(size_of::<rt_msghdr2>()..)?;
        let (ip, mask) = network(&header, fields)?;
        if ip & mask == u32::from(peer) & mask {
            matches.push(Route {
                index: u32::from(header.rtm_index),
                flags: header.rtm_flags,
                prefix: mask.leading_ones(),
            });
        }
    }

    // An unbound lookup finds the longest unscoped match first. A scoped
    // entry for another interface cannot divert it. Fail closed on ties
    // and on conflicting routes within the selected scope.
    let unscoped = || matches.iter().filter(|r| r.flags & RTF_IFSCOPE == 0);
    let prefix = unscoped().map(|r| r.prefix).max()?;
    let best = super::only(unscoped().filter(|r| r.prefix == prefix))?;
    let blocked = libc::RTF_GATEWAY
        | libc::RTF_REJECT
        | libc::RTF_BLACKHOLE
        | libc::RTF_LOCAL
        | libc::RTF_BROADCAST
        | libc::RTF_MULTICAST
        | libc::RTF_CONDEMNED
        | libc::RTF_DEAD;
    let usable = |r: &Route| r.flags & (blocked | libc::RTF_UP) == libc::RTF_UP;
    if best.index == 0
        || prefix == 0
        || !usable(best)
        || matches.iter().any(|r| {
            r.flags & RTF_IFSCOPE != 0 && r.index == best.index && r.prefix != 0 && !usable(r)
        })
    {
        return None;
    }
    Some(best.index)
}

/// Darwin writes one padded sockaddr per set bit, in increasing order.
/// Even a host route must account for the entire message.
fn network(header: &rt_msghdr2, mut fields: &[u8]) -> Option<(u32, u32)> {
    if header.rtm_addrs >> libc::RTAX_MAX != 0 {
        return None;
    }
    let mut destination = None;
    let mut mask = None;
    for index in 0..libc::RTAX_MAX {
        if header.rtm_addrs & (1 << index) == 0 {
            continue;
        }
        let field = sockaddr(&mut fields)?;
        match index {
            libc::RTAX_NETMASK | libc::RTAX_GENMASK => {
                let value = ipv4_mask(field)?;
                if index == libc::RTAX_NETMASK {
                    mask = Some(value);
                }
            }
            libc::RTAX_IFP => link_address(field)?,
            libc::RTAX_GATEWAY if i32::from(*field.get(1)?) == libc::AF_LINK => {
                link_address(field)?;
            }
            libc::RTAX_DST
            | libc::RTAX_GATEWAY
            | libc::RTAX_IFA
            | libc::RTAX_AUTHOR
            | libc::RTAX_BRD => {
                if field.len() != size_of::<libc::sockaddr_in>()
                    || i32::from(field[1]) != libc::AF_INET
                {
                    return None;
                }
                if index == libc::RTAX_DST {
                    destination = Some(u32::from_be_bytes(field[4..8].try_into().ok()?));
                }
            }
            _ => return None,
        }
    }
    if !fields.is_empty() {
        return None;
    }
    if header.rtm_flags & RTF_HOST != 0 {
        mask = Some(u32::MAX);
    }
    Some((destination?, mask?))
}

fn link_address(field: &[u8]) -> Option<()> {
    // The name, address and selector follow the fixed sockaddr_dl header.
    let [_, family, _, _, _, name, address, selector, data @ ..] = field else {
        return None;
    };
    let used = usize::from(*name) + usize::from(*address) + usize::from(*selector);
    (i32::from(*family) == libc::AF_LINK
        && field.len() <= size_of::<libc::sockaddr_dl>()
        && used <= data.len())
    .then_some(())
}

fn ipv4_mask(field: &[u8]) -> Option<u32> {
    // Darwin omits trailing zeros, including the entire default mask.
    if field.is_empty() {
        return Some(0);
    }
    if !(5..=8).contains(&field.len()) && field.len() != size_of::<libc::sockaddr_in>() {
        return None;
    }
    let mut mask = [0; 4];
    for (byte, value) in mask.iter_mut().zip(&field[4..]) {
        *byte = *value;
    }
    let mask = u32::from_be_bytes(mask);
    (mask.leading_ones() == mask.count_ones()).then_some(mask)
}

/// Routing messages pad each sockaddr to a multiple of four bytes.
fn sockaddr<'a>(fields: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = usize::from(*fields.first()?);
    let (padded, rest) = fields.split_at_checked(len.max(1).next_multiple_of(4))?;
    *fields = rest;
    padded.get(..len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    const PHONE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 3);

    fn route(index: u16, flags: i32, prefix: u8) -> Vec<u8> {
        let mut bytes = vec![0; size_of::<rt_msghdr2>()];
        bytes[offset_of!(rt_msghdr2, rtm_version)] = libc::RTM_VERSION as u8;
        bytes[offset_of!(rt_msghdr2, rtm_type)] = libc::RTM_GET2 as u8;
        let start = offset_of!(rt_msghdr2, rtm_index);
        bytes[start..start + 2].copy_from_slice(&index.to_ne_bytes());
        let start = offset_of!(rt_msghdr2, rtm_flags);
        bytes[start..start + 4].copy_from_slice(&flags.to_ne_bytes());
        let mut addrs = libc::RTA_DST | libc::RTA_GATEWAY;
        let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
        bytes.extend_from_slice(&[16, 2, 0, 0]);
        bytes.extend_from_slice(&(u32::from(PHONE) & mask).to_be_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&[8, 18, 0, 0, 0, 0, 0, 0]);
        if flags & RTF_HOST == 0 {
            addrs |= libc::RTA_NETMASK;
            if prefix == 0 {
                bytes.extend_from_slice(&[0; 4]);
            } else {
                bytes.extend_from_slice(&[4 + prefix.div_ceil(8), 0, 0, 0]);
                bytes.extend_from_slice(&mask.to_be_bytes());
            }
        }
        let start = offset_of!(rt_msghdr2, rtm_addrs);
        bytes[start..start + 4].copy_from_slice(&addrs.to_ne_bytes());
        set_len(&mut bytes);
        bytes
    }

    fn set_len(bytes: &mut [u8]) {
        let len = bytes.len() as u16;
        bytes[..2].copy_from_slice(&len.to_ne_bytes());
    }

    fn declare(bytes: &mut [u8], extra: i32) {
        let start = offset_of!(rt_msghdr2, rtm_addrs);
        let bits = &mut bytes[start..start + 4];
        let current = i32::from_ne_bytes(bits[..].try_into().unwrap());
        bits.copy_from_slice(&(current | extra).to_ne_bytes());
    }

    #[test]
    fn more_specific_routes_win_even_when_they_block_the_destination() {
        let up = libc::RTF_UP;
        let default = route(1, up | libc::RTF_GATEWAY, 0);
        let lan = route(2, up, 24);
        let table = [
            default,
            route(1, up, 16),
            lan.clone(),
            route(1, up | RTF_IFSCOPE, 24),
        ]
        .concat();
        assert_eq!(lookup(&table, PHONE), Some(2));
        assert_eq!(lookup(&table, Ipv4Addr::new(192, 168, 0, 1)), Some(1));
        assert_eq!(lookup(&table, Ipv4Addr::new(10, 0, 0, 1)), None);
        for (extra, expected) in [
            (route(1, up, 24), None),
            (route(1, up | RTF_HOST, 32), Some(1)),
            (route(2, up | RTF_HOST | RTF_IFSCOPE, 32), Some(2)),
            (
                route(2, up | RTF_HOST | RTF_IFSCOPE | libc::RTF_REJECT, 32),
                None,
            ),
            (route(1, up | RTF_HOST | libc::RTF_GATEWAY, 32), None),
            (route(1, up | RTF_HOST | libc::RTF_BLACKHOLE, 32), None),
            (route(1, RTF_HOST, 32), None),
        ] {
            assert_eq!(lookup(&[lan.clone(), extra].concat(), PHONE), expected);
        }
    }

    #[test]
    fn a_partial_or_malformed_snapshot_has_no_answer() {
        let lan = route(2, libc::RTF_UP, 24);
        for end in 1..lan.len() {
            assert_eq!(lookup(&[&lan[..], &lan[..end]].concat(), PHONE), None);
        }
        for index in [0, 2, 3, size_of::<rt_msghdr2>(), lan.len() - 3] {
            let mut bad = lan.clone();
            bad[index] = if index == 0 { 0 } else { 253 };
            assert_eq!(lookup(&bad, PHONE), None);
        }

        let blocked = route(2, libc::RTF_UP | RTF_HOST | libc::RTF_BLACKHOLE, 32);
        let mut combined = [lan.clone(), blocked].concat();
        assert_eq!(lookup(&combined, PHONE), None);
        set_len(&mut combined);
        assert_eq!(lookup(&combined, PHONE), None);

        let mut odd = lan.clone();
        odd.push(0);
        set_len(&mut odd);
        assert_eq!(lookup(&odd, PHONE), None);

        let start = size_of::<rt_msghdr2>();
        let mut short = lan.clone();
        short[start] = 8;
        short.drain(start + 8..start + 16);
        set_len(&mut short);
        assert_eq!(lookup(&short, PHONE), None);

        for (offset, value) in [(16, 5), (22, 1), (24, 4)] {
            let mut bad = lan.clone();
            bad[start + offset] = value;
            assert_eq!(lookup(&bad, PHONE), None);
        }
    }

    #[test]
    fn every_declared_field_must_fit_even_on_host_routes() {
        let start = size_of::<rt_msghdr2>();
        for (flags, prefix) in [(libc::RTF_UP, 24), (libc::RTF_UP | RTF_HOST, 32)] {
            let mut bytes = route(2, flags, prefix);
            if flags & RTF_HOST != 0 {
                declare(&mut bytes, libc::RTA_NETMASK);
                assert_eq!(lookup(&bytes, PHONE), None);
                bytes.extend_from_slice(&[8, 0, 0, 0, 255, 255, 255, 255]);
                set_len(&mut bytes);
            }
            assert_eq!(lookup(&bytes, PHONE), Some(2));
            for bit in [
                libc::RTA_GENMASK,
                libc::RTA_IFP,
                libc::RTA_IFA,
                libc::RTA_AUTHOR,
                libc::RTA_BRD,
            ] {
                declare(&mut bytes, bit);
                assert_eq!(lookup(&bytes, PHONE), None);
                match bit {
                    libc::RTA_GENMASK => bytes.extend_from_slice(&[0; 4]),
                    libc::RTA_IFP => bytes.extend_from_slice(&[8, 18, 0, 0, 0, 0, 0, 0]),
                    _ => bytes.extend_from_within(start..start + 16),
                }
                set_len(&mut bytes);
                assert_eq!(lookup(&bytes, PHONE), Some(2));
            }
            declare(&mut bytes, 1 << libc::RTAX_MAX);
            assert_eq!(lookup(&bytes, PHONE), None);
        }
    }
}
