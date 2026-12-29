//! General HTML providers from Maglev v1.8 utils/search/providers. The eight
//! sources other than U3C3 are adaptations of prajwalch/TorrentSearch (MIT).
use super::*;
use reqwest::Client;
use std::collections::HashSet;
use time::OffsetDateTime;

macro_rules! re {
    ($pat:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(concat!("(?is)", $pat)).expect("valid provider regex")
        });
        &*RE
    }};
}

fn first<'a>(pattern: &regex::Regex, s: &'a str) -> Option<&'a str> {
    Some(pattern.captures(s)?.get(1)?.as_str())
}

mod adult;
mod dates;
mod tables;
#[cfg(test)]
mod tests;

const DOWNLOAD_CATEGORIES: [(Category, u8); 8] = [
    (Category::Anime, 1),
    (Category::Books, 2),
    (Category::Games, 3),
    (Category::Movies, 4),
    (Category::Music, 5),
    (Category::Apps, 7),
    (Category::Tv, 8),
    (Category::Other, 9),
];

fn adult_only(id: &str) -> bool {
    matches!(id, "mypornclub" | "xxxclub" | "xxxtracker" | "u3c3")
}

fn search_url(id: &str, ctx: &Context<'_>, home: &str) -> Result<Url, Error> {
    use Category::*;
    let term = ctx.query.trim();
    let q = encode(term);
    let page = ctx.page;
    let cat = ctx.category;
    let suffix = |prefix: &str| {
        if page > 1 {
            format!("{prefix}{page}")
        } else {
            String::new()
        }
    };
    let path = match id {
        "limetorrents" => {
            let section = match cat {
                Apps => "applications".to_owned(),
                All | Adult | Books => "all".to_owned(),
                _ => format!("{cat:?}").to_ascii_lowercase(),
            };
            format!("/search/{section}/{q}/seeds/{page}/")
        }
        "torrentdownloads" => {
            let number = DOWNLOAD_CATEGORIES
                .iter()
                .find(|(c, _)| *c == cat)
                .map_or(0, |(_, n)| *n);
            format!("/search/?s_cat={number}&search={q}")
        }
        "torrentdownload" => format!("/search?q={q}{}", suffix("&p=")),
        "therarbg" => {
            let section = if matches!(cat, All | Adult) {
                String::new()
            } else {
                format!(":category:{cat:?}")
            };
            format!("/get-posts/keywords:{q}{section}/")
        }
        "ext" => {
            let number = [Movies, Tv, Music, Games, Apps, Books, Anime, Other]
                .iter()
                .position(|&c| c == cat);
            let section = number.map_or_else(String::new, |i| format!("cat={}&", i + 1));
            format!("/browse/?{section}q={q}")
        }
        "mypornclub" => {
            let slug = encode(&term.split_whitespace().collect::<Vec<_>>().join("-"));
            format!("/s/{slug}/seeders{}", suffix("/"))
        }
        "xxxclub" => format!("/torrents/search/all/{q}"),
        "xxxtracker" => {
            let offset = if page > 1 {
                format!("&page={}", page - 1)
            } else {
                String::new()
            };
            format!("/b.php?search={q}{offset}")
        }
        "u3c3" => {
            let field = first(
                re!(r#"(?m)^[ \t]*var\s+nmefafej\s*=\s*"([a-z0-9]+)""#),
                home,
            )
            .ok_or(Error::Parse)?;
            let prefix = if page > 1 {
                format!("p={page}&")
            } else {
                String::new()
            };
            format!("/?{prefix}search2={field}&search={q}")
        }
        _ => return Err(Error::Unavailable),
    };
    same_origin(
        ctx.base,
        &format!("{}{}", ctx.base.trim_end_matches('/'), path),
    )
}

pub(super) async fn search(
    id: &str,
    ctx: &Context<'_>,
    client: &Client,
) -> Result<Vec<Row>, Error> {
    if ctx.hide_adult && adult_only(id) {
        return Ok(Vec::new());
    }
    let home = if id == "u3c3" {
        let root = same_origin(ctx.base, &format!("{}/", ctx.base.trim_end_matches('/')))?;
        fetch(client, Request::get(root)).await?
    } else {
        String::new()
    };
    let url = search_url(id, ctx, &home)?;
    let body = fetch(client, Request::get(url)).await?;
    parse(id, ctx, &body, millis(OffsetDateTime::now_utc()))
}

fn parse(id: &str, ctx: &Context<'_>, body: &str, now: i64) -> Result<Vec<Row>, Error> {
    if !re!(r"<(?:html|body|div|table|ul|tr)\b").is_match(body) {
        return Err(Error::Parse);
    }
    if (ctx.hide_adult && adult_only(id)) || ctx.limit == 0 {
        return Ok(Vec::new());
    }
    let (body, split) = match id {
        "torrentdownloads" => (
            body.rsplit_once("class=\"inner_container\"")
                .map_or("", |(_, s)| s),
            re!(r#"<div class="grey_bar3"#),
        ),
        "ext" => (
            re!(r"<table[^>]*search-table")
                .find(body)
                .map_or("", |m| &body[m.start()..]),
            re!(r"<tr[\s>]"),
        ),
        "xxxclub" => (
            re!(r#"<div class="(?:browsetableinside|divtableinside)""#)
                .find(body)
                .map_or("", |m| &body[m.start()..]),
            re!(r"<li>"),
        ),
        "mypornclub" => (body, re!(r"<div class='torrent_element'>")),
        "u3c3" => (body, re!(r"<tr\b[^>]*>")),
        _ => (body, re!(r"<tr[\s>]")),
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in split.split(body).skip(1) {
        let row = match id {
            "limetorrents" | "torrentdownload" => tables::hash_in_link(id, part, ctx, now),
            "torrentdownloads" => tables::downloads(part, ctx),
            "therarbg" => tables::rarbg(part, ctx),
            "ext" => tables::ext(part, ctx),
            "mypornclub" => adult::club(part, ctx, now),
            "xxxclub" => adult::details(part, ctx),
            "xxxtracker" => adult::tracker(part, ctx),
            "u3c3" => adult::u3c3(part, ctx),
            _ => return Err(Error::Unavailable),
        };
        let Some(row) = row else { continue };
        if row.name.is_empty()
            || (ctx.hide_adult && row.category == Some(Category::Adult))
            || (id == "torrentdownload"
                && ctx.category != Category::All
                && row.category != Some(ctx.category))
            || (id == "u3c3" && !seen.insert(row.info_hash.clone()))
        {
            continue;
        }
        out.push(row);
        if out.len() == ctx.limit {
            break;
        }
    }
    Ok(out)
}

fn detail(ctx: &Context<'_>, link: &str) -> Option<String> {
    same_origin(ctx.base, &decode(link)).ok().map(Into::into)
}

fn cells(s: &str) -> Vec<String> {
    re!(r"<td\b[^>]*>(.*?)</td>")
        .captures_iter(s)
        .map(|m| strip_tags(&m[1]))
        .collect()
}

fn number(s: &str) -> Option<u64> {
    s.trim().replace(',', "").parse().ok()
}

fn ext_form(detail: &str, expected: &str, seconds: i64) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let id = first(
        re!(r#"<a[^>]*detail-magnet-link[^>]*data-id="([0-9]+)""#),
        detail,
    )
    .or_else(|| {
        first(
            re!(r#"<a[^>]*data-id="([0-9]+)"[^>]*detail-magnet-link"#),
            detail,
        )
    })
    .filter(|id| Some(*id) == expected.strip_prefix("ext:"))
    .ok_or(Error::Parse)?;
    let session = first(
        re!(r#"<meta\s+name="csrf-token"\s+content="([^"]+)""#),
        detail,
    )
    .or_else(|| {
        first(
            re!(r#"<meta\s+content="([^"]+)"\s+name="csrf-token""#),
            detail,
        )
    })
    .ok_or(Error::Parse)?;
    let page = first(re!(r"window\.pageToken\s*=\s*'([^']+)'"), detail).ok_or(Error::Parse)?;
    // The service calls this field hmac, but specifies plain SHA-256.
    let digest = Sha256::digest(format!("{id}|{seconds}|{page}"));
    Ok(format!(
        "torrent_id={id}&download_type=magnet&timestamp={seconds}&hmac={digest:x}&sessid={}",
        encode(session)
    ))
}

fn detail_magnet(body: &str) -> Option<String> {
    first(re!(r#"href=['"](magnet:\?[^'"]+)['"]"#), body).map(decode)
}

pub(super) async fn resolve(
    id: &str,
    ctx: &Context<'_>,
    client: &Client,
    row: &mut Row,
) -> Result<(), Error> {
    if !matches!(
        id,
        "therarbg" | "torrentdownloads" | "mypornclub" | "xxxclub" | "ext"
    ) {
        return Err(Error::Unavailable);
    }
    if ctx.hide_adult && adult_only(id) {
        return Err(Error::Blocked);
    }
    let url = same_origin(ctx.base, row.detail_url.as_deref().ok_or(Error::Parse)?)?;
    let body = fetch(client, Request::get(url)).await?;
    let magnet = if id == "ext" {
        let form = ext_form(
            &body,
            &row.info_hash,
            OffsetDateTime::now_utc().unix_timestamp(),
        )?;
        let url = same_origin(ctx.base, "/ajax/getTorrentMagnet.php")?;
        let response = fetch_form(client, url, form).await?;
        let json: serde_json::Value = serde_json::from_str(&response).map_err(|_| Error::Parse)?;
        json["url"].as_str().ok_or(Error::Parse)?.to_owned()
    } else {
        detail_magnet(&body).ok_or(Error::Parse)?
    };
    let hash = magnet_hash(&magnet).ok_or(Error::Parse)?;
    if normalize_hash(&row.info_hash).is_some_and(|h| h != hash) {
        return Err(Error::Parse);
    }
    row.info_hash = hash;
    row.magnet = magnet;
    Ok(())
}
