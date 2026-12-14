//! What networks this machine is on.

use std::collections::BTreeSet;
use std::net::IpAddr;

/// Every address this machine has on a network, loopback and link-local
/// ones aside: none means it is on no network at all, and a change means it
/// moved to another.
pub fn network_addresses() -> BTreeSet<IpAddr> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Default::default();
    };
    interfaces
        .into_iter()
        .filter(|interface| !interface.is_loopback())
        .map(|interface| interface.ip())
        .filter(|ip| match ip {
            IpAddr::V4(ip) => !ip.is_link_local() && !ip.is_unspecified(),
            IpAddr::V6(ip) => (ip.segments()[0] & 0xffc0) != 0xfe80 && !ip.is_unspecified(),
        })
        .collect()
}
