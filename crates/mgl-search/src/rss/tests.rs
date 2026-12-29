use super::*;

const HASH: &str = "1234567890abcdef1234567890abcdef12345678";

fn context() -> Context<'static> {
    Context {
        base: "https://example.org",
        query: "one & two",
        page: 1,
        limit: 10,
        hide_adult: true,
        ..Default::default()
    }
}

#[test]
fn query_paths_pages_and_disabled_sources() {
    let mut ctx = context();
    ctx.category = Category::Games;
    ctx.page = 3;
    for (id, path) in [
        ("nyaa", "/?page=rss&f=0&c=6_2&q=one%20%26%20two&p=3"),
        (
            "dmhy",
            "/topics/list/page/3?keyword=one%20%26%20two&sort_id=9&team_id=0&order=date-desc",
        ),
        ("acgrip", "/.xml?term=one%20%26%20two&page=3"),
        ("animetosho", "/search?q=one%20%26%20two&page=3"),
    ] {
        assert_eq!(
            endpoint(id, &ctx).unwrap().unwrap().as_str(),
            format!("{}{path}", ctx.base)
        );
    }
    for id in [
        "mikan",
        "anirena",
        "tokyotoshokan",
        "showrss",
        "torrentkitty",
    ] {
        assert!(endpoint(id, &ctx).unwrap().is_none());
    }
    ctx.page = 1;
    for id in ["sukebei", "zeromagnet", "showrss"] {
        assert!(endpoint(id, &ctx).unwrap().is_none());
    }
    ctx.category = Category::Tv;
    let url = endpoint("showrss", &ctx).unwrap().unwrap();
    assert_eq!(url.path(), "/other/all.rss");
    assert_eq!(url.query(), None);
    ctx.hide_adult = false;
    assert!(
        endpoint("sukebei", &ctx)
            .unwrap()
            .unwrap()
            .as_str()
            .contains("&c=0_0&")
    );
}

#[test]
fn nyaa_size_date_detail_link_and_adult_policy() {
    let body = format!(
        r#"<rss xmlns:nyaa="https://example.org/ns"><channel>
        <item><title>missing hash</title></item><item>
        <title>Demo &amp; Notes</title><nyaa:infoHash>{HASH}</nyaa:infoHash>
        <guid>https://example.org/view/42</guid><link>https://example.org/download/42.torrent</link>
        <nyaa:categoryId>6_2</nyaa:categoryId><nyaa:size>624 MiB</nyaa:size>
        <nyaa:seeders>0</nyaa:seeders><nyaa:leechers>4</nyaa:leechers>
        <pubDate>Tue, 03 Nov 2009 07:03:00 -0000</pubDate>
        </item></channel></rss>"#
    );
    let mut ctx = context();
    let rows = parse("nyaa", &ctx, &body).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.name, "Demo & Notes");
    assert_eq!(row.info_hash, HASH);
    assert_eq!(row.category, Some(Category::Games));
    assert_eq!(row.size_bytes, Some(624 * 1024 * 1024));
    assert_eq!((row.seeders, row.leechers), (Some(0), Some(4)));
    assert_eq!(row.published_at, Some(1_257_231_780_000));
    assert_eq!(
        row.torrent_url.as_deref(),
        Some("https://example.org/download/42.torrent")
    );
    assert!(row.magnet.contains(&encode(NYAA_TRACKER)));
    assert!(parse("sukebei", &ctx, &body).unwrap().is_empty());
    ctx.hide_adult = false;
    ctx.base = "https://other.example.org";
    let rows = parse("sukebei", &ctx, &body).unwrap();
    assert_eq!(rows[0].category, Some(Category::Adult));
    assert!(rows[0].torrent_url.is_none() && rows[0].detail_url.is_none());
    assert!(parse("nyaa", &ctx, "<html/>").is_err());
    assert!(parse("nyaa", &ctx, "<rss><item>").is_err());
}

