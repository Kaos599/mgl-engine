//! Jackett and Prowlarr requests and result selection from Maglev v1.8.
use super::*;
use std::collections::HashMap;

mod magnet;
#[cfg(test)]
mod tests;
mod xml;

fn decode(value: &str) -> Option<String> {
    // decodeURIComponent rejects malformed escapes. A forgiving decoder could
    // accidentally keep a stale key or admit a different tracker.
    if value.split('%').skip(1).any(|rest| {
        rest.as_bytes()
            .get(..2)
            .is_none_or(|s| !s.iter().all(u8::is_ascii_hexdigit))
    }) {
        return None;
    }
    percent_encoding::percent_decode_str(&value.replace('+', " "))
        .decode_utf8()
        .ok()
        .map(|s| s.into_owned())
}

fn code(category: Category) -> Option<u32> {
    Some(match category {
        Category::All => return None,
        Category::Movies => 2000,
        Category::Tv => 5000,
        Category::Music => 3000,
        Category::Apps => 4000,
        Category::Games => 4050,
        Category::Books => 7000,
        Category::Anime => 5070,
        Category::Other => 8000,
        Category::Adult => 6000,
    })
}

fn category(code: u32) -> Category {
    match code {
        5070 => Category::Anime,
        4050 | 1000..=1999 => Category::Games,
        2000..=2999 => Category::Movies,
        3000..=3999 => Category::Music,
        4000..=4999 => Category::Apps,
        5000..=5999 => Category::Tv,
        6000..=6999 => Category::Adult,
        7000..=7999 => Category::Books,
        _ => Category::Other,
    }
}

