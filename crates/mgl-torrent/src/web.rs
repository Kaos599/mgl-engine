//! Public-only HTTPS requests for external torrent metadata and web seeds.
use bytes::Bytes;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::Arc,
    time::Duration,
};
/// The longest a magnet's `xs` links may take together before the DHT lookup is tried.
pub(super) const EXACT_SOURCE_TIMEOUT: Duration = Duration::from_secs(15);
/// A real `.torrent` is far smaller; a bigger answer is not one.
pub(super) const MAX_EXACT_SOURCE_BYTES: usize = 10 * 1024 * 1024;
const MAX_EXACT_SOURCE_REDIRECTS: usize = 3;

/// Resolves names for `xs` links and web seeds and refuses any answer on the local network or in a reserved range, so
/// a public name that points at a router or a device at home (DNS rebinding) is never connected to.
struct PublicOnlyResolver;

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().trim_end_matches('.').to_ascii_lowercase();
        Box::pin(async move {
            let found: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0u16))
                .await?
                .collect();
            let kept: Vec<std::net::SocketAddr> = found
                .into_iter()
                .filter(|a| !is_non_public_ip(a.ip()))
                .collect();
            if kept.is_empty() {
                return Err("That address is on the local network".into());
            }
            Ok(Box::new(kept.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// A client for servers named by a torrent or magnet link: https only, at most `MAX_EXACT_SOURCE_REDIRECTS`
/// redirects (each https and not local), names resolved by `PublicOnlyResolver`. The DNS filter requires a direct connection. `total` is the whole-request timeout.
pub(super) fn public_https_client(total: Option<Duration>) -> Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        let ok = attempt.url().scheme() == "https"
            && attempt
                .url()
                .host_str()
                .is_some_and(|h| !is_non_public_host(h));
        if attempt.previous().len() > MAX_EXACT_SOURCE_REDIRECTS {
            attempt.error("too many redirects")
        } else if !ok {
            attempt.error("redirect to an address that is not public https")
        } else {
            attempt.follow()
        }
    });
    // An IP literal in a URL never reaches the resolver, so plain http is refused outright here, and web seed URLs
    // are also checked before every worker starts (`SessionOptions::web_seed_url_ok`), which covers literals
    // restored from an earlier run.
    // HTTP/1.1 only, as before reqwest's `http2` feature was on for link downloads: this client has no way back to
    // HTTP/1.1 when a host refuses an HTTP/2 client that isn't a browser (see `http_dl::client`).
    let mut builder = librqbit::maglev_tls::client_builder()
        .no_proxy()
        .http1_only()
        .redirect(policy)
        .https_only(true)
        .dns_resolver(Arc::new(PublicOnlyResolver))
        .connect_timeout(Duration::from_secs(10));
    if let Some(total) = total {
        builder = builder.timeout(total);
    }
    builder.build().map_err(|e| e.to_string())
}

/// The web seeds one torrent may use: its magnet's `ws` links plus the `url-list` of its .torrent bytes, kept only
/// when they are public https (the same rule as `xs` links). A .torrent can name any address, so without this a
/// file could make the phone send requests to the router or a service on the phone itself.
pub(super) fn web_seeds_for(magnet_seeds: &[String], from_file: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in magnet_seeds.iter().chain(from_file.iter()) {
        if crate::source::is_fetchable_https(url) && !out.contains(url) {
            out.push(url.clone());
        }
    }
    out
}

/// Downloads a magnet's `xs` link. https only, at most `MAX_EXACT_SOURCE_REDIRECTS` redirects (each https and
/// public), `MAX_EXACT_SOURCE_BYTES` of body. Never fetched with a proxy set. The caller checks the info hash.
pub(super) async fn fetch_exact_source(url: &str) -> Result<Bytes, String> {
    if !crate::source::is_fetchable_https(url) {
        return Err("not a public https link".into());
    }
    let client = public_https_client(Some(EXACT_SOURCE_TIMEOUT))?;
    let mut resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    if resp
        .content_length()
        .is_some_and(|n| n > MAX_EXACT_SOURCE_BYTES as u64)
    {
        return Err("too big".into());
    }
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + chunk.len() > MAX_EXACT_SOURCE_BYTES {
            return Err("too big".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Bytes::from(body))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_magnet_and_metainfo_seeds_with_the_public_https_filter() {
        let magnet = [
            "https://example.org/seed".to_owned(),
            "https://localhost/".to_owned(),
        ];
        let file = [
            magnet[0].clone(),
            "https://127.0.0.1/local".to_owned(),
            "http://example.net/plain".to_owned(),
            "https://example.net/other".to_owned(),
        ];
        assert_eq!(
            web_seeds_for(&magnet, &file),
            ["https://example.org/seed", "https://example.net/other"]
        );
    }
}
