use super::*;
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

pub(super) async fn search<F>(
    id: &str,
    ctx: &Context<'_>,
    load: impl Fn(Request) -> F,
) -> Result<Vec<Row>, Error>
where
    F: Future<Output = Result<String, Error>>,
{
    if !matches!(ctx.category, Category::All | Category::Books) {
        return Ok(vec![]);
    }
    let term = ctx.query.split_whitespace().collect::<Vec<_>>().join(" ");
    let query = encode(&term);
    match id {
        "gutenberg" => {
            let req = request(
                ctx.base,
                &format!("/ebooks/search.opds/?query={query}"),
                None,
            )?;
            gutenberg(&load(req).await?, ctx)
        }
        "epublibre" => {
            // A bare dot segment would change the API path when parsed as a URL.
            if matches!(query.as_str(), "." | "..") {
                return Ok(vec![]);
            }
            let path = format!("/catalogo/index/0/nuevo/todos/sin/todos/{query}/ajax");
            epublibre(&load(request(ctx.base, &path, None)?).await?, ctx)
        }
        "librivox" => {
            let find = |field: &str, value: String| {
                let path = format!(
                    "/api/feed/audiobooks?{field}={value}&format=json&limit={}",
                    ctx.limit
                );
                let req = request(ctx.base, &path, None);
                let load = &load;
                async move {
                    match load(req?).await {
                        Ok(body) => librivox(&body, ctx.limit),
                        Err(Error::NotFound) => Ok(vec![]),
                        Err(e) => Err(e),
                    }
                }
            };
            let last = encode(term.split_whitespace().next_back().unwrap_or_default());
            let (title, author) = futures::join!(find("title", query), find("author", last));
            let mut seen = HashSet::new();
            // Author lookup is optional. Keep title matches first.
            Ok(title?
                .into_iter()
                .chain(author.unwrap_or_default())
                .filter(|row| seen.insert(row.info_hash.clone()))
                .take(ctx.limit)
                .collect())
        }
        _ => Err(Error::Unavailable),
    }
}

fn gutenberg(body: &str, ctx: &Context<'_>) -> Result<Vec<Row>, Error> {
    let feed = roxmltree::Document::parse(body).map_err(|_| Error::Parse)?;
    let root = feed.root_element();
    if root.tag_name().name() != "feed" {
        return Err(Error::Parse);
    }
    let base = ctx.base.trim_end_matches('/');
    Ok(root
        .children()
        .filter(|n| n.tag_name().name() == "entry")
        .filter_map(|entry| {
            let field = |name: &str| {
                entry
                    .children()
                    .find(|c| c.tag_name().name() == name)?
                    .text()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            };
            let id = field("id")?
                .rsplit_once("/ebooks/")?
                .1
                .strip_suffix(".opds")?;
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let mut name = decode(field("title")?);
            if let Some(author) = field("content") {
                name.push_str(&format!(" - {}", decode(author)))
            }
            let book = format!("{base}/ebooks/{id}");
            let epub = format!("{book}.epub3.images");
            same_origin(base, &epub).ok().map(|_| Row {
                name,
                info_hash: format!("gutenberg:{id}"),
                direct_url: Some(epub),
                detail_url: Some(book),
                category: Some(Category::Books),
                ..Default::default()
            })
        })
        .take(ctx.limit)
        .collect())
}

fn librivox(body: &str, limit: usize) -> Result<Vec<Row>, Error> {
    let data = parse_json(body)?;
    if !data["books"].is_array() && data["error"].is_string() {
        return Ok(vec![]);
    }
    Ok(array(&data["books"])?
        .iter()
        .filter_map(|book| {
            let id = identifier(&book["id"])?;
            let zip = text(&book["url_zip_file"])?.replace(' ', "%20");
            let title = decode(text(&book["title"])?);
            if title.trim().is_empty() || !public_https(&zip) {
                return None;
            }
            let author = &book["authors"][0];
            let by = [text(&author["first_name"]), text(&author["last_name"])]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let mut name = title.trim().to_owned();
            if !by.is_empty() {
                name.push_str(&format!(" - {by}"));
            }
            name.push_str(" (audiobook)");
            Some(Row {
                name,
                info_hash: format!("librivox:{id}"),
                direct_url: Some(zip),
                detail_url: https(&book["url_librivox"]),
                category: Some(Category::Books),
                ..Default::default()
            })
        })
        .take(limit)
        .collect())
}

// Adapted via Maglev from prajwalch/TorrentSearch (MIT), EpubLibre.
fn epublibre(body: &str, ctx: &Context<'_>) -> Result<Vec<Row>, Error> {
    static COVER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)<div class="span2\b"#).unwrap());
    static HREF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)<a id="stk" href="([^"]+)""#).unwrap());
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<div class="texto-portada">.*?<h1>(.*?)</h1>"#).unwrap()
    });
    static BY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<div class="texto-portada">\s*<h2>(.*?)</h2>"#).unwrap()
    });
    let data = parse_json(body)?;
    let html = data["contenido"].as_str().ok_or(Error::Parse)?;
    Ok(COVER
        .split(html)
        .skip(1)
        .filter_map(|block| {
            let url = same_origin(ctx.base, &decode(&HREF.captures(block)?[1])).ok()?;
            let id = url.path().trim_end_matches('/').rsplit('/').next()?;
            if id.is_empty() {
                return None;
            }
            let mut name = strip_tags(&TITLE.captures(block)?[1]);
            if name.is_empty() {
                return None;
            }
            if let Some(by) = BY
                .captures(block)
                .map(|m| strip_tags(&m[1]))
                .filter(|s| !s.is_empty())
            {
                name.push_str(&format!(" - {by}"));
            }
            Some(Row {
                name,
                info_hash: format!("epublibre:{id}"),
                category: Some(Category::Books),
                detail_url: Some(url.into()),
                ..Default::default()
            })
        })
        .take(ctx.limit)
        .collect())
}
