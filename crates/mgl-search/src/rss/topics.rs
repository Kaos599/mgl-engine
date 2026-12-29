//! HTML providers from Maglev's utils/search/providers. Dmhy, Mikan,
//! TokyoToshokan, TorrentKitty and ZeroMagnet originate in
//! https://github.com/prajwalch/TorrentSearch (MIT).
use super::*;
use regex::Regex;
use std::sync::LazyLock;

// Patterns are specific to a site's row structure. Compile once per call
// site and restrict each extraction to a single result.
macro_rules! re {
    ($pattern:literal) => {{
        static RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(concat!("(?is)", $pattern)).unwrap());
        &*RE
    }};
}

fn field<'a>(row: &'a str, pattern: &Regex) -> Option<&'a str> {
    Some(pattern.captures(row)?.get(1)?.as_str())
}

pub(super) fn path(
    id: &str,
    q: &str,
    category: Category,
    page: usize,
) -> Result<Option<String>, Error> {
    let path = match id {
        "dmhy" => {
            let sort = match category {
                Category::Anime => 2,
                Category::Books => 3,
                Category::Games => 9,
                Category::Music => 4,
                Category::Tv => 6,
                Category::Other => 1,
                _ => 0,
            };
            let suffix = if page > 1 {
                format!("/page/{page}")
            } else {
                String::new()
            };
            format!("/topics/list{suffix}?keyword={q}&sort_id={sort}&team_id=0&order=date-desc")
        }
        "animetosho" => format!("/search?q={q}&page={page}"),
        _ if page > 1 => return Ok(None),
        "mikan" => format!("/Home/Search?searchstr={q}"),
        "tokyotoshokan" => {
            let kind = match category {
                Category::Anime => 1,
                Category::Music => 2,
                Category::Books => 3,
                Category::Other => 5,
                Category::Tv => 7,
                _ => 0,
            };
            format!("/search.php?terms={q}&type={kind}")
        }
        "torrentkitty" if !matches!(q, "." | "..") => format!("/search/{q}"),
        "zeromagnet" => format!("/search?q={q}"),
        _ => return Err(Error::Unavailable),
    };
    Ok(Some(path))
}

