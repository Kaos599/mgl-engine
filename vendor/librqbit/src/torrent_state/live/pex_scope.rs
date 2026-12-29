// MGL patch. Apply peer visibility before the BEP 11 message is built.
use std::net::{IpAddr, SocketAddr};

fn local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
    }
}

pub(crate) fn visible(recipient: SocketAddr, candidate: SocketAddr) -> bool {
    let ip = candidate.ip().to_canonical();
    if ip.is_unspecified() || ip.is_multicast() || candidate.port() == 0 {
        return false;
    }
    // Carrier address space must not propagate beyond its network.
    if let IpAddr::V4(a) = ip {
        let [first, second, ..] = a.octets();
        if first == 100 && (64..128).contains(&second) {
            return false;
        }
    }
    let peer = recipient.ip().to_canonical();
    if ip.is_loopback() {
        return peer.is_loopback();
    }
    local(peer) || !local(ip)
}
