//! Maglev v1.8 utils/search/{text,magnet}.ts
use super::*;
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn normalize_hash(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let hash = match raw.len() {
        40 if raw.bytes().all(|b| b.is_ascii_hexdigit()) => raw.to_ascii_lowercase(),
        32 => data_encoding::HEXLOWER.encode(
            &data_encoding::BASE32
                .decode(raw.to_ascii_uppercase().as_bytes())
                .ok()?,
        ),
        _ => return None,
    };
    (hash != "0000000000000000000000000000000000000000").then_some(hash)
}

pub(super) fn magnet_hash(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "magnet" {
        return None;
    }
    let mut result = None;
    for (key, value) in url.query_pairs() {
        if !key.split('.').next()?.eq_ignore_ascii_case("xt") {
            continue;
        }
        let topic = value.get(..9)?;
        if topic.eq_ignore_ascii_case("urn:btmh:") {
            continue;
        }
        if !topic.eq_ignore_ascii_case("urn:btih:") {
            return None;
        }
        let hash = normalize_hash(&value[9..])?;
        if result.as_ref().is_some_and(|old| *old != hash) {
            return None;
        }
        result = Some(hash);
    }
    result
}

pub(super) fn encode(input: &str) -> String {
    const SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~')
        .remove(b'!')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')')
        .remove(b'*');
    percent_encoding::utf8_percent_encode(input, SET).to_string()
}

pub(super) fn build_magnet(hash: &str, name: &str, trackers: &[&str]) -> String {
    const DEFAULTS: [&str; 6] = [
        "udp://tracker.opentrackr.org:1337/announce",
        "udp://open.demonii.com:1337/announce",
        "udp://tracker.torrent.eu.org:451/announce",
        "udp://open.stealth.si:80/announce",
        "udp://exodus.desync.com:6969/announce",
        "udp://tracker.tiny-vps.com:6969/announce",
    ];
    let mut out = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        hash.to_ascii_lowercase(),
        encode(name)
    );
    let mut seen = std::collections::HashSet::new();
    for &tracker in trackers.iter().chain(&DEFAULTS) {
        if seen.insert(tracker) {
            out.push_str("&tr=");
            out.push_str(&encode(tracker));
        }
    }
    out
}
pub(super) fn date(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(value) = DateTime::parse_from_rfc3339(s).or_else(|_| DateTime::parse_from_rfc2822(s))
    {
        return Some(value.timestamp_millis());
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S UTC",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(t.and_utc().timestamp_millis());
        }
    }
    ["%Y-%m-%d", "%b %d, %Y", "%d %b %Y", "%m/%d/%Y"]
        .iter()
        .find_map(|fmt| {
            NaiveDate::parse_from_str(s, fmt)
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|t| t.and_utc().timestamp_millis())
        })
}

pub(super) fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (value, unit) = s.split_at(
        s.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
            .unwrap_or(s.len()),
    );
    let n = value.replace(',', "").parse::<f64>().ok()?;
    let factor = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        "kib" => 1024.,
        "mib" => 1048576.,
        "gib" => 1073741824.,
        "tib" => 1099511627776.,
        _ => return None,
    };
    ((n * factor) < u64::MAX as f64).then(|| (n * factor).round() as u64)
}

pub(super) fn decode(s: &str) -> String {
    html_escape::decode_html_entities(s).into_owned()
}
pub(super) fn strip_tags(s: &str) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]*>").unwrap());
    decode(&TAGS.replace_all(s, ""))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) fn first_magnet(s: &str) -> Option<String> {
    static MAGNET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\bhref\s*=\s*["'](magnet:\?[^"'<>]+)["']"#).unwrap());
    MAGNET
        .captures_iter(s)
        .map(|m| decode(&m[1]))
        .find(|m| magnet_hash(m).is_some())
}
pub(super) fn public_https(s: &str) -> bool {
    Url::parse(s).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str()
                .is_some_and(|h| !mgl_policy::network::is_non_public_host(h))
    })
}
pub(super) fn same_origin(base: &str, link: &str) -> Result<Url, Error> {
    let base = Url::parse(base).map_err(|_| Error::InvalidRequest)?;
    let url = base.join(link).map_err(|_| Error::Parse)?;
    if url.origin() != base.origin() || !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Blocked);
    }
    Ok(url)
}
