use super::*;
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

pub(super) fn parse(id: &str, data: &Value, ctx: &Context<'_>) -> Result<Vec<Row>, Error> {
    let rows = match id {
        "knaben" => array(&data["hits"])?,
        "archive" => array(&data["response"]["docs"])?,
        "torrentscsv" | "bangumimoe" => array(&data["torrents"])?,
        "tpb" => array(data)?,
        "eztv" if data.is_object() && data.get("torrents").is_none() => return Ok(vec![]),
        "eztv" => array(&data["torrents"])?,
        "yts" => return yts(data, ctx.limit),
        "subsplease" => return subsplease(data, ctx.limit),
        "nekobt" => array(&data["data"]["results"])?,
        "btsow" => array(&data["data"])?,
        _ => return Err(Error::Unavailable),
    };
    Ok(rows
        .iter()
        .filter_map(|r| match id {
            "knaben" => knaben(r, ctx),
            "archive" => archive(r, ctx.base),
            "torrentscsv" => Some(Row {
                size_bytes: integer(&r["size_bytes"]),
                seeders: integer(&r["seeders"]),
                leechers: integer(&r["leechers"]),
                published_at: seconds(&r["created_unix"]),
                ..torrent(
                    normalize_hash(text(&r["infohash"])?)?,
                    text(&r["name"])?,
                    Some(Category::Other),
                    &[],
                )
            }),
            "tpb" => tpb(r, ctx),
            "eztv" => eztv(r),
            "nekobt" => nekobt(r, ctx.base),
            "bangumimoe" => bangumimoe(r, ctx.base),
            "btsow" => btsow(r, ctx.base),
            _ => None,
        })
        .take(ctx.limit)
        .collect())
}

pub(super) fn torrent(
    hash: String,
    name: &str,
    category: Option<Category>,
    trackers: &[&str],
) -> Row {
    Row {
        magnet: build_magnet(&hash, name, trackers),
        name: name.to_owned(),
        info_hash: hash,
        category,
        ..Default::default()
    }
}

fn seconds(v: &Value) -> Option<i64> {
    i64::try_from(integer(v).filter(|n| *n != 0)?)
        .ok()?
        .checked_mul(1000)
}

fn knaben(r: &Value, ctx: &Context<'_>) -> Option<Row> {
    let name = text(&r["title"])?;
    let category = KNABEN.iter().find_map(|&(cat, bucket)| {
        (integer(&r["categoryId"][0])? / 1_000_000 == bucket).then_some(cat)
    });
    if ctx.hide_adult && category == Some(Category::Adult) {
        return None;
    }
    let supplied = text(&r["magnetUrl"]).filter(|m| m.starts_with("magnet:?"));
    let from_magnet = supplied.and_then(magnet_hash);
    let hash = text(&r["hash"])
        .and_then(normalize_hash)
        .or_else(|| from_magnet.clone())?;
    // Preserve a provider magnet only if it names the advertised torrent.
    let magnet = supplied
        .filter(|_| from_magnet.as_ref() == Some(&hash))
        .map(str::to_owned)
        .unwrap_or_else(|| build_magnet(&hash, name, &[]));
    Some(Row {
        name: name.to_owned(),
        info_hash: hash,
        magnet,
        category,
        size_bytes: integer(&r["bytes"]),
        seeders: integer(&r["seeders"]),
        leechers: integer(&r["peers"]),
        published_at: text(&r["date"]).and_then(date),
        detail_url: https(&r["details"]),
        ..Default::default()
    })
}

fn first(mut value: &Value) -> Option<&str> {
    while let Some(a) = value.as_array() {
        value = a.first()?;
    }
    text(value)
}

fn archive(r: &Value, base: &str) -> Option<Row> {
    let hash = normalize_hash(first(&r["btih"])?)?;
    let id = first(&r["identifier"])?;
    if id == "." || id == ".." || id.contains(['/', '\\']) {
        return None;
    }
    let category = match first(&r["mediatype"]) {
        Some("movies") => Category::Movies,
        Some("audio" | "etree") => Category::Music,
        Some("texts") => Category::Books,
        Some("software") => Category::Apps,
        _ => Category::Other,
    };
    let mut row = torrent(
        hash,
        first(&r["title"]).unwrap_or(id),
        Some(category),
        &[
            "http://bt1.archive.org:6969/announce",
            "http://bt2.archive.org:6969/announce",
        ],
    );
    let id = encode(id);
    let web_seed = "https://archive.org/download/";
    row.magnet.push_str(&format!("&ws={}", encode(web_seed)));
    row.torrent_url = Some(format!("{web_seed}{id}/{id}_archive.torrent"));
    row.detail_url = Some(format!("{}/details/{id}", base.trim_end_matches('/')));
    row.size_bytes = integer(&r["item_size"]);
    row.published_at = first(&r["publicdate"]).and_then(date);
    Some(row)
}

