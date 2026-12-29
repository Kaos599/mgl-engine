//! The two native magnet readers accept different spellings. Validate every
//! topic before emitting canonical keys which both readers understand.
use super::{decode, encode, normalize_hash};
use std::net::Ipv6Addr;

pub(super) struct Magnet<'a> {
    pub source: &'a str,
    pub hash: String,
    pub first_tracker: Option<String>,
    pub uri: String,
}

pub(super) fn is_magnet(source: &str) -> bool {
    source
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:?"))
}

// Match Maglev's trackerUrl.ts without linking the transfer protocol.
fn valid_tracker(value: &str) -> bool {
    if value.len() > 2048 || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "udp") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let port = if let Some(inner) = authority.strip_prefix('[') {
        let Some((host, suffix)) = inner.split_once(']') else {
            return false;
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return false;
        }
        match suffix {
            "" => None,
            s if s.starts_with(':') => Some(&s[1..]),
            _ => return false,
        }
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)));
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return false;
        }
        port
    };
    match port {
        None => scheme != "udp",
        Some(port) => {
            port.bytes().all(|c| c.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0)
        }
    }
}

fn numbered(key: &str, field: &str) -> bool {
    key == field
        || key
            .strip_prefix(field)
            .and_then(|k| k.strip_prefix('.'))
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit()))
}

fn v2_digest(value: &str) -> Option<String> {
    let digest = value.get(13..)?;
    if !value[..13].eq_ignore_ascii_case("urn:btmh:1220") {
        return None;
    }
    if digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Some(digest.to_owned());
    }
    let upper = digest.to_ascii_uppercase();
    (upper.len() == 56 && data_encoding::BASE32.decode(upper.as_bytes()).ok()?.len() == 32)
        .then_some(upper)
}

pub(super) fn read(source: &str) -> Option<Magnet<'_>> {
    let query = source
        .get(8..)?
        .split('#')
        .next()?
        .replace(['\t', '\r', '\n'], "");
    let mut hash = None;
    let mut first_tracker = None;
    let mut pairs = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(raw_key)
            .unwrap_or_else(|| raw_key.to_string())
            .to_ascii_lowercase();
        if numbered(&key, "xt") {
            let topic = decode(raw_value)?;
            if topic
                .get(..9)
                .is_some_and(|p| p.eq_ignore_ascii_case("urn:btih:"))
            {
                let raw = &topic[9..];
                let normalized = normalize_hash(raw)?;
                if raw != raw.trim()
                    || hash
                        .as_ref()
                        .is_some_and(|previous| previous != &normalized)
                {
                    return None;
                }
                pairs.push(format!("xt=urn:btih:{normalized}"));
                hash = Some(normalized);
            } else {
                pairs.push(format!("xt=urn:btmh:1220{}", v2_digest(&topic)?));
            }
        } else if numbered(&key, "tr") {
            if let Some(tracker) = decode(raw_value).filter(|t| valid_tracker(t)) {
                pairs.push(format!("tr={}", encode(&tracker)));
                first_tracker.get_or_insert(tracker);
            }
        } else if !key.starts_with("xt.")
            && !key.starts_with("tr.")
            && !key.starts_with("x.maglev.")
        {
            // Only the engine may attach a local disclosure or discovery policy.
            pairs.push(pair.to_owned());
        }
    }
    Some(Magnet {
        source,
        hash: hash?,
        first_tracker,
        uri: format!("magnet:?{}", pairs.join("&")),
    })
}
