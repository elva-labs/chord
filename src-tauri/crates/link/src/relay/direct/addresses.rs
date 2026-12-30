//! Selection from one local snapshot. The peer supplies only an IPv4
//! address and, in an offer, a port. Prefixes and routes are always local.

use std::net::{Ipv4Addr, SocketAddrV4};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(super) use macos::Changes;
#[cfg(target_os = "macos")]
pub use macos::{listener, route_interface};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Medium {
    Wifi,
    Ethernet,
    Other,
}

/// One interface and all its IPv4 addresses. A VPN can also report its
/// underlying transport, so the tunnel flag is independent of the medium.
#[derive(Clone, Copy)]
pub struct Interface<'a> {
    pub index: u32,
    pub medium: Medium,
    pub tunnel: bool,
    pub point_to_point: bool,
    pub addresses: &'a [Address],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub ip: Ipv4Addr,
    pub prefix: u8,
}

impl Address {
    fn contains(self, ip: Ipv4Addr) -> bool {
        (16..=30).contains(&self.prefix)
            && (u32::from(self.ip) ^ u32::from(ip)).leading_zeros() >= u32::from(self.prefix)
    }

    fn contains_host(self, ip: Ipv4Addr) -> bool {
        if !self.contains(ip) || !ip.is_private() {
            return false;
        }
        let host_mask = u32::MAX >> self.prefix;
        let host = u32::from(ip) & host_mask;
        host != 0 && host != host_mask
    }

    fn accepts(self, peer: Ipv4Addr) -> bool {
        self.contains_host(self.ip) && self.contains_host(peer) && self.ip != peer
    }
}

/// Both parts of the required local bind. On Android the caller also
/// retains the default Network that supplied this interface.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub interface: u32,
    pub address: Address,
}

fn only<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn eligible<'a>(interfaces: &[Interface<'a>], index: u32) -> Option<Interface<'a>> {
    let interface = *only(interfaces.iter().filter(|i| i.index == index))?;
    (index != 0 && !interface.tunnel && !interface.point_to_point).then_some(interface)
}

fn is_peer(interfaces: &[Interface<'_>], ip: Ipv4Addr) -> bool {
    ip.is_private()
        && !interfaces
            .iter()
            .flat_map(|i| i.addresses)
            .any(|a| a.ip == ip)
}

/// The address for an ask. Count all private addresses before checking
/// their prefixes so a second address cannot be hidden by an invalid mask.
pub fn phone_address(interfaces: &[Interface<'_>], default: u32) -> Option<Binding> {
    let interface = eligible(interfaces, default)?;
    if !matches!(interface.medium, Medium::Wifi | Medium::Ethernet) {
        return None;
    }
    let address = *only(interface.addresses.iter().filter(|a| a.ip.is_private()))?;
    address.contains_host(address.ip).then_some(Binding {
        interface: default,
        address,
    })
}

/// Check the offer against the current default network and the binding
/// used for the ask. The caller must also check the network generation
/// because two networks can assign the same address.
pub fn accepts_offer(
    interfaces: &[Interface<'_>],
    default: u32,
    asked: Binding,
    offered: SocketAddrV4,
) -> bool {
    offered.port() >= 1024
        && phone_address(interfaces, default) == Some(asked)
        && is_peer(interfaces, *offered.ip())
        && asked.address.accepts(*offered.ip())
}

/// The listener's binding. The route lookup returns the interface index
/// for a directly connected destination, or None. Never fall back to a
/// different interface that happens to have the same subnet.
pub fn mac_address(
    interfaces: &[Interface<'_>],
    phone: Ipv4Addr,
    route: impl FnOnce(Ipv4Addr) -> Option<u32>,
) -> Option<Binding> {
    if !is_peer(interfaces, phone) {
        return None;
    }
    let index = route(phone)?;
    let interface = eligible(interfaces, index)?;
    // Count overlapping subnets before excluding network and broadcast
    // addresses. A wider alias can see either one as an ordinary host.
    let address = *only(interface.addresses.iter().filter(|a| a.contains(phone)))?;
    address.accepts(phone).then_some(Binding {
        interface: index,
        address,
    })
}

#[cfg(test)]
#[path = "addresses_tests.rs"]
mod tests;