#[test]
fn showrss_filters_before_limiting_and_checks_magnet_identity() {
    let body = format!(
        r#"<rss xmlns:tv="https://example.org"><channel>
        <item><title>Unrelated</title><tv:info_hash>{HASH}</tv:info_hash></item>
        <item><title>Season 03</title><tv:raw_title><![CDATA[Episode & notes]]></tv:raw_title>
        <tv:show_name>La Café!</tv:show_name><tv:info_hash>{HASH}</tv:info_hash>
        <link>magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</link></item>
        <item><title>Backup</title><link>magnet:?xt=urn:btih:{HASH}&amp;dn=Demo</link></item>
        </channel></rss>"#
    );
    let mut ctx = context();
    ctx.limit = 1;
    ctx.query = "Cafe-03 episode";
    let rows = parse("showrss", &ctx, &body).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Episode & notes");
    assert_eq!(magnet_hash(&rows[0].magnet).as_deref(), Some(HASH));
    ctx.query = "backup";
    assert!(
        parse("showrss", &ctx, &body).unwrap()[0]
            .magnet
            .ends_with("&dn=Demo")
    );
    ctx.query = "...";
    assert!(parse("showrss", &ctx, &body).unwrap().is_empty());
}

#[test]
fn deferred_rows_rebuild_urls_from_constrained_ids() {
    let mut ctx = context();
    ctx.base = "https://example.org/mirror/";
    let acg = r#"<rss xmlns:media="urn:media"><item><guid>https://other.example.org/t/37</guid>
        <title>A &amp;amp; B</title><media:content fileSize="456"/></item>
        <item><title>Invalid</title><guid>https://other.example.org/t/37?x=1</guid></item></rss>"#;
    let rows = parse("acgrip", &ctx, acg).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "A & B");
    assert!(rows[0].magnet.is_empty());
    assert_eq!(rows[0].info_hash, "acgrip:37");
    assert_eq!(
        rows[0].detail_url.as_deref(),
        Some("https://example.org/mirror/t/37")
    );
    assert_eq!(rows[0].size_bytes, Some(456));
    let ar = "<rss><item><title>[Audio] Demo</title><link>/torrent/00b-d</link>
        <description><![CDATA[Size: 5.7 GB | Metadata]]></description></item></rss>";
    let rows = parse("anirena", &ctx, ar).unwrap();
    assert_eq!(rows[0].category, Some(Category::Music));
    assert_eq!(rows[0].size_bytes, Some(5_700_000_000));
    assert_eq!(rows[0].name, "Demo");
    assert_eq!(
        anirena_hash(&format!(
            r#"<code data-label="Info Hash (SHA-1)">{HASH}</code>"#
        ))
        .unwrap(),
        HASH
    );
    assert!(anirena_hash(HASH).is_err());
    for invalid in [
        "",
        "../t/2",
        "/redirect",
        "https://example.org",
        "1?next=//example.org",
    ] {
        for id in ["anirena", "acgrip", "zeromagnet"] {
            assert!(detail_path(id, invalid).is_none());
        }
    }
}

#[test]
fn dmhy_and_mikan_parse_local_dates_and_linked_rows() {
    let ctx = context();
    let dmhy = r#"<table id="topic_list"><tr><td>2026/10/17 23:42</td>
        <td><a class="sort-31"></a></td><td><a href="/topics/view/demo">Demo <b>File</b></a></td>
        <td><a href="magnet:?xt=urn:btih:AEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIB"></a></td>
        <td>7.6GB</td><td>13</td><td>1</td></tr></table>"#;
    let rows = parse("dmhy", &ctx, dmhy).unwrap();
    assert_eq!(rows[0].name, "Demo File");
    assert_eq!(rows[0].category, Some(Category::Anime));
    assert_eq!(rows[0].info_hash, "01".repeat(20));
    assert_eq!((rows[0].seeders, rows[0].leechers), (Some(13), Some(1)));
    assert_eq!(rows[0].published_at, Some(1_792_251_720_000));
    let mikan = format!(
        r#"<table><tr class="js-search-results-row"><td></td>
        <td><a href="/Home/Episode/demo">A &#x26; B</a>
        <a data-clipboard-text="magnet:?xt=urn:btih:{HASH}"></a></td>
        <td>7.6GB</td><td>2026/10/17 23:42</td>
        <td><a href="/Download/demo.torrent"></a></td></tr></table>"#
    );
    let rows = parse("mikan", &ctx, &mikan).unwrap();
    assert_eq!(rows[0].name, "A & B");
    assert_eq!(rows[0].published_at, Some(1_792_251_720_000));
    assert_eq!(
        rows[0].torrent_url.as_deref(),
        Some("https://example.org/Download/demo.torrent")
    );
}

