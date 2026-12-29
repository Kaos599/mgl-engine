//! Maglev v1.8 HTML listings and on-demand resolution of their detail pages.
//! Regional, book and game adapters derive from TorrentSearch (see NOTICE).
use super::*;
use Category::*;
use regex::Regex;
use reqwest::Client;

macro_rules! re {
    ($s:literal) => {{
        static RE: std::sync::LazyLock<Regex> =
            std::sync::LazyLock::new(|| Regex::new(concat!("(?is)", $s)).unwrap());
        &*RE
    }};
}
fn one<'a>(re: &Regex, s: &'a str) -> Option<&'a str> {
    Some(re.captures(s)?.get(1)?.as_str())
}

fn path(id: &str, ctx: &Context<'_>) -> Result<String, Error> {
    let q = encode(ctx.query);
    let p = ctx.page;
    let c = ctx.category;
    Ok(match id {
        "linuxtracker" => format!("/torrents/?q={q}"),
        "bitsearch" => format!("/search?q={q}&sort=seeders&page={p}"),
        "distrowatch" => "/dwres.php?resource=bittorrent".into(),
        "x1337" => match c {
            All => format!("/search/{q}/{p}/"),
            _ => {
                let segment = match c {
                    Books => "Other".into(),
                    Tv => "TV".into(),
                    _ => format!("{c:?}"),
                };
                format!("/category-search/{q}/{segment}/{p}/")
            }
        },
        "blueroms" => format!("/search?g=0&p=0&q={q}"),
        "fitgirl" | "audiobookbay" if p > 1 => format!("/page/{p}/?s={q}"),
        "fitgirl" | "audiobookbay" => format!("/?s={q}"),
        "rutor" => {
            let code = match c {
                Movies => 1,
                Music => 2,
                Other => 3,
                Tv => 4,
                Games => 8,
                Apps => 9,
                Anime => 10,
                Books => 11,
                _ => 0,
            };
            format!("/search/{}/{code}/010/2/{q}", p - 1)
        }
        "megapeer" => {
            let code = match c {
                Movies => 80,
                Music => 94,
                Other => 59,
                Tv => 6,
                Games => 28,
                Apps => 29,
                Books => 52,
                _ => 0,
            };
            format!("/browse.php?search={q}&age=&cat={code}&stype=0&sort=0&ascdesc=0")
        }
        "oxtorrent" | "torrent9" => {
            let slug = match c {
                Apps => "/logiciels",
                Books => "/ebook",
                Games => "/jeux-pc",
                Movies => "/films",
                Music => "/musique",
                Tv => "/series",
                _ => "",
            };
            if id == "torrent9" {
                format!("/search_torrent{slug}/{q}.html")
            } else {
                format!("/recherche{slug}/{q}")
            }
        }
        _ => return Err(Error::Unavailable),
    })
}
pub(super) async fn search(
    id: &str,
    ctx: &Context<'_>,
    client: &Client,
) -> Result<Vec<Row>, Error> {
    if ctx.page > 1
        && !matches!(
            id,
            "bitsearch" | "x1337" | "fitgirl" | "audiobookbay" | "rutor"
        )
    {
        return Ok(vec![]);
    }
    let url = Url::parse(&format!("{}{}", ctx.base, path(id, ctx)?))
        .map_err(|_| Error::InvalidRequest)?;
    let body = fetch(client, Request::get(url)).await?;
    parse(id, ctx, &body)
}
pub(super) async fn resolve(
    id: &str,
    ctx: &Context<'_>,
    client: &Client,
    row: &mut Row,
) -> Result<(), Error> {
    if id == "distrowatch" {
        let file = row
            .info_hash
            .strip_prefix("distrowatch:")
            .ok_or(Error::Unavailable)?;
        let url = same_origin(
            ctx.base,
            &format!("{}/dwres/torrents/{}", ctx.base, encode(file)),
        )?;
        let (hash, bytes) = torrent_bytes(client, url.clone()).await?;
        let meta = librqbit_core::torrent_metainfo::torrent_from_bytes(&bytes)
            .map_err(|_| Error::Parse)?;
        if meta.info.data.private {
            return Err(Error::Blocked);
        }
        let trackers = meta
            .iter_announce()
            .filter_map(|s| std::str::from_utf8(s.as_ref()).ok())
            .take(8)
            .collect::<Vec<_>>();
        row.magnet = build_magnet(&hash, &row.name, &trackers);
        row.info_hash = hash;
        row.torrent_url = Some(url.into());
        return Ok(());
    }
    let url = same_origin(
        ctx.base,
        row.detail_url.as_deref().ok_or(Error::Unavailable)?,
    )?;
    let body = fetch(client, Request::get(url)).await?;
    row.magnet = detail(id, &body, &row.name).ok_or(Error::Parse)?;
    row.info_hash = magnet_hash(&row.magnet).ok_or(Error::Parse)?;
    Ok(())
}