pub(super) fn parse(id: &str, ctx: &Context<'_>, mut body: &str) -> Result<Vec<Row>, Error> {
    if !re!(r"<(?:html|body|div|table)\b").is_match(body) {
        return Err(Error::Parse);
    }
    if id == "animetosho" {
        return Ok(re!(r#"<div\s+class=["']home_list_entry\b"#)
            .split(body)
            .skip(1)
            .filter_map(|row| anime_tosho(ctx, row))
            .take(ctx.limit)
            .collect());
    }
    if id == "dmhy" {
        let Some(start) = re!(r#"\bid=["']topic_list["']"#).find(body) else {
            return Ok(vec![]);
        };
        body = body[start.end()..]
            .split("</table>")
            .next()
            .unwrap_or_default();
    }
    let mut rows = re!(r"<tr\b").split(body).skip(1).peekable();
    let mut results = Vec::new();
    while results.len() < ctx.limit {
        let Some(row) = rows.next() else {
            break;
        };
        let row = row.split("</tr>").next().unwrap_or_default();
        let entry = match id {
            "dmhy" => dmhy(ctx, row),
            "mikan" if row.contains("js-search-results-row") => mikan(ctx, row),
            "tokyotoshokan" => {
                let desc = rows
                    .peek()
                    .copied()
                    .filter(|r| r.contains("desc-bot"))
                    .unwrap_or_default();
                tokyo(ctx, row, desc)
            }
            "torrentkitty" => kitty(ctx, row),
            "zeromagnet" if !ctx.hide_adult => zero(ctx, row),
            _ => None,
        };
        if let Some(entry) = entry {
            results.push(entry);
        }
    }
    Ok(results)
}

fn cells(row: &str) -> Vec<String> {
    re!(r"<td\b[^>]*>(.*?)</td>")
        .captures_iter(row)
        .map(|c| strip_tags(&c[1]))
        .collect()
}

fn china_time(cell: &str) -> Option<i64> {
    let value = field(cell, re!(r"([0-9]{4}/[0-9]{2}/[0-9]{2} [0-9]{2}:[0-9]{2})"))?;
    let wall_time = chrono::NaiveDateTime::parse_from_str(value, "%Y/%m/%d %H:%M").ok()?;
    Some(wall_time.and_utc().timestamp_millis() - 8 * 3_600_000)
}

fn url(ctx: &Context<'_>, path: &str) -> Option<String> {
    let path = decode(path);
    let link = if path.starts_with('/') {
        format!("{}{path}", ctx.base.trim_end_matches('/'))
    } else {
        path
    };
    local_link(ctx, &link).map(Into::into)
}

fn nyaa_file(row: &str) -> Option<String> {
    field(
        row,
        re!(r#"\shref=["'](https://nyaa\.si/download/[0-9]+\.torrent)["']"#),
    )
    .map(str::to_owned)
}

fn base_row(row: &str, name: String, category: Category) -> Option<Row> {
    if name.is_empty() {
        return None;
    }
    let link = field(
        row,
        re!(r#"\s(?:href|data-clipboard-text)=["'](magnet:\?[^"']+)["']"#),
    )?;
    let hash = magnet_hash(&decode(link))?;
    Some(Row {
        magnet: build_magnet(&hash, &name, &[NYAA_TRACKER]),
        info_hash: hash,
        name,
        category: Some(category),
        ..Default::default()
    })
}

fn dmhy(ctx: &Context<'_>, row: &str) -> Option<Row> {
    let title = re!(r#"<a\s+href=["'](/topics/view/[^"']+)["'][^>]*>(.*?)</a>"#)
        .captures_iter(row)
        .last()?;
    let category = match field(row, re!(r#"class=["']sort-([0-9]+)["']"#))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or_default()
    {
        2 | 7 | 31 => Category::Anime,
        3 => Category::Books,
        6 | 41 | 42 => Category::Tv,
        4 | 15 | 43 | 44 => Category::Music,
        9 | 17..=21 => Category::Games,
        _ => Category::Other,
    };
    let mut result = base_row(row, strip_tags(&title[2]), category)?;
    result.detail_url = url(ctx, &title[1]);
    let cells = cells(row);
    result.size_bytes = cells.get(4).and_then(|s| parse_size(s));
    result.seeders = cells.get(5).and_then(|v| v.parse().ok());
    result.leechers = cells.get(6).and_then(|v| v.parse().ok());
    result.published_at = cells.first().and_then(|s| china_time(s));
    Some(result)
}

fn mikan(ctx: &Context<'_>, row: &str) -> Option<Row> {
    let title = re!(r#"<a\s+href=["'](/Home/Episode/[^"']+)["'][^>]*>(.*?)</a>"#).captures(row)?;
    let mut result = base_row(row, strip_tags(&title[2]), Category::Anime)?;
    result.detail_url = url(ctx, &title[1]);
    result.torrent_url =
        field(row, re!(r#"\shref=["'](/Download/[^"']+\.torrent)["']"#)).and_then(|p| url(ctx, p));
    let cells = cells(row);
    result.size_bytes = cells.get(2).and_then(|s| parse_size(s));
    result.published_at = cells.get(3).and_then(|s| china_time(s));
    Some(result)
}

fn anime_tosho(ctx: &Context<'_>, row: &str) -> Option<Row> {
    let title = re!(r#"<div\s+class=["']link["']>\s*<a\s+href=["']([^"']*)["'][^>]*>(.*?)</a>"#)
        .captures(row)?;
    let mut result = base_row(row, decode(&strip_tags(&title[2])), Category::Anime)?;
    result.detail_url = url(ctx, &title[1]);
    result.torrent_url = nyaa_file(row);
    result.size_bytes = field(row, re!(r"Total file size:\s*([0-9,]+) bytes")).and_then(parse_size);
    if let Some(stats) = re!(r"Seeders:\s*([0-9]+)\s*/\s*Leechers:\s*([0-9]+)").captures(row) {
        result.seeders = stats[1].parse().ok();
        result.leechers = stats[2].parse().ok();
    }
    if let Some(timestamp) =
        re!(r"Date/time submitted:\s*(\d\d/\d\d/\d{4})(?:\s+(\d\d:\d\d))?").captures(row)
    {
        let hhmm = timestamp.get(2).map_or("00:00", |m| m.as_str());
        result.published_at = chrono::NaiveDateTime::parse_from_str(
            &format!("{} {hhmm}", &timestamp[1]),
            "%d/%m/%Y %H:%M",
        )
        .ok()
        .map(|dt| dt.and_utc().timestamp_millis());
    }
    Some(result)
}

fn tokyo(ctx: &Context<'_>, row: &str, desc: &str) -> Option<Row> {
    let (_, top) = row.split_once("desc-top")?;
    let title = re!(r#"<a\s+[^>]*href=["']([^"']*)["'][^>]*>(.*?)</a>"#)
        .captures_iter(top)
        .find(|c| !c[1].to_ascii_lowercase().starts_with("magnet:"))?;
    let category = match field(row, re!(r"sprite_cat-([a-z]+)"))
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "anime" | "batch" | "noneng" | "raw" => Category::Anime,
        "music" => Category::Music,
        "manga" => Category::Books,
        "drama" => Category::Tv,
        "hanime" | "hmanga" | "hgame" | "jav" if ctx.hide_adult => return None,
        "hanime" | "hmanga" | "hgame" | "jav" => Category::Adult,
        _ => Category::Other,
    };
    let mut result = base_row(row, strip_tags(&title[2]), category)?;
    result.detail_url = field(row, re!(r#"\shref=["'](details\.php\?id=[0-9]+)["']"#))
        .and_then(|p| url(ctx, &format!("/{p}")));
    result.torrent_url = nyaa_file(row);
    let stats = strip_tags(desc);
    result.size_bytes = field(&stats, re!(r"Size:\s*([0-9.,]+\s*[a-z]+)")).and_then(parse_size);
    result.published_at = field(&stats, re!(r"Date:\s*([0-9-]+ [0-9:]+)")).and_then(date);
    if let Some(counts) = re!(r"S:\s*([0-9]+)\s*L:\s*([0-9]+)").captures(&stats) {
        result.seeders = counts[1].parse().ok();
        result.leechers = counts[2].parse().ok();
    }
    Some(result)
}

fn kitty(ctx: &Context<'_>, row: &str) -> Option<Row> {
    let magnet = decode(field(row, re!(r#"\shref=["'](magnet:\?[^"']+)["']"#))?);
    let name = strip_tags(field(
        row,
        re!(r#"<td\s+class=["']name["'][^>]*>(.*?)</td>"#),
    )?);
    if name.is_empty() {
        return None;
    }
    Some(Row {
        name,
        info_hash: magnet_hash(&magnet)?,
        magnet,
        category: Some(Category::Other),
        size_bytes: field(row, re!(r#"<td\s+class=["']size["'][^>]*>(.*?)</td>"#))
            .and_then(|s| parse_size(&strip_tags(s))),
        published_at: field(row, re!(r#"<td\s+class=["']date["'][^>]*>(.*?)</td>"#))
            .and_then(|s| date(&strip_tags(s))),
        detail_url: field(row, re!(r#"\shref=["'](/information/[^"']+)["']"#))
            .and_then(|p| url(ctx, p)),
        ..Default::default()
    })
}

fn zero(ctx: &Context<'_>, row: &str) -> Option<Row> {
    let link = re!(
        r#"<td\s+class=["']result-title["'][^>]*>\s*<a\s+href=["']/([^"']+)["'][^>]*>(.*?)</a>"#
    )
    .captures(row)?;
    let name = strip_tags(&link[2]);
    if name.is_empty() {
        return None;
    }
    let key = decode(&link[1]);
    let path = detail_path("zeromagnet", &key)?;
    Some(Row {
        name,
        info_hash: format!("zeromagnet:{key}"),
        category: Some(Category::Adult),
        size_bytes: field(row, re!(r"<div>\s*([^<]*)</div>")).and_then(parse_size),
        published_at: field(
            row,
            re!(r#"<div\s+class=["']result-date["']>\s*([^<]*)</div>"#),
        )
        .and_then(date),
        detail_url: url(ctx, &path),
        ..Default::default()
    })
}

pub(super) fn zero_magnet(body: &str) -> Option<(String, String)> {
    let input = re!(r#"<input\b[^>]*\sid=["']input-magnet["'][^>]*>"#).find(body)?;
    let magnet = decode(field(input.as_str(), re!(r#"\svalue=["']([^"']+)["']"#))?);
    Some((magnet_hash(&magnet)?, magnet))
}
