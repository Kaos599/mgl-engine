use super::*;

pub(super) fn club(s: &str, ctx: &Context<'_>, now: i64) -> Option<Row> {
    let id = first(re!(r"data-alphaid='([a-z0-9]+)'"), s)?;
    let title = first(
        re!(r"<span class='torrent_element_text_span'>(.*?)</span>"),
        s,
    )?;
    let plain = re!(r"<i\b.*?</i>|<b\b.*?</b>").replace_all(title, " ");
    let name = strip_tags(&plain)
        .split("\\n")
        .next()?
        .replace('\\', "")
        .trim()
        .to_owned();
    let info = s
        .split_once("class='torrent_element_info'")
        .map_or("", |(_, t)| t);
    let size = first(
        re!(r"\[size\]:</span><span class='teiv'>(.*?)</span>"),
        info,
    );
    let age = first(
        re!(r"\[added\]:</span><span class='teiv'>(.*?)</span>"),
        info,
    );
    Some(Row {
        name,
        info_hash: format!("mypornclub:{id}"),
        detail_url: Some(detail(ctx, &format!("/t/{id}"))?),
        size_bytes: size.and_then(|s| parse_size(&strip_tags(s))),
        seeders: first(re!(r"teiv_seeders'>\s*([0-9,]+)"), info).and_then(number),
        leechers: first(re!(r"teiv_leechers'>\s*([0-9,]+)"), info).and_then(number),
        published_at: age.and_then(|raw| {
            dates::relative(
                &strip_tags(first(re!(r"([^<>]*)</a>\s*$"), raw).unwrap_or(raw)),
                now,
            )
        }),
        category: Some(Category::Adult),
        ..Default::default()
    })
}

pub(super) fn details(s: &str, ctx: &Context<'_>) -> Option<Row> {
    let link = re!(r#"<a\s+href="(/torrents/details/([^"]+))"([^>]*)>(.*?)</a>"#).captures(s)?;
    let name = strip_tags(&link[4]);
    let hash = first(re!(r##"\bid="#?i?([a-f0-9]{40})""##), &link[3]).and_then(normalize_hash);
    let mut row = Row {
        magnet: hash
            .as_deref()
            .map_or_else(String::new, |h| build_magnet(h, &name, &[])),
        name,
        info_hash: hash.unwrap_or_else(|| format!("xxxclub:{}", &link[2])),
        detail_url: Some(detail(ctx, &link[1])?),
        category: Some(Category::Adult),
        ..Default::default()
    };
    for field in
        re!(r#"<span class="[^"]*\b(siz|see|lee|adde)\b[^"]*">(.*?)</span>"#).captures_iter(s)
    {
        let value = strip_tags(&field[2]);
        match field[1].to_ascii_lowercase().as_str() {
            "siz" => row.size_bytes = parse_size(&value),
            "see" => row.seeders = number(&value),
            "lee" => row.leechers = number(&value),
            "adde" => row.published_at = dates::day_month(&value),
            _ => (),
        }
    }
    Some(row)
}

pub(super) fn tracker(s: &str, ctx: &Context<'_>) -> Option<Row> {
    let magnet = detail_magnet(s)?;
    let link = re!(r#"<a href="(/torrent/[0-9]+/[^"]*)"[^>]*>(.*?)</a>"#).captures(s)?;
    let cells = cells(s);
    Some(Row {
        info_hash: magnet_hash(&magnet)?,
        magnet,
        name: strip_tags(&link[2]),
        detail_url: Some(detail(ctx, &link[1])?),
        category: Some(Category::Adult),
        size_bytes: cells.get(2).and_then(|t| parse_size(t)),
        seeders: first(re!(r#"<span class="green">(.*?)</span>"#), s)
            .and_then(|t| number(&strip_tags(t))),
        leechers: first(re!(r#"<span class="red">(.*?)</span>"#), s)
            .and_then(|t| number(&strip_tags(t))),
        published_at: cells.first().and_then(|t| dates::day_month(t)),
        ..Default::default()
    })
}

pub(super) fn u3c3(s: &str, ctx: &Context<'_>) -> Option<Row> {
    let mut cells = re!(r"<td\b[^>]*>").split(s).skip(2);
    // Pinned promotions are formatted like ordinary rows, but the title
    // points at another site instead of the indexer's /view entry.
    let link =
        re!(r#"<a\s+[^>]*href="(/view\?id=[^"]+)"[^>]*>(.*?)</a>"#).captures(cells.next()?)?;
    let hash = magnet_hash(&detail_magnet(cells.next()?)?)?;
    let name = decode(&strip_tags(&link[2]));
    Some(Row {
        magnet: build_magnet(&hash, &name, &[]),
        info_hash: hash,
        name,
        detail_url: Some(detail(ctx, &link[1])?),
        size_bytes: parse_size(&strip_tags(cells.next()?)),
        published_at: dates::iso(&strip_tags(cells.next()?)).map(|ms| ms - 8 * 3_600_000),
        category: Some(Category::Adult),
        ..Default::default()
    })
}
