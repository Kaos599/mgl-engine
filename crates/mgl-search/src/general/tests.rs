use super::*;

fn context() -> Context<'static> {
    Context {
        base: "https://example.test",
        query: "a b",
        page: 2,
        limit: 50,
        ..Default::default()
    }
}

#[test]
#[ignore = "set MAGLEV_CHECKOUT to an unmodified Maglev v1.8 checkout"]
fn replay_maglev_general_providers() {
    let root = std::path::PathBuf::from(std::env::var_os("MAGLEV_CHECKOUT").unwrap())
        .join("scripts/fixtures/search");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let ctx = context();
    let now = date("2026-11-11T12:00:00Z").unwrap();
    for (id, min, size, seeds, peers, category) in [
        ("limetorrents", 20, 286_960_000, 0, 1, Category::Music),
        (
            "torrentdownload",
            20,
            697_570_000,
            4341,
            2956,
            Category::Apps,
        ),
        ("torrentdownloads", 9, 416_500_000, 91, 17, Category::Tv),
        ("therarbg", 20, 5_800_000_000, 164, 67, Category::Apps),
        ("ext", 40, 36_250_000_000, 1, 1, Category::Movies),
        ("mypornclub", 20, 532_650_000, 30, 19, Category::Adult),
        ("xxxclub", 20, 2_240_000_000, 1, 20, Category::Adult),
        ("xxxtracker", 50, 700_400_000, 0, 64, Category::Adult),
        ("u3c3", 10, 0, 0, 0, Category::Adult),
    ] {
        let rows = parse(id, &ctx, &read(&format!("{id}_search.html")), now).unwrap();
        eprintln!("{id} returned {} rows", rows.len());
        assert!(rows.len() >= min, "{id}");
        assert!(
            rows.iter().all(|r| !r.name.is_empty()
                && r.detail_url
                    .as_deref()
                    .is_some_and(|s| s.starts_with("https://example.test/"))
                && if r.magnet.is_empty() {
                    r.info_hash.starts_with(&format!("{id}:"))
                } else {
                    magnet_hash(&r.magnet).as_ref() == Some(&r.info_hash)
                }),
            "{id}"
        );
        let top = &rows[0];
        assert_eq!(top.category, Some(category), "{id}");
        if id != "u3c3" {
            assert_eq!(
                (top.size_bytes, top.seeders, top.leechers),
                (Some(size), Some(seeds), Some(peers)),
                "{id}"
            );
        }
        match id {
            "limetorrents" => assert_eq!(top.published_at, Some(now - 8 * 86_400_000)),
            "therarbg" => assert_eq!(top.published_at, date("2026-04-23")),
            "ext" => assert_eq!(top.published_at, date("2026-02-11")),
            "mypornclub" => assert!(
                rows.iter()
                    .all(|r| r.published_at.is_some() && !r.name.contains('\\'))
            ),
            "xxxclub" => assert_eq!(top.published_at, date("2026-11-11T18:04:58Z")),
            "xxxtracker" => assert_eq!(top.published_at, date("2024-04-24")),
            "u3c3" => {
                assert!(top.published_at > date("2026-01-01"));
                assert!(
                    rows.iter().all(|r| r.size_bytes < Some(900_000_000_000)
                        && r.published_at < date("2090-01-01"))
                );
                let home = read("u3c3_home_token.html");
                assert!(search_url(id, &ctx, &home).is_ok());
            }
            _ => (),
        }
        if matches!(
            id,
            "torrentdownloads" | "therarbg" | "mypornclub" | "xxxclub"
        ) {
            let magnet = detail_magnet(&read(&format!("{id}_detail.html"))).unwrap();
            let hash = magnet_hash(&magnet).unwrap();
            if id == "xxxclub" {
                assert_eq!(hash, top.info_hash)
            }
        }
    }
}

const HASH: &str = "1234567890abcdef1234567890abcdef12345678";

#[test]
fn query_shapes_cover_categories_pagination_and_rotating_search_fields() {
    let home = "//var nmefafej = \"prior\"\n var nmefafej=\"current\";";
    let ctx = Context {
        category: Category::Tv,
        ..context()
    };
    for (id, path) in [
        ("limetorrents", "/search/tv/a%20b/seeds/2/"),
        ("torrentdownloads", "/search/?s_cat=8&search=a%20b"),
        ("torrentdownload", "/search?q=a%20b&p=2"),
        ("therarbg", "/get-posts/keywords:a%20b:category:Tv/"),
        ("ext", "/browse/?cat=2&q=a%20b"),
        ("mypornclub", "/s/a-b/seeders/2"),
        ("xxxclub", "/torrents/search/all/a%20b"),
        ("xxxtracker", "/b.php?search=a%20b&page=1"),
        ("u3c3", "/?p=2&search2=current&search=a%20b"),
    ] {
        let url = search_url(id, &ctx, home).unwrap();
        assert_eq!(url.as_str(), format!("{}{path}", ctx.base), "{id}");
        assert!(matches!(parse(id, &ctx, "{}", 0), Err(Error::Parse)));
    }
    assert_eq!(search_url("u3c3", &ctx, ""), Err(Error::Parse));
}

