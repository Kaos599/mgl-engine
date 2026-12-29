use super::*;

fn classify(label: &str, ctx: &Context<'_>) -> Option<Category> {
    use Category::*;
    let label: String = label
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    let any = |terms: &[&str]| terms.iter().any(|s| label.contains(s));
    Some(if label.is_empty() {
        return (ctx.category != All).then_some(ctx.category);
    } else if any(&["xxx", "adult", "porn"]) {
        Adult
    } else if any(&["anime"]) {
        Anime
    } else if any(&["book", "comics"]) {
        Books
    } else if any(&["game"]) {
        Games
    } else if any(&["music", "audio"]) {
        Music
    } else if any(&["tv", "television"]) {
        Tv
    } else if any(&["movie", "video"]) {
        Movies
    } else if any(&["app", "software"]) {
        Apps
    } else {
        Other
    })
}

pub(super) fn hash_in_link(id: &str, s: &str, ctx: &Context<'_>, now: i64) -> Option<Row> {
    let cells = cells(s);
    let age = cells.get(1).map_or("", String::as_str);
    let (hash, href, name, age, label) = if id == "limetorrents" {
        let hash = first(re!(r#"href="[^"]*/torrent/([a-f0-9]{40})\.torrent"#), s)?;
        let block = first(re!(r#"<div class="tt-name">(.*?)</div>"#), s)?;
        let (href, name) = re!(r#"<a\s+href="([^"]*)"[^>]*>(.*?)</a>"#)
            .captures_iter(block)
            .filter_map(|m| {
                let name = strip_tags(&m[2]);
                (!name.is_empty()).then_some((m.get(1)?.as_str(), name))
            })
            .last()?;
        let mut labels = re!(r"\s+-\s+in\s+").split(age);
        (
            hash,
            href,
            name,
            labels.next()?,
            labels.next().unwrap_or_default().to_owned(),
        )
    } else {
        let link =
            re!(r#"<div class="tt-name">\s*<a\s+href="(/([a-f0-9]{40})/[^"]*)"[^>]*>(.*?)</a>"#)
                .captures(s)?;
        let label = first(re!(r#"<span class="smallish">(.*?)</span>"#), s)
            .map(strip_tags)
            .unwrap_or_default();
        (
            link.get(2)?.as_str(),
            link.get(1)?.as_str(),
            strip_tags(&link[3]),
            age,
            label,
        )
    };
    let hash = normalize_hash(hash)?;
    Some(Row {
        magnet: build_magnet(&hash, &name, &[]),
        info_hash: hash,
        name,
        size_bytes: cells.get(2).and_then(|s| parse_size(s)),
        seeders: cells.get(3).and_then(|s| number(s)),
        leechers: cells.get(4).and_then(|s| number(s)),
        published_at: dates::relative(age, now),
        category: classify(&label, ctx),
        detail_url: href.starts_with('/').then(|| detail(ctx, href)).flatten(),
        ..Default::default()
    })
}

pub(super) fn downloads(s: &str, ctx: &Context<'_>) -> Option<Row> {
    let link=re!(r#"<p>\s*(?:<img[^>]*?menu_icon([0-9]+)\.png[^>]*>)?\s*<a\s+href="(/torrent/([0-9]+)/[^"]*)"[^>]*>(.*?)</a>"#).captures(s)?;
    let icon = link.get(1).and_then(|m| m.as_str().parse::<u8>().ok());
    let category = DOWNLOAD_CATEGORIES
        .iter()
        .find(|(_, n)| Some(*n) == icon)
        .map(|(c, _)| *c)
        .or_else(|| classify("", ctx));
    let spans: Vec<_> = re!(r"<span\b[^>]*>(.*?)</span>")
        .captures_iter(s.split_once("</p>")?.1)
        .take(4)
        .map(|m| strip_tags(&m[1]))
        .collect();
    Some(Row {
        name: strip_tags(&link[4]),
        info_hash: format!("torrentdownloads:{}", &link[3]),
        size_bytes: spans.get(3).and_then(|s| parse_size(s)),
        seeders: spans.get(2).and_then(|s| number(s)),
        leechers: spans.get(1).and_then(|s| number(s)),
        detail_url: Some(detail(ctx, &link[2])?),
        category,
        ..Default::default()
    })
}

pub(super) fn rarbg(s: &str, ctx: &Context<'_>) -> Option<Row> {
    if !re!(r"^.{0,80}list-entry").is_match(s) {
        return None;
    }
    let link = re!(r#"<td class="n">\s*<a href="(/post-detail/([a-z0-9]+)/[^"]*)"[^>]*>(.*?)</a>"#)
        .captures(s)?;
    let mut row = Row {
        name: strip_tags(&link[3]),
        info_hash: format!("therarbg:{}", &link[2]),
        detail_url: Some(detail(ctx, &link[1])?),
        category: classify("", ctx),
        ..Default::default()
    };
    for cell in re!(r#"<td class="(s|se|le|k|d)">(.*?)</td>"#).captures_iter(s) {
        let value = strip_tags(&cell[2]);
        match cell[1].to_ascii_lowercase().as_str() {
            "s" => row.size_bytes = parse_size(&value),
            "se" => row.seeders = number(&value),
            "le" => row.leechers = number(&value),
            "d" => row.published_at = dates::iso(&value),
            "k" => row.category = classify(&value, ctx),
            _ => (),
        }
    }
    Some(row)
}

pub(super) fn ext(s: &str, ctx: &Context<'_>) -> Option<Row> {
    let link =
        re!(r#"<a\s+href="([^"]+)"\s+class="torrent-title-link"[^>]*>(.*?)</a>"#).captures(s)?;
    let id = first(re!(r#"search-magnet-btn[^>]*data-id="([0-9]+)""#), s)?;
    let label = first(re!(r#"\bin\s*<a[^>]*href="/([a-z-]+)/""#), s).unwrap_or_default();
    let mut row = Row {
        name: strip_tags(&link[2]),
        info_hash: format!("ext:{id}"),
        category: classify(label, ctx),
        detail_url: Some(detail(ctx, &link[1])?),
        ..Default::default()
    };
    for field in re!(r#"add-block">(Size|Seeds|Leechs|Age)</span>\s*<span([^>]*)>(.*?)</span>"#)
        .captures_iter(s)
    {
        let value = strip_tags(&field[3]);
        match field[1].to_ascii_lowercase().as_str() {
            "size" => row.size_bytes = parse_size(&value),
            "seeds" => row.seeders = number(&value),
            "leechs" => row.leechers = number(&value),
            "age" => {
                row.published_at =
                    first(re!(r#"title="([^"]+)""#), &field[2]).and_then(dates::day_month)
            }
            _ => (),
        }
    }
    Some(row)
}