fn http_url(raw: &str) -> Option<Url> {
    if raw.contains('\\') || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (_, authority) = raw.split_once("://")?;
    if authority.is_empty() || authority.starts_with(['/', '?', '#']) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

// Strip a copied search before retaining the endpoint. Keep unrelated fields
// byte-for-byte, including any percent-encoding chosen by the indexer.
fn endpoint_parts(base: &str) -> Result<(Url, Vec<String>), Error> {
    let mut url = http_url(base.trim()).ok_or(Error::InvalidRequest)?;
    url.set_fragment(None);
    let mut pairs = Vec::new();
    for pair in url
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
    {
        let Some(name) = decode(pair.split('=').next().unwrap_or_default()) else {
            continue;
        };
        if !matches!(
            name.to_ascii_lowercase().as_str(),
            "apikey" | "t" | "q" | "cat" | "limit" | "offset"
        ) {
            pairs.push(pair.to_owned());
        }
    }
    url.set_query(None);
    Ok((url, pairs))
}

pub(super) fn address(base: &str) -> Result<String, Error> {
    let (url, pairs) = endpoint_parts(base)?;
    let mut out = url.as_str().trim_end_matches('/').to_owned();
    if !pairs.is_empty() {
        out.push('?');
        out.push_str(&pairs.join("&"));
    }
    Ok(out)
}

pub(super) fn request(ctx: &Context<'_>, key: &str) -> Result<Request, Error> {
    let offset = ctx
        .page
        .checked_sub(1)
        .and_then(|p| p.checked_mul(ctx.limit))
        .filter(|_| ctx.limit > 0)
        .ok_or(Error::InvalidRequest)?;
    let (mut url, mut pairs) = endpoint_parts(ctx.base)?;
    let path = url.path().trim_end_matches('/');
    let path = if path.to_ascii_lowercase().ends_with("/api") {
        path.to_owned()
    } else {
        format!("{path}/api")
    };
    url.set_path(&path);
    pairs.extend([
        "t=search".into(),
        format!("q={}", encode(ctx.query)),
        format!("apikey={}", encode(key)),
    ]);
    if let Some(code) = code(ctx.category) {
        pairs.push(format!("cat={code}"))
    }
    pairs.push(format!("limit={}", ctx.limit));
    pairs.push(format!("offset={offset}"));
    url.set_query(Some(&pairs.join("&")));
    Ok(Request::get(url))
}

#[derive(Default)]
struct Item {
    tags: HashMap<String, Vec<String>>,
    attrs: HashMap<String, Vec<String>>,
    enclosures: Vec<Enclosure>,
}

struct Enclosure {
    url: String,
    mime: String,
    length: Option<u64>,
}

impl Enclosure {
    fn untyped(&self) -> bool {
        matches!(self.mime.as_str(), "" | "application/octet-stream")
    }
}

impl Item {
    fn tag(&self, key: &str) -> Option<&str> {
        self.tags.get(key)?.first().map(String::as_str)
    }

    fn values(&self, key: &str) -> impl Iterator<Item = &str> {
        self.attrs
            .get(key)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    fn number(&self, key: &str) -> Option<u64> {
        self.values(key).next()?.trim().parse().ok()
    }

    fn privacy(&self) -> Policy {
        let mut public = self.tags.contains_key("type");
        for marker in self.tags.get("type").into_iter().flatten() {
            match marker.trim().to_ascii_lowercase().as_str() {
                "private" | "semi-private" => return Policy::Private,
                "public" => (),
                _ => public = false,
            }
        }
        for flag in self.values("private") {
            match flag.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" => return Policy::Private,
                "0" | "false" | "no" => (),
                _ => public = false,
            }
        }
        if public {
            Policy::Public
        } else {
            Policy::Unknown
        }
    }

    fn enclosure_size(&self, source: Option<&str>) -> Option<u64> {
        // Stop at the highest matching tier. Two candidates in that tier are ambiguous.
        for tier in 0..4 {
            let mut sizes = self
                .enclosures
                .iter()
                .filter(|e| {
                    !e.url.is_empty()
                        && match tier {
                            0 => Some(e.url.as_str()) == source,
                            1 => magnet::is_magnet(&e.url),
                            2 => e.mime == "application/x-bittorrent",
                            _ => self.enclosures.len() == 1 && e.untyped(),
                        }
                })
                .filter_map(|e| e.length);
            if let Some(size) = sizes.next() {
                return sizes.next().is_none().then_some(size);
            }
        }
        None
    }

    fn torrent_link(&self, ctx: &Context<'_>, policy: Policy) -> Option<String> {
        let typed = self
            .enclosures
            .iter()
            .filter(|e| e.mime == "application/x-bittorrent")
            .map(|e| e.url.as_str());
        let lone = self
            .enclosures
            .first()
            .filter(|e| self.enclosures.len() == 1 && e.untyped())
            .map(|e| e.url.as_str());
        let link = self.tag("link").filter(|s| {
            s.split(['?', '#'])
                .next()
                .is_some_and(|p| p.to_ascii_lowercase().ends_with(".torrent"))
        });
        let (raw, url) = typed
            .chain(lone)
            .chain(link)
            .find_map(|raw| Some((raw, http_url(raw)?)))?;
        let own = policy == Policy::Private
            && http_url(ctx.base).is_some_and(|base| base.origin() == url.origin());
        (own || public_https(raw)).then(|| raw.split('#').next().unwrap_or_default().to_owned())
    }

    fn row(&self, ctx: &Context<'_>) -> Option<Row> {
        let name = self.tag("title").filter(|n| !n.is_empty())?;
        let mut policy = self.privacy();
        let mut codes = self
            .values("category")
            .filter_map(|s| s.trim().parse::<u32>().ok());
        let first = codes.next();
        let category = first
            .filter(|n| n % 1000 != 0)
            .or_else(|| codes.find(|n| n % 1000 != 0))
            .or(first)
            .map(category);
        if ctx.hide_adult && category == Some(Category::Adult) && policy < Policy::Unknown {
            return None;
        }
        let candidates = self
            .values("magneturl")
            .chain(
                self.tags
                    .get("link")
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            )
            .chain(self.enclosures.iter().map(|e| e.url.as_str()));
        let magnets: Vec<_> = candidates
            .filter(|s| magnet::is_magnet(s))
            .map(magnet::read)
            .collect();
        let mut hashes = self.values("infohash");
        let declared = hashes.next().and_then(normalize_hash);
        let first_magnet = magnets.first().and_then(Option::as_ref);
        let hash = declared
            .as_deref()
            .or_else(|| first_magnet.map(|m| m.hash.as_str()))?;
        let conflict = hashes.any(|h| normalize_hash(h).as_deref() != Some(hash))
            || magnets
                .iter()
                .any(|m| m.as_ref().is_none_or(|m| m.hash != hash));
        // A private declaration must still outrank public duplicates even if
        // none of the supplied magnets can safely identify the torrent.
        if conflict && (policy != Policy::Private || declared.is_none()) {
            return None;
        }
        let tracked = magnets
            .iter()
            .flatten()
            .find(|m| !conflict && m.first_tracker.is_some());
        let selected = if policy == Policy::Private {
            tracked
        } else {
            tracked.or(first_magnet)
        };
        let mut torrent_url = None;
        let magnet = match policy {
            Policy::Private => {
                if let Some(tracker) = tracked.and_then(|m| m.first_tracker.as_deref()) {
                    format!(
                        "magnet:?xt=urn:btih:{hash}&tr={}&x.maglev.private=1",
                        encode(tracker)
                    )
                } else {
                    torrent_url = self.torrent_link(ctx, policy);
                    String::new()
                }
            }
            Policy::Unknown => {
                torrent_url = self.torrent_link(ctx, policy);
                let mut uri = selected.map_or_else(
                    || format!("magnet:?xt=urn:btih:{hash}&dn={}", encode(name)),
                    |m| m.uri.clone(),
                );
                uri.push_str("&x.maglev.private=unknown");
                uri
            }
            Policy::Public | Policy::Supplied => {
                if tracked.is_some() {
                    policy = Policy::Supplied;
                }
                selected.map_or_else(|| build_magnet(hash, name, &[]), |m| m.uri.clone())
            }
        };
        let seeders = self.number("seeders");
        let leechers = self
            .number("leechers")
            .or_else(|| Some(self.number("peers")?.saturating_sub(seeders.unwrap_or(0))));
        let size_bytes = self
            .number("size")
            .or_else(|| self.tag("size")?.parse().ok())
            .or_else(|| self.enclosure_size(selected.map(|m| m.source)));
        let detail_url = self
            .tag("comments")
            .or_else(|| self.tag("guid"))
            .filter(|s| http_url(s).is_some())
            .map(str::to_owned);
        Some(Row {
            name: name.to_owned(),
            info_hash: hash.to_owned(),
            policy,
            magnet,
            torrent_url,
            size_bytes,
            seeders,
            leechers,
            category,
            detail_url,
            published_at: self.tag("pubdate").and_then(date),
            ..Default::default()
        })
    }
}

pub(super) fn parse(ctx: &Context<'_>, body: &str) -> Result<Vec<Row>, Error> {
    let mut rows = Vec::new();
    xml::read(body, |item| {
        if rows.len() < ctx.limit
            && let Some(row) = item.row(ctx)
        {
            rows.push(row)
        }
    })?;
    Ok(rows)
}