#[test]
fn list_hash_categories_and_age_fields() {
    let now = date("2026-11-11").unwrap();
    let cells = "<td>1.5 MiB</td><td>1,024</td><td>7</td>";
    let body = format!(
        r#"<table><tr><td><div class="tt-name"><a href="/torrent/{HASH}.torrent"></a><a href="/item">Test &amp; Tools</a></div></td><td>8 days ago - in Music.</td>{cells}</tr></table>"#
    );
    let rows = parse("limetorrents", &context(), &body, now).unwrap();
    assert_eq!(rows[0].name, "Test & Tools");
    assert_eq!(rows[0].category, Some(Category::Music));
    assert_eq!(rows[0].published_at, Some(now - 8 * 86_400_000));
    assert_eq!(rows[0].size_bytes, Some(1_572_864));
    assert_eq!(rows[0].seeders, Some(1024));
    assert_eq!(magnet_hash(&rows[0].magnet).as_deref(), Some(HASH));
    let row = |label| {
        format!(
            r#"<tr><td><div class="tt-name"><a href="/{HASH}/test">Example</a></div><span class="smallish">{label}</span></td><td>Yesterday</td>{cells}</tr>"#
        )
    };
    let body = format!(
        "<table>{}{}{}</table>",
        row("Music"),
        row("Adult"),
        row("Apps")
    );
    let ctx = Context {
        category: Category::Apps,
        limit: 1,
        hide_adult: true,
        ..context()
    };
    let rows = parse("torrentdownload", &ctx, &body, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].category, Some(Category::Apps));
    assert_eq!(
        dates::relative("1 year, 8 months", now),
        Some(now - 605 * 86_400_000)
    );
    assert_eq!(dates::relative("unknown", now), None);
}

#[test]
fn lists_without_hashes_defer_resolution_and_reject_foreign_details() {
    let cases = [
        (
            "therarbg",
            r#"<table><tr class="list-entry"><td class="n"><a href="/post-detail/42/item">Test</a></td><td class="se">20</td></tr></table>"#,
        ),
        (
            "torrentdownloads",
            r#"<div class="inner_container"><div class="grey_bar3"><p><a href="/torrent/42/item">Test</a></p><span></span><span>1</span><span>20</span><span>1 MiB</span></div></div>"#,
        ),
        (
            "ext",
            r#"<table class="search-table"><tr><a href="/detail" class="torrent-title-link">Test</a><a class="search-magnet-btn" data-id="42"></a><span class="add-block">Seeds</span><span>20</span></tr></table>"#,
        ),
        (
            "mypornclub",
            "<div class='torrent_element'><a data-alphaid='42'><span class='torrent_element_text_span'><b>NEW</b>Test<i>Badge</i></span></a><div class='torrent_element_info'><span class='teiv_seeders'>20</span></div></div>",
        ),
        (
            "xxxclub",
            r#"<div class="browsetableinside"><li><a href="/torrents/details/42">Test</a><span class="see">20</span></li></div>"#,
        ),
    ];
    for (id, html) in cases {
        let rows = parse(id, &context(), html, 0).unwrap();
        assert_eq!(rows.len(), 1, "{id}");
        assert_eq!(rows[0].name, "Test");
        assert_eq!(rows[0].info_hash, format!("{id}:42"));
        assert_eq!(rows[0].seeders, Some(20));
        assert!(rows[0].magnet.is_empty());
        if id == "ext" {
            assert!(
                parse(
                    id,
                    &context(),
                    &html.replace("/detail", "//elsewhere.test/detail"),
                    0
                )
                .unwrap()
                .is_empty()
            );
        }
    }
}

#[test]
fn provider_form_binds_the_requested_item() {
    let page = r#"<meta name="csrf-token" content="a+b/c="><a class="detail-magnet-link" data-id="18989911"></a><script>window.pageToken='tok'</script>"#;
    assert_eq!(
        ext_form(page, "ext:18989911", 1700000000).unwrap(),
        "torrent_id=18989911&download_type=magnet&timestamp=1700000000&hmac=1f67975c83c5827e0754d2f2fd2bf914a7744bb68047d8b7f73368d8cdf50ada&sessid=a%2Bb%2Fc%3D"
    );
    assert_eq!(ext_form(page, "ext:1", 1700000000), Err(Error::Parse));
    assert_eq!(
        ext_form("<html></html>", "ext:18989911", 1700000000),
        Err(Error::Parse)
    );
}

#[test]
fn local_dates_duplicate_hashes_and_promotions() {
    let magnet = format!(r#"<a href="magnet:?xt=urn:btih:{HASH}">Get</a>"#);
    let row = format!(
        r#"<tr><td></td><td><a href="/view?id=12">Test</a></td><td>{magnet}</td><td>1 GiB</td><td>2026-02-10 05:00</td></tr>"#
    );
    let ad = row.replace("/view?id=12", "https://elsewhere.test/");
    let rows = parse(
        "u3c3",
        &context(),
        &format!("<table>{ad}{row}{row}</table>"),
        0,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].published_at, date("2026-02-09T21:00:00Z"));
    let body = format!(
        r#"<table><tr><td>24 Апр 24</td><td>{magnet}<a href="/torrent/1/">Test</a></td><td>20 MB</td></tr></table>"#
    );
    let rows = parse("xxxtracker", &context(), &body, 0).unwrap();
    assert_eq!(rows[0].published_at, date("2024-04-24"));
    assert_eq!(rows[0].size_bytes, Some(20_000_000));
}

#[tokio::test]
async fn unrequested_adult_sources_and_cross_origin_details_do_not_fetch() {
    let ctx = Context {
        hide_adult: true,
        ..context()
    };
    let client = reqwest::Client::new();
    for id in ["mypornclub", "xxxclub", "xxxtracker", "u3c3"] {
        assert!(search(id, &ctx, &client).await.unwrap().is_empty());
    }
    let mut row = Row {
        detail_url: Some("https://elsewhere.test/page".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve("therarbg", &ctx, &client, &mut row).await,
        Err(Error::Blocked)
    );
}