fn tpb(r: &Value, ctx: &Context<'_>) -> Option<Row> {
    let id = identifier(&r["id"])?;
    if id == "0" {
        return None;
    }
    if ctx.trusted_only
        && !matches!(
            text(&r["status"])?.to_ascii_lowercase().as_str(),
            "vip" | "trusted" | "helper" | "moderator" | "supermod" | "admin"
        )
    {
        return None;
    }
    let category = integer(&r["category"]).map(|code| match code {
        100..=199 => Category::Music,
        205 | 208 => Category::Tv,
        200..=299 => Category::Movies,
        300..=399 => Category::Apps,
        400..=499 => Category::Games,
        500..=599 => Category::Adult,
        601 => Category::Books,
        _ => Category::Other,
    });
    if ctx.hide_adult && category == Some(Category::Adult) {
        return None;
    }
    Some(Row {
        size_bytes: integer(&r["size"]),
        seeders: integer(&r["seeders"]),
        leechers: integer(&r["leechers"]),
        published_at: seconds(&r["added"]),
        detail_url: Some(format!(
            "https://thepiratebay.org/description.php?id={}",
            encode(&id)
        )),
        ..torrent(
            normalize_hash(text(&r["info_hash"])?)?,
            &decode(text(&r["name"])?),
            category,
            &[],
        )
    })
}

