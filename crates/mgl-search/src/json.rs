//! Maglev's JSON search endpoints and the two direct-file book providers.
//! Provider IDs here match the files in Maglev v1.8 utils/search/providers/.
use super::*;
use serde_json::{Value, json};
use std::future::Future;

mod books;
mod extra;
mod rows;
#[cfg(test)]
mod tests;

type Page = (Vec<Row>, Option<u64>);

pub(super) async fn search(
    id: &str,
    ctx: &Context<'_>,
    client: &reqwest::Client,
) -> Result<Page, Error> {
    run(id, ctx, |request| async move {
        if id == "epublibre" {
            fetch_ajax(client, request.url).await
        } else if id == "eztv" && request.url.host_str() == Some("v2.sg.media-imdb.com") {
            // A user-specified mirror may reach the LAN. The IMDb service cannot.
            fetch(&transport::client(false)?, request).await
        } else {
            fetch(client, request).await
        }
    })
    .await
}

// Each query owns its pagination and any secondary requests. In particular,
// two hosts searching Torrents-CSV never share cursor state.
async fn run<F>(id: &str, ctx: &Context<'_>, load: impl Fn(Request) -> F) -> Result<Page, Error>
where
    F: Future<Output = Result<String, Error>>,
{
    if ctx.limit == 0 || ctx.query.trim().is_empty() {
        return Ok(Page::default());
    }
    let page = ctx.page.max(1);
    if page > 1 && !matches!(id, "knaben" | "archive" | "yts" | "eztv" | "torrentscsv") {
        return Ok(Page::default());
    }
    if matches!(id, "gutenberg" | "librivox" | "epublibre") {
        return books::search(id, ctx, load).await.map(|rows| (rows, None));
    }
    let limit = ctx.limit;
    let query = encode(ctx.query);
    let get = |path: String| request(ctx.base, &path, None);
    let req = match id {
        "knaben" => {
            let mut body = json!({
                "query": ctx.query, "search_field":"title",
                "order_by":"seeders", "order_direction":"desc",
                "size":limit.min(300), "from": (page-1).saturating_mul(limit),
                "hide_unsafe":true, "hide_xxx":ctx.hide_adult,
            });
            if let Some((_, bucket)) = KNABEN.iter().find(|(cat, _)| *cat == ctx.category) {
                body["categories"] = json!([bucket * 1_000_000]);
            }
            request(ctx.base, "/v1", Some(body))?
        }
        "archive" => {
            let term = ctx
                .query
                .replace(|c: char| r#"+-&|!(){}[]^"~*?:\/"#.contains(c), " ");
            let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
            if term.is_empty() {
                return Ok(Page::default());
            }
            let mut filter = format!("title:({term}) AND btih:*");
            let media = match ctx.category {
                Category::Movies => "movies",
                Category::Music => "audio",
                Category::Books => "texts",
                Category::Apps => "software",
                Category::Other => "data OR image OR education",
                _ => "",
            };
            if !media.is_empty() {
                filter.push_str(&format!(" AND mediatype:({media})"));
            }
            get(format!(
                "/advancedsearch.php?q={}&fl[]=title&fl[]=item_size&fl[]=publicdate&fl[]=mediatype&fl[]=identifier&fl[]=btih&rows={limit}&page={page}&output=json",
                encode(&filter)
            ))?
        }
        "yts" => get(format!(
            "/api/v2/list_movies.json?query_term={query}&limit={}&page={page}",
            limit.min(50)
        ))?,
        "torrentscsv" => {
            let mut path = format!("/service/search?q={query}&size={limit}");
            if page > 1 {
                let Some(cursor) = ctx.after else {
                    return Ok(Page::default());
                };
                path.push_str(&format!("&after={cursor}"));
            }
            get(path)?
        }
        "tpb" => {
            let cat = match ctx.category {
                Category::Music => 100,
                Category::Movies | Category::Tv => 200,
                Category::Apps => 300,
                Category::Games => 400,
                Category::Adult => 500,
                Category::Other => 600,
                Category::Books => 601,
                _ => 0,
            };
            get(format!("/q.php?q={query}&cat={cat}"))?
        }
        "eztv" => {
            // This opt-in provider also sends the search term to IMDb.
            let term = ctx.query.trim().to_lowercase();
            let first = term
                .chars()
                .next()
                .filter(char::is_ascii_alphanumeric)
                .unwrap_or('x');
            let suggestion = request(
                "https://v2.sg.media-imdb.com",
                &format!("/suggestion/{first}/{}.json", encode(&term)),
                None,
            )?;
            let suggestion = parse_json(&load(suggestion).await?)?;
            let Some(series) = array(&suggestion["d"])?.iter().find_map(series_id) else {
                return Ok(Page::default());
            };
            get(format!(
                "/api/get-torrents?imdb_id={series}&limit={}&page={page}",
                limit.min(100)
            ))?
        }
        "anilibria" => {
            let path = format!("/api/v1/app/search/releases?query={query}");
            let releases = parse_json(&load(get(path)?).await?)?;
            return extra::anilibria(&releases, ctx, load)
                .await
                .map(|rows| (rows, None));
        }
        "filemood" => {
            let path = format!("/result?q={}+in%3Atitle", encode(ctx.query.trim()));
            return extra::filemood(&load(get(path)?).await?, ctx).map(|rows| (rows, None));
        }
        "subsplease" => get(format!("/api/?f=search&tz=UTC&s={query}"))?,
        "nekobt" => get(format!(
            "/api/v1/torrents/search?query={query}&limit={}",
            limit.min(50)
        ))?,
        "bangumimoe" => request(
            ctx.base,
            "/api/v2/torrent/search",
            Some(json!({"query":ctx.query})),
        )?,
        "btsow" => request(
            ctx.base,
            "/bts/data/api/search",
            Some(json!([{"search":ctx.query.trim()}, limit, 1])),
        )?,
        _ => return Err(Error::Unavailable),
    };
    let value = parse_json(&load(req).await?)?;
    let cursor = if id == "torrentscsv" {
        integer(&value["next"])
    } else {
        None
    };
    Ok((rows::parse(id, &value, ctx)?, cursor))
}

const KNABEN: &[(Category, u64)] = &[
    (Category::Music, 1),
    (Category::Tv, 2),
    (Category::Movies, 3),
    (Category::Apps, 4),
    (Category::Adult, 5),
    (Category::Anime, 6),
    (Category::Games, 7),
    (Category::Books, 9),
    (Category::Other, 10),
];

fn series_id(row: &Value) -> Option<&str> {
    if !matches!(row["qid"].as_str()?, "tvSeries" | "tvMiniSeries") {
        return None;
    }
    row["id"]
        .as_str()?
        .strip_prefix("tt")
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

fn request(base: &str, path: &str, body: Option<Value>) -> Result<Request, Error> {
    let url = Url::parse(&format!("{}{path}", base.trim_end_matches('/')))
        .map_err(|_| Error::InvalidRequest)?;
    Ok(Request { url, body })
}

fn parse_json(body: &str) -> Result<Value, Error> {
    serde_json::from_str(body.trim_start_matches('\u{feff}')).map_err(|_| Error::Parse)
}

fn array(value: &Value) -> Result<&[Value], Error> {
    value.as_array().map(Vec::as_slice).ok_or(Error::Parse)
}

fn text(value: &Value) -> Option<&str> {
    // A single movie or release title may be copied into every quality and
    // into its encoded magnet. Bound individual fields before expanding rows.
    value
        .as_str()
        .filter(|s| s.len() <= 16 * 1024)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn integer(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| text(value)?.parse().ok())
}

fn identifier(value: &Value) -> Option<String> {
    text(value)
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|id| id.to_string()))
}

fn https(value: &Value) -> Option<String> {
    text(value)
        .filter(|url| public_https(url))
        .map(str::to_owned)
}
