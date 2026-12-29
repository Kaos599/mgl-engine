//! Public address checks shared by torrent metadata and indexer clients.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn v4_is_local(a: Ipv4Addr) -> bool {
    let o = a.octets();
    a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_unspecified()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
}

fn v6_is_local(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return v4_is_local(v4);
    }
    let seg = a.segments();
    a.is_loopback()
        || a.is_unspecified()
        || (seg[0] & 0xffc0) == 0xfe80
        || (seg[0] & 0xfe00) == 0xfc00
}

/// Loopback, private (RFC 1918), link-local, CGNAT, unique-local, `localhost` and `*.local`.
/// `host` may be a bracketed IPv6 literal.
pub fn is_local_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    let lower = h.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
        return true;
    }
    match lower.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => v4_is_local(a),
        Ok(IpAddr::V6(a)) => v6_is_local(a),
        Err(_) => false,
    }
}

/// A host a server nobody typed may not be: a literal address `is_non_public_ip` refuses, or a name that looks like a
/// device at home. `host` may be a bracketed IPv6 literal.
pub fn is_non_public_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    match h.parse::<IpAddr>() {
        Ok(ip) => is_non_public_ip(ip),
        // `127.1`, `0x7f.1` and `2130706433` are not addresses to Rust but the URL parser turns them into one, and an
        // address never goes through the name resolver. A name whose last part is a number is never a real server.
        Err(_) => looks_like_lan_name(h) || h.rsplit('.').next().is_some_and(is_numeric_label),
    }
}

fn is_numeric_label(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    match l.strip_prefix("0x") {
        Some(hex) => hex.is_empty() || hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()),
    }
}
/// Loopback, unspecified, private, link-local, CGNAT, unique-local, multicast, broadcast, or a mapped or NAT64 form
/// of one of those.
pub fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_is_local(a) || a.is_multicast() || a.is_broadcast(),
        IpAddr::V6(a) => {
            if a.is_multicast() {
                return true;
            }
            // NAT64 well-known prefix 64:ff9b::/96 carries an IPv4 address in the last 32 bits.
            let s = a.segments();
            if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
                let v4 =
                    Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
                return v4_is_local(v4);
            }
            v6_is_local(a)
        }
    }
}

/// Everything `is_local_ip` refuses plus the reserved and documentation ranges that no public server answers
/// from: 192.0.0.0/24, 192.0.2.0/24, 198.18.0.0/15, 198.51.100.0/24, 203.0.113.0/24 and 240.0.0.0/4, and for IPv6
/// the documentation range, the discard prefix, the local-use NAT64 prefix, and 6to4 or NAT64 forms that carry one
/// of those IPv4 addresses. Used where a server is picked from a name nobody typed (web seeds, `xs` links, the
/// mobile-data relay), so a hostile answer can't steer a connection onto the phone or the home network.
/// Not used for downloads the user typed: a VPN that hands out 198.18.x.x answers would break those.
pub fn is_non_public_ip(ip: IpAddr) -> bool {
    if is_local_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(a) => v4_is_reserved(a),
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return v4_is_reserved(v4);
            }
            let s = a.segments();
            // NAT64 well-known prefix: the IPv4 address in the last 32 bits is judged as an IPv4 address.
            if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
                let v4 =
                    Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
                return is_non_public_ip(IpAddr::V4(v4));
            }
            // 6to4 (2002::/16) carries an IPv4 address in bits 16 to 47.
            if s[0] == 0x2002 {
                let v4 =
                    Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8);
                if is_non_public_ip(IpAddr::V4(v4)) {
                    return true;
                }
            }
            (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                || (s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 1)
        }
    }
}

fn v4_is_reserved(a: Ipv4Addr) -> bool {
    let o = a.octets();
    o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
}

/// A name the user could type for a device at home: `localhost`, `*.local`, `*.localhost`, `*.lan`,
/// `*.home.arpa`, `*.localdomain` or a single word such as `nas`. These may resolve to a local address.
pub fn looks_like_lan_name(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    if is_local_host(&h) {
        return true;
    }
    if h.parse::<IpAddr>().is_ok() {
        return false;
    }
    !h.contains('.')
        || h.ends_with(".lan")
        || h.ends_with(".home.arpa")
        || h.ends_with(".localdomain")
}
