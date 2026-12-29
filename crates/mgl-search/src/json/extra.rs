//! Adapted via Maglev from prajwalch/TorrentSearch (MIT), AniLibria and FileMood.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) async fn anilibria<F>(
    releases: &Value,
    ctx: &Context<'_>,
    load: impl Fn(Request) -> F,
) -> Result<Vec<Row>, Error>
where
    F: Future<Output = Result<String, Error>>,
{
    let lookups = array(releases)?
        .iter()
        .filter_map(|release| {
            let id = release["id"].as_u64()?;
            let path = format!("/api/v1/anime/torrents/release/{id}");
            let req = request(ctx.base, &path, None).ok()?;
            let task = load(req);
            Some(async move {
                let data = parse_json(&task.await?)?;
                Ok::<_, Error>(
                    array(&data)?
                        .iter()
                        .filter_map(|row| release_row(row, release))
                        .take(ctx.limit)
                        .collect::<Vec<_>>(),
                )
            })
        })
        .take(10);
    // A failed release does not invalidate any other release.
    Ok(futures::future::join_all(lookups)
        .await
        .into_iter()
        .flatten()
        .flatten()
        .take(ctx.limit)
        .collect())
}

fn release_row(row: &Value, release: &Value) -> Option<Row> {
    let hash = normalize_hash(text(&row["hash"])?)?;
    let name = text(&row["label"])
        .or_else(|| text(&row["release"]["name"]["english"]))
        .or_else(|| text(&release["name"]["english"]))
        .or_else(|| text(&release["name"]["main"]))?;
    let alias = text(&row["release"]["alias"]).or_else(|| text(&release["alias"]));
    Some(Row {
        size_bytes: integer(&row["size"]),
        seeders: integer(&row["seeders"]),
        leechers: integer(&row["leechers"]),
        published_at: text(&row["created_at"]).and_then(date),
        detail_url: alias.map(|alias| {
            format!(
                "https://anilibria.top/anime/releases/release/{}",
                encode(alias)
            )
        }),
        ..rows::torrent(
            hash,
            name,
            Some(Category::Anime),
            &["http://tr.libria.fun:2710/announce"],
        )
    })
}

pub(super) fn filemood(body: &str, ctx: &Context<'_>) -> Result<Vec<Row>, Error> {
    static HTML: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<(?:html|body|div|table)\b").unwrap());
    static ROWS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<tr[\s>]").unwrap());
    static CELLS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<td class="dn-(title|size|status)"[^>]*>(.*?)</td>"#).unwrap()
    });
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)<a [^>]*href="([^"]+-([0-9a-f]{40})\.html)""#).unwrap());
    if !HTML.is_match(body) {
        return Err(Error::Parse);
    }
    Ok(ROWS
        .split(body)
        .skip(1)
        .filter_map(|row| {
            let link = LINK.captures(row)?;
            let hash = normalize_hash(&link[2])?;
            let mut name = String::new();
            let mut size_bytes = None;
            let mut seeders = None;
            let mut leechers = None;
            for cell in CELLS.captures_iter(row) {
                let text = strip_tags(&cell[2]);
                match cell[1].to_ascii_lowercase().as_str() {
                    "title" => name = text,
                    "size" => size_bytes = parse_size(&text),
                    "status" => {
                        let mut counts = text.split('/');
                        seeders = counts.next().and_then(|n| n.trim().parse().ok());
                        leechers = counts.next().and_then(|n| n.trim().parse().ok());
                    }
                    _ => {}
                }
            }
            if name.is_empty() {
                return None;
            }
            let detail_url = same_origin(ctx.base, &decode(&link[1]))
                .ok()
                .map(String::from);
            Some(Row {
                size_bytes,
                seeders,
                leechers,
                detail_url,
                ..rows::torrent(hash, &name, Some(Category::Other), &[])
            })
        })
        .take(ctx.limit)
        .collect())
}
