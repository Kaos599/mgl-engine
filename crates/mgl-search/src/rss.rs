//! Maglev v1.8 utils/search/providers/{nyaa,sukebei,showrss,acgrip,anirena}.
//! AniRena, Dmhy and Mikan derive from prajwalch/TorrentSearch (MIT).
//! Dmhy and Mikan use HTML tables, handled in topics.

use super::*;
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
mod tests;
mod topics;

const NYAA_TRACKER: &str = "http://nyaa.tracker.wf:7777/announce";

fn endpoint(id: &str, ctx: &Context<'_>) -> Result<Option<Url>, Error> {
    if ctx.limit == 0 || ctx.query.trim().is_empty() {
        return Ok(None);
    }
    let page = ctx.page.max(1);
    let category = ctx.category;
    let q = encode(ctx.query);
    let path = match id {
        "sukebei" | "zeromagnet" if ctx.hide_adult => return Ok(None),
        "nyaa" | "sukebei" => {
            let code = match (id, category) {
                ("nyaa", Category::Anime) => "1_0",
                ("nyaa", Category::Music) => "2_0",
                ("nyaa", Category::Books) => "3_0",
                ("nyaa", Category::Apps) => "6_0",
                ("nyaa", Category::Games) => "6_2",
                _ => "0_0",
            };
            format!("/?page=rss&f=0&c={code}&q={q}&p={page}")
        }
        "acgrip" if page > 1 => format!("/.xml?term={q}&page={page}"),
        "acgrip" => format!("/.xml?term={q}"),
        "showrss" | "anirena" if page > 1 => return Ok(None),
        "showrss" if !matches!(category, Category::All | Category::Tv) => return Ok(None),
        "showrss" => "/other/all.rss".to_owned(),
        "anirena" => format!("/rss?q={q}"),
        _ => match topics::path(id, &q, category, page)? {
            Some(path) => path,
            None => return Ok(None),
        },
    };
    let url = format!("{}{path}", ctx.base.trim_end_matches('/'));
    Url::parse(&url)
        .map(Some)
        .map_err(|_| Error::InvalidRequest)
}

// ShowRSS serves the same public feed for every query. Never cache user
// mirrors across clients. Keep only one response, then filter per caller.
static SHOW_FEED: Mutex<Option<(Instant, Arc<str>)>> = Mutex::new(None);

pub(super) async fn search(
    id: &str,
    ctx: &Context<'_>,
    client: &reqwest::Client,
) -> Result<Vec<Row>, Error> {
    let Some(url) = endpoint(id, ctx)? else {
        return Ok(Vec::new());
    };
    let shared = id == "showrss" && url.as_str() == "https://showrss.info/other/all.rss";
    if shared {
        let cached = SHOW_FEED.lock().unwrap().clone();
        if let Some((when, body)) = cached
            && when.elapsed() < Duration::from_secs(600)
        {
            return parse(id, ctx, &body);
        }
    }
    let body = fetch(client, Request::get(url)).await?;
    let rows = parse(id, ctx, &body)?;
    if shared {
        *SHOW_FEED.lock().unwrap() = Some((Instant::now(), body.into()));
    }
    Ok(rows)
}

