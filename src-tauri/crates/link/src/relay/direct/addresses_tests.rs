use super::*;

fn address(ip: &str, prefix: u8) -> Address {
    Address {
        ip: ip.parse().unwrap(),
        prefix,
    }
}

fn wifi(addresses: &[Address]) -> Interface<'_> {
    Interface {
        index: 1,
        medium: Medium::Wifi,
        tunnel: false,
        point_to_point: false,
        addresses,
    }
}

#[test]
fn the_default_network_and_the_route_choose_independently_of_list_order() {
    let wireless = [address("192.168.1.3", 24)];
    let wired = [address("192.168.1.4", 24)];
    let wlan = wifi(&wireless);
    let cable = Interface {
        index: 2,
        medium: Medium::Ethernet,
        ..wifi(&wired)
    };
    let phone = Ipv4Addr::new(192, 168, 1, 5);
    for interfaces in [[wlan, cable], [cable, wlan]] {
        for (index, local) in [(1, wireless[0]), (2, wired[0])] {
            let expected = Binding {
                interface: index,
                address: local,
            };
            assert!(phone_address(&interfaces, index) == Some(expected));
            assert!(
                mac_address(&interfaces, phone, |ip| (ip == phone).then_some(index))
                    == Some(expected)
            );
            assert!(accepts_offer(
                &interfaces,
                index,
                expected,
                SocketAddrV4::new(phone, 1024)
            ));
            assert!(!accepts_offer(
                &interfaces,
                3 - index,
                expected,
                SocketAddrV4::new(phone, 1024)
            ));
        }
        assert!(phone_address(&interfaces, 3).is_none());
        for route in [None, Some(0), Some(3)] {
            assert!(mac_address(&interfaces, phone, |_| route).is_none());
        }
    }
}

#[test]
fn a_tunnel_or_point_to_point_route_never_falls_back_to_matching_wifi() {
    let local = [address("10.2.0.2", 24)];
    let other = [address("10.2.0.3", 24)];
    let peer = Ipv4Addr::new(10, 2, 0, 9);
    let alternate = Interface {
        index: 2,
        ..wifi(&other)
    };
    for interface in [
        Interface {
            tunnel: true,
            ..alternate
        },
        Interface {
            point_to_point: true,
            ..alternate
        },
    ] {
        let interfaces = [wifi(&local), interface];
        assert!(phone_address(&interfaces, 2).is_none());
        assert!(mac_address(&interfaces, peer, |_| Some(2)).is_none());
    }
    let mobile = Interface {
        medium: Medium::Other,
        ..alternate
    };
    assert!(phone_address(&[wifi(&local), mobile], 2).is_none());
}

#[test]
fn a_phone_needs_one_private_address_and_a_mac_needs_one_matching_address() {
    let peer = Ipv4Addr::new(172, 16, 1, 2);
    let local = address("172.16.1.1", 24);
    for (second, phone, mac) in [
        (address("172.16.1.3", 16), false, false),
        (address("172.16.2.3", 24), false, true),
        (address("10.0.2.1", 8), false, true),
        (address("172.32.0.1", 24), true, true),
    ] {
        let addresses = [second, local];
        let interfaces = [wifi(&addresses)];
        assert_eq!(phone_address(&interfaces, 1).is_some(), phone);
        assert_eq!(mac_address(&interfaces, peer, |_| Some(1)).is_some(), mac);
    }
    assert!(phone_address(&[wifi(&[])], 1).is_none());
    assert!(phone_address(&[wifi(&[address("203.0.113.1", 24)])], 1).is_none());
}

#[test]
fn a_wider_alias_cannot_hide_a_network_or_broadcast_address() {
    let wide = address("10.1.1.1", 16);
    let narrow = address("10.1.2.1", 24);
    for aliases in [[wide, narrow], [narrow, wide]] {
        let interfaces = [wifi(&aliases)];
        for last in [0, 22, 255] {
            let peer = Ipv4Addr::new(10, 1, 2, last);
            assert!(mac_address(&interfaces, peer, |_| Some(1)).is_none());
        }
        let peer = Ipv4Addr::new(10, 1, 3, 22);
        assert!(mac_address(&interfaces, peer, |_| Some(1)).unwrap().address == wide);
    }
}

#[test]
fn both_ends_require_private_hosts_on_the_same_local_subnet() {
    for (local, prefix, peer, accepted) in [
        ("10.0.0.1", 16, "10.0.255.254", true),
        ("172.31.0.1", 30, "172.31.0.2", true),
        ("192.168.0.1", 23, "192.168.0.255", true),
        ("10.0.0.1", 16, "10.0.0.0", false),
        ("10.0.0.1", 16, "10.0.255.255", false),
        ("10.0.0.1", 30, "10.0.0.3", false),
        ("10.0.0.1", 30, "10.0.0.5", false),
        ("10.0.0.1", 24, "10.0.0.1", false),
        ("10.0.0.1", 24, "10.1.0.1", false),
        ("10.0.0.1", 24, "0.0.0.0", false),
        ("10.0.0.1", 24, "255.255.255.255", false),
        ("172.15.0.1", 24, "172.15.0.2", false),
        ("172.32.0.1", 24, "172.32.0.2", false),
        ("100.64.0.1", 24, "100.64.0.2", false),
        ("127.0.0.1", 24, "127.0.0.2", false),
        ("169.254.0.1", 24, "169.254.0.2", false),
        ("224.0.0.1", 24, "224.0.0.2", false),
        ("8.8.8.8", 24, "8.8.8.9", false),
    ] {
        let local = address(local, prefix);
        let peer = address(peer, prefix);
        for (ours, theirs) in [(local, peer), (peer, local)] {
            let addresses = [ours];
            let interfaces = [wifi(&addresses)];
            let dial = phone_address(&interfaces, 1).is_some_and(|asked| {
                accepts_offer(&interfaces, 1, asked, SocketAddrV4::new(theirs.ip, 65535))
            });
            let listen = mac_address(&interfaces, theirs.ip, |_| Some(1)).is_some();
            assert_eq!(
                (dial, listen),
                (accepted, accepted),
                "{}/{} to {}",
                ours.ip,
                prefix,
                theirs.ip
            );
        }
    }
}

#[test]
fn invalid_prefixes_local_aliases_and_low_ports_are_refused() {
    let peer = Ipv4Addr::new(10, 1, 2, 3);
    for prefix in [0, 8, 15, 31, 32, 33, 255] {
        let addresses = [address("10.1.2.4", prefix)];
        let interfaces = [wifi(&addresses)];
        assert!(phone_address(&interfaces, 1).is_none());
        assert!(mac_address(&interfaces, peer, |_| Some(1)).is_none());
    }
    let local = [address("10.1.2.4", 24)];
    let alias = [Address {
        ip: peer,
        prefix: 24,
    }];
    let interfaces = [
        wifi(&local),
        Interface {
            index: 2,
            ..wifi(&alias)
        },
    ];
    let asked = phone_address(&interfaces, 1).unwrap();
    assert!(mac_address(&interfaces, peer, |_| panic!("local address")).is_none());
    assert!(!accepts_offer(
        &interfaces,
        1,
        asked,
        SocketAddrV4::new(peer, 1024)
    ));
    for port in [0, 1, 1023] {
        assert!(!accepts_offer(
            &interfaces[..1],
            1,
            asked,
            SocketAddrV4::new(peer, port)
        ));
    }
}
