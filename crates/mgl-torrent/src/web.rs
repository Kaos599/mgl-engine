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
pub(super) fn web_seeds_for(magnet_seeds: &[String], torrent_bytes: &[u8]) -> Vec<String> {
    let from_file = librqbit::torrent_from_bytes(torrent_bytes)
        .map(|t| t.url_list)
        .unwrap_or_default();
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