fn yts(data: &Value, limit: usize) -> Result<Vec<Row>, Error> {
    if text(&data["status"]).is_some_and(|status| status != "ok") {
        return Err(Error::Indexer);
    }
    if !data["data"].is_object() {
        return Err(Error::Parse);
    }
    let movies = &data["data"]["movies"];
    if movies.is_null() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for movie in array(movies)? {
        let Some(title) = text(&movie["title_long"]).or_else(|| text(&movie["title"])) else {
            continue;
        };
        let Some(torrents) = movie["torrents"].as_array() else {
            continue;
        };
        let mut counts = HashMap::new();
        for t in torrents {
            *counts.entry(text(&t["quality"])).or_insert(0usize) += 1;
        }
        for t in torrents {
            let Some(hash) = text(&t["hash"]).and_then(normalize_hash) else {
                continue;
            };
            let quality = text(&t["quality"]);
            let kind = text(&t["type"]).filter(|_| counts[&quality] > 1);
            let name = [Some(title), quality, kind]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            out.push(Row {
                size_bytes: integer(&t["size_bytes"]),
                seeders: integer(&t["seeds"]),
                leechers: integer(&t["peers"]),
                published_at: seconds(&t["date_uploaded_unix"]),
                detail_url: https(&movie["url"]),
                torrent_url: https(&t["url"]),
                ..torrent(
                    hash,
                    &name,
                    Some(Category::Movies),
                    &["udp://glotorrents.pw:6969/announce"],
                )
            });
            if out.len() == limit {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

// Magnet parameters use encodeURIComponent. Preserve literal '+' in names.
fn param(magnet: &str, key: &str) -> Option<String> {
    let value = magnet
        .split_once('?')?
        .1
        .split('&')
        .filter_map(|part| part.split_once('='))
        .find(|(k, v)| *k == key && !v.is_empty())?
        .1;
    if value.as_bytes().iter().enumerate().any(|(i, b)| {
        *b == b'%'
            && !value
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    }) {
        return None;
    }
    Some(percent_decode_str(value).decode_utf8().ok()?.into_owned())
}

fn eztv(r: &Value) -> Option<Row> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[ez[^\]]*\]\s*$").unwrap());
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+EZTV$").unwrap());
    let dn = text(&r["magnet_url"]).and_then(|m| param(m, "dn"));
    let name = dn
        .as_deref()
        .map(|s| TAG.replace(s, ""))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| Some(TITLE.replace(text(&r["title"])?, "")))?;
    if name.trim().is_empty() {
        return None;
    }
    Some(Row {
        size_bytes: integer(&r["size_bytes"]),
        seeders: integer(&r["seeds"]),
        leechers: integer(&r["peers"]),
        published_at: seconds(&r["date_released_unix"]),
        detail_url: https(&r["episode_url"]),
        torrent_url: https(&r["torrent_url"]),
        ..torrent(
            normalize_hash(text(&r["hash"])?)?,
            name.trim(),
            Some(Category::Tv),
            &[],
        )
    })
}

const NYAA: &str = "http://nyaa.tracker.wf:7777/announce";

fn subsplease(data: &Value, limit: usize) -> Result<Vec<Row>, Error> {
    if data.is_array() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for entry in data.as_object().ok_or(Error::Parse)?.values() {
        let Some(downloads) = entry["downloads"].as_array() else {
            continue;
        };
        let published_at = text(&entry["release_date"]).and_then(date);
        for d in downloads {
            let Some(magnet) = text(&d["magnet"]) else {
                continue;
            };
            let Some(hash) = magnet_hash(magnet) else {
                continue;
            };
            let name = param(magnet, "dn").or_else(|| {
                Some(format!(
                    "[SubsPlease] {} - {} ({}p)",
                    text(&entry["show"])?,
                    identifier(&entry["episode"])?,
                    identifier(&d["res"])?
                ))
            });
            let Some(name) = name else { continue };
            out.push(Row {
                published_at,
                size_bytes: param(magnet, "xl").and_then(|size| size.parse().ok()),
                detail_url: Some("https://subsplease.org/shows/".to_owned()),
                ..torrent(hash, &name, Some(Category::Anime), &[NYAA])
            });
            if out.len() == limit {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

// Adapted via Maglev from prajwalch/TorrentSearch (MIT), NekoBT, BangumiMoe and Btsow.
fn nekobt(r: &Value, base: &str) -> Option<Row> {
    for flag in ["deleted", "hidden", "waiting_approve"] {
        if !matches!(&r[flag], Value::Null | Value::Bool(false)) && r[flag].as_u64() != Some(0) {
            return None;
        }
    }
    Some(Row {
        size_bytes: integer(&r["filesize"]),
        seeders: integer(&r["seeders"]),
        leechers: integer(&r["leechers"]),
        published_at: r["uploaded_at"].as_i64(),
        detail_url: identifier(&r["id"])
            .map(|id| format!("{}/torrents/{}", base.trim_end_matches('/'), encode(&id))),
        ..torrent(
            normalize_hash(text(&r["infohash"])?)?,
            text(&r["title"])?,
            Some(Category::Anime),
            &[
                "https://tracker.nekobt.to/api/tracker/public/announce",
                NYAA,
            ],
        )
    })
}

fn bangumimoe(r: &Value, base: &str) -> Option<Row> {
    let hash = text(&r["infoHash"])
        .and_then(normalize_hash)
        .or_else(|| magnet_hash(text(&r["magnet"])?))?;
    Some(Row {
        size_bytes: integer(&r["size"]).or_else(|| parse_size(text(&r["size"])?)),
        seeders: integer(&r["seeders"]),
        leechers: integer(&r["leechers"]),
        published_at: text(&r["publish_time"]).and_then(date),
        detail_url: identifier(&r["_id"])
            .map(|id| format!("{}/torrent/{}", base.trim_end_matches('/'), encode(&id))),
        ..torrent(
            hash,
            text(&r["title"])?,
            Some(Category::Anime),
            &["https://tr.bangumi.moe:9696/announce", NYAA],
        )
    })
}

fn btsow(r: &Value, base: &str) -> Option<Row> {
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</?em>|[\x{200B}-\x{200D}\x{FEFF}]").unwrap());
    let hash = normalize_hash(text(&r["hash"])?)?;
    let name = TAGS.replace_all(text(&r["name"])?, "");
    if name.trim().is_empty() {
        return None;
    }
    Some(Row {
        size_bytes: integer(&r["size"]),
        detail_url: Some(format!(
            "{}/magnet/detail/{hash}",
            base.trim_end_matches('/')
        )),
        ..torrent(hash, name.trim(), Some(Category::Other), &[])
    })
}