fn detail(id: &str, body: &str, name: &str) -> Option<String> {
    if id == "audiobookbay" {
        let raw = one(
            re!(r"Info Hash:\s*</td>\s*<td>\s*([0-9A-Za-z]+)\s*</td>"),
            body,
        )?;
        return Some(build_magnet(&normalize_hash(raw)?, name, &[]));
    }
    if id == "blueroms"
        && let Some(button) = re!(r#"<button[^>]*id="magnet-button"[^>]*>"#).find(body)
        && let Some(data) = one(re!(r#"data-link="([^"]+)"#), button.as_str())
        && let Ok(bytes) = data_encoding::BASE64.decode(data.as_bytes())
        && let Ok(magnet) = String::from_utf8(bytes)
        && magnet_hash(&magnet).is_some()
    {
        return Some(magnet);
    }
    first_magnet(body)
}

fn parse(id: &str, ctx: &Context<'_>, body: &str) -> Result<Vec<Row>, Error> {
    if !re!(r"<(?:html|body|article|div|table|tr)\b").is_match(body)
        || id == "distrowatch" && !body.contains("class=\"torrent\"")
    {
        return Err(Error::Parse);
    }
    let split = match id {
        "fitgirl" => re!(r"<article\b"),
        "audiobookbay" => re!(r#"<div class="post">"#),
        "blueroms" => re!(r#"<div class="card""#),
        "bitsearch" => re!(r"<h3\b"),
        _ => re!(r"<tr\b"),
    };
    let mut seen = HashSet::new();
    let tokens: Vec<_> = rss::normalized(ctx.query)
        .split_whitespace()
        .map(String::from)
        .collect();
    Ok(split
        .split(body)
        .skip(1)
        .filter_map(|part| {
            let row = match id {
                "distrowatch" => distro(part, &tokens),
                "fitgirl" | "audiobookbay" | "blueroms" => card(id, ctx, part),
                "linuxtracker" => linux(part),
                "bitsearch" => bitsearch(part),
                _ => table(id, ctx, part),
            }?;
            (!row.name.is_empty()
                && seen.insert(row.info_hash.clone())
                && !(ctx.hide_adult && row.category == Some(Adult)))
            .then_some(row)
        })
        .take(ctx.limit)
        .collect())
}

fn distro(part: &str, tokens: &[String]) -> Option<Row> {
    let file = decode(one(
        re!(r#"href="dwres/torrents/([^"/]+\.torrent)""#),
        part,
    )?);
    let name = file.strip_suffix(".torrent")?;
    let project = one(
        re!(r#"<td class="torrent"[^>]*>\s*<a [^>]+>(.*?)</a>"#),
        part,
    )
    .map(strip_tags)
    .unwrap_or_default();
    let title = rss::normalized(&format!("{project} {name}"));
    if tokens.is_empty() || !tokens.iter().all(|t| title.contains(t)) {
        return None;
    }
    Some(Row {
        name: name.into(),
        info_hash: format!("distrowatch:{file}"),
        category: Some(Apps),
        published_at: one(re!(r#"class="torrentdate"[^>]*>(\d{4}-\d\d-\d\d)"#), part)
            .and_then(date),
        ..Default::default()
    })
}
fn binary_size(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase();
    let cap = re!(r"^([\d.,]+)\s*([kmgt]?)i?[ob]?s?$").captures(&s)?;
    parse_size(&format!(
        "{}{}{}",
        &cap[1],
        &cap[2],
        if cap[2].is_empty() { "b" } else { "ib" }
    ))
}
fn card(id: &str, ctx: &Context<'_>, part: &str) -> Option<Row> {
    let link = match id {
        "fitgirl" if part.split_once('>')?.0.contains("category-lossless-repack") => {
            re!(r#"<h1 class="entry-title">\s*<a href="([^"]+)"[^>]*>(.*?)</a>"#)
        }
        "audiobookbay" => re!(r#"class="postTitle">\s*<h2>\s*<a href="([^"]+)"[^>]*>(.*?)</a>"#),
        "blueroms" => re!(r#"<h4 class="card-title"[^>]*>\s*<a href="([^"]*)"[^>]*>(.*?)</a>"#),
        _ => return None,
    }
    .captures(part)?;
    let href = if id == "blueroms" {
        one(
            re!(r#"class="card-footer"[^>]*>\s*<a href="([^"]+)""#),
            part,
        )?
    } else {
        &link[1]
    };
    let url = same_origin(ctx.base, &decode(href)).ok()?;
    let key = one(re!(r#"\bid="post-(\d+)""#), part)
        .or_else(|| url.path().trim_end_matches('/').rsplit('/').next())?;
    if key.is_empty() {
        return None;
    }
    let mut row = Row {
        name: strip_tags(&link[2]),
        category: Some(Games),
        info_hash: format!("{id}:{key}"),
        detail_url: Some(url.into()),
        ..Default::default()
    };
    match id {
        "blueroms" => {
            if let Some(platform) = one(re!(r"Platform:\s*</strong>\s*<a[^>]*>(.*?)</a>"), part) {
                row.name.push_str(&format!(" - {}", strip_tags(platform)))
            }
            row.size_bytes = one(re!(r"Size:\s*</strong>\s*([^<]+)"), part).and_then(parse_size);
        }
        "audiobookbay" => {
            let text = strip_tags(part);
            row.size_bytes =
                one(re!(r"File Size:\s*([\d.,]+\s*[kmgt]?b)"), &text).and_then(binary_size);
            row.published_at = one(re!(r"Posted:\s*(\d{1,2} [a-z]+ \d{4})"), &text).and_then(date);
            row.category = Some(Books)
        }
        _ => row.published_at = one(re!(r#"<time[^>]*datetime="([^"]+)""#), part).and_then(date),
    }
    Some(row)
}
fn number(s: &str) -> Option<u64> {
    s.trim().replace(',', "").parse().ok()
}

fn linux(part: &str) -> Option<Row> {
    let link = re!(r#"<a [^>]*class="torrent-name"[^>]*>(.*?)</a>"#).captures(part)?;
    let hash = normalize_hash(one(re!(r#"href="/torrents/([0-9a-f]{40})/?"#), &link[0])?)?;
    let name = strip_tags(&link[1]);
    Some(Row {
        magnet: build_magnet(&hash, &name, &[]),
        info_hash: hash,
        name,
        category: Some(Apps),
        size_bytes: one(re!(r#"class="numeric muted-cell">([^<]+)"#), part).and_then(parse_size),
        published_at: one(re!(r#"class="muted-cell">([^<]+)"#), part).and_then(date),
        seeders: one(re!(r#"class="numeric seeds[^"]*">\s*<strong>(\d+)"#), part).and_then(number),
        leechers: one(
            re!(r#"class="numeric leeches[^"]*">\s*<strong>(\d+)"#),
            part,
        )
        .and_then(number),
        ..Default::default()
    })
}
fn bitsearch(part: &str) -> Option<Row> {
    let name = strip_tags(one(
        re!(r#"^[^>]*>\s*<a\s+href="[^"]*"[^>]*>(.*?)</a>"#),
        part,
    )?);
    let magnet = first_magnet(part)?;
    let category = one(re!(r"<span>([a-z]+/[a-z0-9 \-]+)</span>"), part).map(|label| {
        let l = label.to_lowercase();
        [
            ("movie", Movies),
            ("tv", Tv),
            ("series", Tv),
            ("anime", Anime),
            ("audio", Music),
            ("music", Music),
            ("software", Apps),
            ("app", Apps),
            ("game", Games),
            ("book", Books),
            ("adult", Adult),
            ("xxx", Adult),
        ]
        .into_iter()
        .find(|(k, _)| l.contains(k))
        .map_or(Other, |(_, c)| c)
    });
    Some(Row {
        name,
        info_hash: magnet_hash(&magnet)?,
        magnet,
        category,
        size_bytes: one(re!(r#"fa-download"></i>\s*<span>([^<]+)"#), part).and_then(parse_size),
        published_at: one(re!(r#"fa-calendar"></i>\s*<span>([^<]+)"#), part).and_then(date),
        seeders: one(re!(r"([\d,]+)\s*</span>\s*<span>\s*seeders"), part).and_then(number),
        leechers: one(re!(r"([\d,]+)\s*</span>\s*<span>\s*leechers"), part).and_then(number),
        ..Default::default()
    })
}

fn regional_date(id: &str, s: &str) -> Option<i64> {
    use time::{Date, OffsetDateTime, macros::format_description};
    let midnight = |d: Date| millis(d.midnight().assume_utc());
    if id == "torrent9" {
        let d = Date::parse(s, format_description!("[day]/[month]/[year]")).ok()?;
        return (d.year() > 1970).then(|| midnight(d));
    }
    if id == "x1337" {
        let cap =
            re!(r"([a-z]{3})[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?(?:\s+'(\d{2}))?").captures(s)?;
        let now = OffsetDateTime::now_utc();
        let year = cap
            .get(3)
            .and_then(|v| v.as_str().parse::<i32>().ok())
            .map_or(now.year(), |v| v + 2000);
        let calc = |y: i32| date(&format!("{} {} {y}", &cap[2], &cap[1]));
        let t = calc(year)?;
        return if cap.get(3).is_none() && t > millis(now) + 86400000 {
            calc(year - 1)
        } else {
            Some(t)
        };
    }
    let cap = re!(r"(\d{1,2})\s+([а-яё]{3})[а-яё]*\.?\s+(\d{2,4})").captures(s)?;
    let month = cap[2].to_lowercase().replace("мая", "май");
    let m = "янв фев мар апр май июн июл авг сен окт ноя дек"
        .split(' ')
        .position(|s| s == month)?;
    let y = cap[3].parse::<i32>().ok()?;
    Date::from_calendar_date(
        if y < 100 { y + 2000 } else { y },
        (m as u8 + 1).try_into().ok()?,
        cap[1].parse().ok()?,
    )
    .ok()
    .map(midnight)
}

fn table(id: &str, ctx: &Context<'_>, part: &str) -> Option<Row> {
    if id == "megapeer" && !re!(r#"class="table_fon""#).is_match(part.split('>').next()?) {
        return None;
    }
    let cap = re!(r#"<a [^>]*href="(/torrent/(\d+)/[^"]*)"[^>]*>(.*?)</a>"#).captures(part)?;
    let link = same_origin(ctx.base, &decode(&cap[1])).ok()?;
    let mut row = Row {
        name: strip_tags(&cap[3]),
        info_hash: format!("{id}:{}", &cap[2]),
        category: (ctx.category != All).then_some(ctx.category),
        detail_url: Some(link.into()),
        ..Default::default()
    };
    let cells: Vec<_> = re!(r"<td\b([^>]*)>(.*?)</td>")
        .captures_iter(part)
        .collect();
    let cell = |idx: usize| {
        cells
            .get(idx)
            .map(|c| strip_tags(&c[2]))
            .unwrap_or_default()
    };
    match id {
        "rutor" | "megapeer" => {
            let stats = &cells.last()?[2];
            row.size_bytes = binary_size(&cell(cells.len().checked_sub(2)?));
            row.published_at = regional_date(id, &cell(0));
            if id == "rutor" {
                row.magnet = first_magnet(part)?;
                row.info_hash = magnet_hash(&row.magnet)?;
                row.seeders = one(re!(r#"class="green">(.*?)</span>"#), stats)
                    .and_then(|s| number(&strip_tags(s)));
                row.leechers = one(re!(r#"class="red">(.*?)</span>"#), stats)
                    .and_then(|s| number(&strip_tags(s)));
            } else {
                let mut values = re!(r"<font[^>]*>(.*?)</font>")
                    .captures_iter(stats)
                    .map(|v| number(&strip_tags(&v[1])));
                row.seeders = values.next().flatten();
                row.leechers = values.next().flatten();
            }
        }
        "torrent9" | "oxtorrent" => {
            let start = if id == "torrent9" {
                row.published_at = regional_date(id, &cell(1));
                2
            } else {
                1
            };
            row.size_bytes = binary_size(&cell(start));
            row.seeders = number(&cell(start + 1));
            row.leechers = number(&cell(start + 2));
            row.category = match one(re!(r#"<i class="(?:fa )?([^"]+)""#), part)?
                .trim()
                .to_lowercase()
                .as_str()
            {
                "fa-desktop" | "series" => Some(Tv),
                "fa-video-camera" | "films" => Some(Movies),
                "fa-music" | "musique" => Some(Music),
                "fa-book" | "ebook" => Some(Books),
                "fa-laptop" | "logiciels" => Some(Apps),
                "fa-gamepad" | "jeux-consoles" | "jeux-pc" => Some(Games),
                _ => row.category.or(Some(Other)),
            }
        }
        "x1337" => {
            if re!(r#"flaticon-(xxx|adult)"#).is_match(part) {
                row.category = Some(Adult)
            }
            let field = |key: &str| {
                cells
                    .iter()
                    .find(|c| c[1].contains(key))
                    .map(|c| strip_tags(c[2].split("<span").next().unwrap_or_default()))
                    .unwrap_or_default()
            };
            row.size_bytes = parse_size(&field("size"));
            row.seeders = number(&field("seeds"));
            row.leechers = number(&field("leeches"));
            row.published_at = regional_date(id, &field("coll-date"));
        }
        _ => return None,
    }
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_links_keep_the_configured_origin() {
        let ctx = Context {
            query: "text & words",
            base: "https://example.org",
            limit: 10,
            page: 1,
            ..Default::default()
        };
        let html = r#"<table><tr><a href="/torrent/42/demo/">Demo</a><td class="seeds">8</td><td class="size">1.5 MiB</td></tr></table>"#;
        let list = parse("x1337", &ctx, html).unwrap();
        assert_eq!(list[0].size_bytes, Some(1572864));
        assert_eq!(list[0].seeders, Some(8));
        assert_eq!(list[0].info_hash, "x1337:42");
        assert_eq!(
            path("x1337", &ctx).unwrap(),
            "/search/text%20%26%20words/1/"
        );
        assert!(same_origin(ctx.base, "//another.example/demo").is_err());
        assert_eq!(regional_date("rutor", "13 Дек 25"), date("2025-12-13"));
    }

    #[test]
    #[ignore = "Set MAGLEV_CHECKOUT to a local Maglev v1.8 checkout"]
    fn replay_maglev_html() {
        let root = std::path::PathBuf::from(std::env::var("MAGLEV_CHECKOUT").unwrap())
            .join("scripts/fixtures/search");
        let read = |name: &str| {
            let data = std::fs::read(root.join(name)).unwrap();
            if name.starts_with("megapeer") {
                encoding_rs::WINDOWS_1251.decode(&data).0.into_owned()
            } else {
                String::from_utf8(data).unwrap()
            }
        };
        for (id, min) in [
            ("x1337", 20),
            ("linuxtracker", 2),
            ("bitsearch", 2),
            ("distrowatch", 1),
            ("blueroms", 1),
            ("fitgirl", 3),
            ("audiobookbay", 5),
            ("megapeer", 1),
            ("rutor", 20),
            ("oxtorrent", 5),
            ("torrent9", 5),
        ] {
            let p = Indexer::builtin(id).unwrap().provider.unwrap();
            let ctx = Context {
                limit: 100,
                query: "NetBSD",
                base: p.mirrors[0],
                ..Default::default()
            };
            let suffix = match id {
                "bitsearch" | "linuxtracker" => "",
                "distrowatch" => "_list",
                _ => "_search",
            };
            let rows = parse(id, &ctx, &read(&format!("{id}{suffix}.html"))).unwrap();
            assert!(rows.len() >= min, "{id} got {}", rows.len());
            let r = &rows[0];
            match id {
                "bitsearch" => assert_eq!(r.seeders, Some(28)),
                "linuxtracker" => assert_eq!(r.seeders, Some(7)),
                "rutor" => assert_eq!(
                    (r.seeders, r.leechers, r.published_at),
                    (Some(1375), Some(22), date("2025-12-13"))
                ),
                "torrent9" => assert_eq!(rows[1].published_at, date("2018-08-30")),
                _ => {}
            }
            if r.magnet.is_empty() && id != "distrowatch" {
                assert!(
                    detail(id, &read(&format!("{id}_detail.html")), &r.name).is_some(),
                    "{id}"
                );
            }
        }
    }
}