#[test]
fn anime_tosho_and_tokyo_count_stats_without_mixing_rows() {
    let ctx = context();
    let at = format!(
        r#"<div class="home_list_entry extra">
        <div class="link"><a href="/view/1">Demo</a></div>
        <span title="Total file size: 1,234 bytes">Seeders: 10 / Leechers: 3</span>
        <a href="https://nyaa.si/download/72.torrent">Torrent</a>
        <a href="magnet:?xt=urn:btih:{HASH}">Magnet</a></div>"#
    );
    let rows = parse("animetosho", &ctx, &at).unwrap();
    assert_eq!(rows[0].size_bytes, Some(1234));
    assert_eq!(rows[0].seeders, Some(10));
    assert_eq!(
        rows[0].torrent_url.as_deref(),
        Some("https://nyaa.si/download/72.torrent")
    );
    let tt = format!(
        r#"<table><tr class="category_1"><td class="sprite_cat-music"></td>
        <td class="desc-top"><a href="magnet:?xt=urn:btih:{HASH}">Magnet</a>
        <a href="sample.torrent">Demo</a></td></tr>
        <tr class="category_1"><td class="desc-bot">Size: 1.37GB | Date: 2025-01-16 23:19 UTC</td>
        <td>S: <span>4</span> L: <span>2</span></td></tr></table>"#
    );
    let rows = parse("tokyotoshokan", &ctx, &tt).unwrap();
    assert_eq!(rows[0].category, Some(Category::Music));
    assert_eq!((rows[0].seeders, rows[0].leechers), (Some(4), Some(2)));
    assert_eq!(rows[0].size_bytes, Some(1_370_000_000));
    assert!(
        parse("tokyotoshokan", &ctx, &tt.replace("music", "hanime"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn dht_directory_magnets_and_deferred_links() {
    let mut ctx = context();
    let tk = format!(
        r#"<table><tr><td class="name">Test</td><td class="size">223.04 kb</td>
        <td class="date">2026-07-20</td><td><a href="magnet:?xt=urn:btih:{HASH}&amp;dn=test"></a></td></tr></table>"#
    );
    let rows = parse("torrentkitty", &ctx, &tk).unwrap();
    assert!(rows[0].magnet.ends_with("&dn=test"));
    assert_eq!(rows[0].size_bytes, Some(223_040));
    let zero = r#"<table><tr><td class="result-title"><a href="/!abc1">Exam<mark>ple</mark>.bin</a></td>
        <td class="result-meta"><div>3.2GB</div><div class="result-date">2026-07-20</div></td></tr></table>"#;
    assert!(parse("zeromagnet", &ctx, zero).unwrap().is_empty());
    ctx.hide_adult = false;
    let rows = parse("zeromagnet", &ctx, zero).unwrap();
    assert_eq!(rows[0].info_hash, "zeromagnet:!abc1");
    assert_eq!(rows[0].name, "Example.bin");
    assert_eq!(rows[0].category, Some(Category::Adult));
    let input = format!(r#"<input value="magnet:?xt=urn:btih:{HASH}" id="input-magnet">"#);
    assert_eq!(topics::zero_magnet(&input).unwrap().0, HASH);
}

#[tokio::test]
async fn deferred_resolution_fetches_only_the_selected_mirror() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/mirror", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let torrent =
            "d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        let cases = [
            ("/mirror/t/37.torrent", torrent.to_owned()),
            (
                "/mirror/torrent/1ab-2",
                format!(r#"<code data-label="Info Hash">{HASH}</code>"#),
            ),
            (
                "/mirror/!demo",
                format!(r#"<input id="input-magnet" value="magnet:?xt=urn:btih:{HASH}">"#),
            ),
        ];
        for (path, body) in cases {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = tokio::io::BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
            while !line.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    });
    let ctx = Context {
        base: &base,
        hide_adult: false,
        ..context()
    };
    let http = client(true).unwrap();
    for (id, key) in [
        ("acgrip", "37"),
        ("anirena", "1ab-2"),
        ("zeromagnet", "!demo"),
    ] {
        let mut row = Row {
            name: "Demo".to_owned(),
            info_hash: format!("{id}:{key}"),
            detail_url: Some("https://ignored.invalid/".to_owned()),
            ..Row::default()
        };
        resolve(id, &ctx, &http, &mut row).await.unwrap();
        assert_eq!(magnet_hash(&row.magnet), Some(row.info_hash));
        assert!(row.torrent_url.is_none());
    }
    server.await.unwrap();
}

#[test]
#[ignore = "set MAGLEV_CHECKOUT to an unmodified Maglev v1.8 checkout"]
fn replay_search_fixtures() {
    let root = std::path::PathBuf::from(
        std::env::var_os("MAGLEV_CHECKOUT")
            .expect("set MAGLEV_CHECKOUT for the v1.8 fixture replay"),
    )
    .join("scripts/fixtures/search");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let ctx = Context {
        limit: 500,
        query: "Fiance",
        hide_adult: false,
        ..context()
    };
    for (id, file, min) in [
        ("nyaa", "nyaa.xml", 1),
        ("sukebei", "sukebei.xml", 1),
        ("showrss", "showrss_all.xml", 1),
        ("acgrip", "acgrip_search.xml", 5),
        ("anirena", "anirena_search.xml", 90),
        ("mikan", "mikan_search.html", 20),
        ("dmhy", "dmhy_search.html", 70),
        ("tokyotoshokan", "tokyotoshokan_search.html", 60),
        ("animetosho", "animetosho.html", 3),
        ("torrentkitty", "torrentkitty_search.html", 15),
        ("zeromagnet", "zeromagnet_search.html", 5),
    ] {
        let base = PROVIDERS.iter().find(|p| p.id == id).unwrap().mirrors[0];
        let rows = parse(id, &Context { base, ..ctx }, &read(file)).unwrap();
        assert!(rows.len() >= min, "{id}: {} rows", rows.len());
        assert!(rows.iter().all(|r| !r.name.is_empty()
            && (r.info_hash.starts_with(id)
                || magnet_hash(&r.magnet).as_ref() == Some(&r.info_hash))));
        assert!(rows[0].published_at.is_some(), "{id}");
        if matches!(
            id,
            "nyaa" | "sukebei" | "mikan" | "tokyotoshokan" | "animetosho"
        ) {
            assert!(rows.iter().any(|r| r.torrent_url.is_some()), "{id}");
        }
        let first = &rows[0];
        let stats = (first.size_bytes, first.seeders, first.leechers);
        match id {
            "dmhy" => assert_eq!(stats, (Some(7_600_000_000), Some(13), Some(1))),
            "tokyotoshokan" => assert_eq!(stats, (Some(1_370_000_000), Some(4), Some(2))),
            "animetosho" => assert_eq!(stats, (Some(33_343_733_854), Some(1), Some(242))),
            "acgrip" => assert_eq!(first.size_bytes, Some(1_455_723_520)),
            "torrentkitty" => assert_eq!(first.size_bytes, Some(223_040)),
            "zeromagnet" => assert_eq!(first.size_bytes, Some(2_090_000_000)),
            _ => {}
        }
    }
    assert!(anirena_hash(&read("anirena_detail.html")).is_ok());
    assert!(topics::zero_magnet(&read("zeromagnet_detail.html")).is_some());
}