fn text(item: Node<'_, '_>, key: &str) -> String {
    item.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(key))
        .map(|n| {
            n.children()
                .filter(Node::is_text)
                .filter_map(|child| child.text())
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .unwrap_or_default()
}

fn parse(id: &str, ctx: &Context<'_>, body: &str) -> Result<Vec<Row>, Error> {
    if !matches!(id, "nyaa" | "sukebei" | "showrss" | "acgrip" | "anirena") {
        return topics::parse(id, ctx, body);
    }
    let xml = Document::parse_with_options(
        body,
        ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Parse)?;
    let root = xml.root_element();
    if !matches!(root.tag_name().name(), "rss" | "channel") {
        return Err(Error::Parse);
    }
    let feed = root
        .children()
        .find(|n| n.has_tag_name("channel"))
        .unwrap_or(root);
    let query = if id == "showrss" {
        normalized(ctx.query)
    } else {
        String::new()
    };
    Ok(feed
        .children()
        .filter(|n| n.has_tag_name("item"))
        .filter_map(|item| {
            let mut row = match id {
                "nyaa" | "sukebei" => nyaa(id, ctx, item),
                "showrss" => show(item, &query),
                "acgrip" | "anirena" => deferred(id, ctx, item),
                _ => None,
            }?;
            row.published_at = date(&text(item, "pubDate"));
            Some(row)
        })
        .take(ctx.limit)
        .collect())
}

fn local_link(ctx: &Context<'_>, value: &str) -> Option<Url> {
    let url = same_origin(ctx.base, value).ok()?;
    (!value.trim().is_empty()).then_some(url)
}

fn numeric(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn nyaa(id: &str, ctx: &Context<'_>, item: Node<'_, '_>) -> Option<Row> {
    let name = text(item, "title");
    if name.is_empty() || (id == "sukebei" && ctx.hide_adult) {
        return None;
    }
    let hash = normalize_hash(&text(item, "infoHash"))?;
    let category = match text(item, "categoryId").as_str() {
        _ if id == "sukebei" => Some(Category::Adult),
        "" => None,
        "6_2" => Some(Category::Games),
        n if n.starts_with("6_") => Some(Category::Apps),
        n if n.starts_with("1_") => Some(Category::Anime),
        n if n.starts_with("2_") => Some(Category::Music),
        n if n.starts_with("3_") => Some(Category::Books),
        _ => Some(Category::Other),
    };
    let torrent_url = local_link(ctx, &text(item, "link")).filter(|url| {
        public_https(url.as_str())
            && url.query().is_none()
            && url.fragment().is_none()
            && url
                .path()
                .strip_prefix("/download/")
                .and_then(|p| p.strip_suffix(".torrent"))
                .is_some_and(numeric)
    });
    Some(Row {
        magnet: build_magnet(&hash, &name, &[NYAA_TRACKER]),
        info_hash: hash,
        name,
        category,
        size_bytes: parse_size(&text(item, "size")),
        seeders: text(item, "seeders").parse().ok(),
        leechers: text(item, "leechers").parse().ok(),
        detail_url: local_link(ctx, &text(item, "guid")).map(Into::into),
        torrent_url: torrent_url.map(Into::into),
        ..Default::default()
    })
}

pub(super) fn normalized(s: &str) -> String {
    s.nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect()
}

fn show(item: Node<'_, '_>, query: &str) -> Option<Row> {
    let title = text(item, "title");
    let raw = text(item, "raw_title");
    let name = if raw.is_empty() { &title } else { &raw };
    if query.trim().is_empty() || name.is_empty() {
        return None;
    }
    let haystack = normalized(&format!("{} {raw} {title}", text(item, "show_name")));
    if !query
        .split_whitespace()
        .all(|token| haystack.contains(token))
    {
        return None;
    }
    let link = text(item, "link");
    let linked_hash = magnet_hash(&link);
    let hash = normalize_hash(&text(item, "info_hash")).or_else(|| linked_hash.clone())?;
    let magnet = if link.starts_with("magnet:?") && linked_hash.as_ref() == Some(&hash) {
        link
    } else {
        build_magnet(&hash, name, &[])
    };
    Some(Row {
        name: name.clone(),
        info_hash: hash,
        magnet,
        category: Some(Category::Tv),
        ..Default::default()
    })
}

// Only a provider-specific identifier survives from the feed. Rebuild both
// detail and fetch URLs on the requested mirror, including its path prefix.
fn detail_path(id: &str, key: &str) -> Option<String> {
    match id {
        "acgrip" if numeric(key) => Some(format!("/t/{key}")),
        "zeromagnet"
            if !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!-_".contains(&b)) =>
        {
            Some(format!("/{key}"))
        }
        "anirena"
            if key.bytes().any(|b| b.is_ascii_hexdigit())
                && key.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') =>
        {
            Some(format!("/torrent/{key}"))
        }
        _ => None,
    }
}

fn deferred(id: &str, ctx: &Context<'_>, item: Node<'_, '_>) -> Option<Row> {
    let guid = text(item, "guid");
    let link = if id == "acgrip" && !guid.is_empty() {
        guid
    } else {
        text(item, "link")
    };
    let key = link
        .rsplit_once(if id == "acgrip" { "/t/" } else { "/torrent/" })?
        .1;
    let path = detail_path(id, key)?;
    let title = text(item, "title");
    let (name, category, size_bytes) = if id == "acgrip" {
        let size = text(item, "contentLength").parse().ok().or_else(|| {
            item.children()
                .find(|n| n.tag_name().name() == "content")?
                .attribute("fileSize")?
                .parse()
                .ok()
        });
        (decode(&title), Category::Anime, size)
    } else {
        let (label, name) = title
            .strip_prefix('[')
            .and_then(|t| t.split_once(']'))
            .unwrap_or(("", &title));
        let category = match label.to_ascii_lowercase().as_str() {
            s if s.starts_with("anime") => Category::Anime,
            s if s.starts_with("audio") || s.starts_with("music") => Category::Music,
            s if s.starts_with("manga") || s.starts_with("book") => Category::Books,
            s if s.starts_with("live action") => Category::Tv,
            _ => Category::Other,
        };
        let desc = text(item, "description");
        let size = desc
            .split_once("Size:")
            .and_then(|(_, tail)| parse_size(tail.split('|').next()?.trim()));
        (name.trim().to_owned(), category, size)
    };
    if name.is_empty() {
        return None;
    }
    Some(Row {
        name,
        info_hash: format!("{id}:{key}"),
        detail_url: Some(format!("{}{path}", ctx.base.trim_end_matches('/'))),
        category: Some(category),
        size_bytes,
        ..Default::default()
    })
}

pub(super) async fn resolve(
    id: &str,
    ctx: &Context<'_>,
    client: &reqwest::Client,
    row: &mut Row,
) -> Result<(), Error> {
    let (provider, key) = row.info_hash.split_once(':').ok_or(Error::Parse)?;
    if provider != id {
        return Err(Error::Parse);
    }
    let path = detail_path(id, key).ok_or(Error::Parse)?;
    let base = ctx.base.trim_end_matches('/');
    let (hash, trackers): (_, &[&str]) = match id {
        "acgrip" => {
            let url = same_origin(base, &format!("{base}{path}.torrent"))?;
            let hash = torrent_hash(client, url.clone()).await?;
            row.torrent_url = public_https(url.as_str()).then(|| url.into());
            (hash, &[])
        }
        "anirena" => {
            let url = same_origin(base, &format!("{base}{path}"))?;
            let detail = fetch(client, Request::get(url)).await?;
            (
                anirena_hash(&detail)?,
                &[
                    "udp://tracker-udp.anirena.com:80/announce",
                    "https://tracker.anirena.com/announce",
                ],
            )
        }
        "zeromagnet" if !ctx.hide_adult => {
            let url = same_origin(base, &format!("{base}{path}"))?;
            let detail = fetch(client, Request::get(url)).await?;
            let (hash, magnet) = topics::zero_magnet(&detail).ok_or(Error::Parse)?;
            row.info_hash = hash;
            row.magnet = magnet;
            return Ok(());
        }
        _ => return Err(Error::Unavailable),
    };
    row.magnet = build_magnet(&hash, &row.name, trackers);
    row.info_hash = hash;
    Ok(())
}

fn anirena_hash(detail: &str) -> Result<String, Error> {
    let hash =
        regex::Regex::new(r#"(?i)data-label=["']Info Hash[^"']*["'][^>]*>\s*([a-f0-9]{40})\s*<"#)
            .unwrap();
    hash.captures(detail)
        .and_then(|c| normalize_hash(&c[1]))
        .ok_or(Error::Parse)
}
