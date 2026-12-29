use super::*;
use std::{cell::Cell, future::ready};

const HASH: &str = "1234567890abcdeffedcba098765432112345678";
const OTHER: &str = "a1234567890abcdeffedcba09876543211234567";

fn context() -> Context<'static> {
    Context {
        base: "https://index.example.org/",
        query: "My A&B",
        page: 1,
        limit: 12,
        hide_adult: true,
        ..Default::default()
    }
}

fn ignored(_: Request) -> std::future::Ready<Result<String, Error>> {
    panic!("unexpected request")
}

#[tokio::test]
async fn knaben_posts_category_paging_and_visibility_then_checks_magnets() {
    let ctx = Context {
        category: Category::Apps,
        page: 3,
        limit: 400,
        ..context()
    };
    let magnet = format!("magnet:?xt=urn:btih:{HASH}&tr=https%3A%2F%2Ftracker.example.org");
    let (rows, _) = run("knaben", &ctx, |req| {
        assert_eq!(req.url.path(), "/v1");
        assert_eq!(req.body.unwrap(),json!({
            "query":"My A&B", "search_field":"title", "order_by":"seeders", "order_direction":"desc",
            "size":300,"from":800,"hide_unsafe":true,"hide_xxx":true,"categories":[4000000]
        }));
        ready(Ok(json!({"hits":[
            {"title":"No hash"},
            {"title":"Suppressed","hash":HASH,"categoryId":["5000123"]},
            {"title":"Build", "magnetUrl":magnet, "categoryId":[4000100], "seeders":0, "peers":"7",
                "bytes":"10000000001","date":"2025-01-02T03:04:05+00:00"},
            {"title":"Other","magnetUrl":magnet,"hash":OTHER}
        ]}).to_string()))
    }).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].category, Some(Category::Apps));
    assert_eq!(rows[0].magnet, magnet);
    assert_eq!(
        (rows[0].seeders, rows[0].leechers, rows[0].size_bytes),
        (Some(0), Some(7), Some(10_000_000_001))
    );
    assert_eq!(rows[0].published_at, Some(1_735_787_045_000));
    assert_eq!(magnet_hash(&rows[1].magnet).as_deref(), Some(OTHER));
}

#[tokio::test]
async fn archive_filters_lucene_and_keeps_the_archive_file_and_web_seed() {
    let ctx = Context {
        query: " a:+(b) * ",
        category: Category::Books,
        ..context()
    };
    let (rows,_) = run("archive",&ctx,|req|{
        assert!(req.body.is_none());
        assert_eq!(req.url.query_pairs().find(|(k,_)|k=="q").unwrap().1,"title:(a b) AND btih:* AND mediatype:(texts)");
        ready(Ok(json!({"response":{"docs":[
            {"identifier":"no-torrent"},
            {"identifier":"../escape", "btih":HASH},
            {"identifier":["book_1"], "title":"Book", "btih":[HASH],"item_size":"17","mediatype":["texts"]}
        ]}}).to_string()))
    }).await.unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.seeders, None);
    assert_eq!(row.category, Some(Category::Books));
    assert_eq!(
        row.torrent_url.as_deref(),
        Some("https://archive.org/download/book_1/book_1_archive.torrent")
    );
    assert!(
        row.magnet
            .contains("&ws=https%3A%2F%2Farchive.org%2Fdownload%2F")
    );
    assert_eq!(
        row.detail_url.as_deref(),
        Some("https://index.example.org/details/book_1")
    );
    run(
        "archive",
        &Context {
            query: "*?(",
            ..context()
        },
        ignored,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn tpb_trust_allowlist_and_category_filter_run_before_limit() {
    let ctx = Context {
        trusted_only: true,
        category: Category::Tv,
        limit: 1,
        ..context()
    };
    let (rows,_) = run("tpb",&ctx,|req|{
        assert_eq!(req.url.query(),Some("q=My%20A%26B&cat=200"));
        ready(Ok(json!([
            {"id":"0","info_hash":HASH,"name":"No results","status":"trusted"},
            {"id":1,"info_hash":HASH,"name":"Unknown","status":"unverified"},
            {"id":2,"info_hash":HASH,"name":"Hidden","category":"599","status":"admin"},
            {"id":"3","info_hash":HASH,"name":"A &amp; B","category":"208","status":" VIP ","added":"123"},
            {"id":4,"info_hash":OTHER,"name":"Later","status":"helper"}
        ]).to_string()))
    }).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "A & B");
    assert_eq!(rows[0].category, Some(Category::Tv));
    assert_eq!(rows[0].published_at, Some(123_000));
    run(
        "tpb",
        &Context {
            page: 2,
            ..context()
        },
        ignored,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn torrentscsv_returns_cursor_without_cross_query_state() {
    let (rows, next) = run("torrentscsv", &context(), |req| {
        assert_eq!(req.url.query(), Some("q=My%20A%26B&size=12"));
        ready(Ok(json!({"next":"17","torrents":[
            {"name":"Image","infohash":HASH,"seeders":"5","leechers":"0","created_unix":123}
        ]})
        .to_string()))
    })
    .await
    .unwrap();
    assert_eq!(next, Some(17));
    assert_eq!(rows[0].published_at, Some(123_000));
    let ctx = Context {
        page: 2,
        ..context()
    };
    run("torrentscsv", &ctx, ignored).await.unwrap();
    let (_, next) = run("torrentscsv", &Context { after: next, ..ctx }, |req| {
        assert_eq!(req.url.query(), Some("q=My%20A%26B&size=12&after=17"));
        ready(Ok(r#"{"torrents":[]}"#.into()))
    })
    .await
    .unwrap();
    assert_eq!(next, None);
}

#[tokio::test]
async fn yts_expands_qualities_only_adding_types_for_ties() {
    let (rows, _) = run(
        "yts",
        &Context {
            limit: 100,
            ..context()
        },
        |req| {
            assert!(
                req.url
                    .as_str()
                    .ends_with("query_term=My%20A%26B&limit=50&page=1")
            );
            ready(Ok(json!({"status":"ok","data":{"movies":[{"title_long":"Demo (2020)","torrents":[
            {"quality":"1080p","type":"web","hash":HASH,"url":"https://cdn.example.org/one"},
            {"quality":"1080p","type":"bluray","hash":OTHER,"url":"http://cdn.example.org/two"},
            {"quality":"720p","type":"web","hash":HASH,"date_uploaded_unix":"7"}
        ]}]}}).to_string()))
        },
    )
    .await
    .unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        [
            "Demo (2020) 1080p web",
            "Demo (2020) 1080p bluray",
            "Demo (2020) 720p"
        ]
    );
    assert!(rows[0].torrent_url.is_some());
    assert!(rows[1].torrent_url.is_none());
    assert_eq!(rows[2].published_at, Some(7000));
    assert!(
        rows::parse("yts", &json!({"data":{"movie_count":0}}), &context())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        rows::parse("yts", &json!({"status":"error"}), &context()).err(),
        Some(Error::Indexer)
    );
}

#[tokio::test]
async fn eztv_looks_up_only_a_series_and_cleans_display_names() {
    let (rows,_) = run("eztv",&context(),|req|{
        let response = match req.url.host_str().unwrap(){
            "v2.sg.media-imdb.com" => {
                assert_eq!(req.url.path(),"/suggestion/m/my%20a%26b.json");
                json!({"d":[{"qid":"movie","id":"tt1"},{"qid":"tvSeries","id":"tt4&x=5"},{"qid":"tvMiniSeries","id":"tt0012"}]})
            }
            "index.example.org" => {
                assert_eq!(req.url.query(),Some("imdb_id=0012&limit=12&page=1"));
                json!({"torrents":[
                    {"hash":HASH.to_uppercase(),"magnet_url":"magnet:?dn=Demo+S01%20%5BEZTV%5D","torrent_url":"https://cdn.example.org/file"},
                    {"hash":OTHER,"magnet_url":"magnet:?dn=bad%xx","title":"Fallback EZTV"}
                ]})
            }
            _ => panic!("unexpected host")
        };
        ready(Ok(response.to_string()))
    }).await.unwrap();
    assert_eq!(rows[0].info_hash, HASH);
    assert_eq!(rows[0].name, "Demo+S01");
    assert_eq!(rows[1].name, "Fallback");
    assert_eq!(rows[1].category, Some(Category::Tv));
    let (empty, _) = run("eztv", &context(), |req| {
        assert_eq!(req.url.host_str(), Some("v2.sg.media-imdb.com"));
        ready(Ok(r#"{"d":[]}"#.into()))
    })
    .await
    .unwrap();
    assert!(empty.is_empty());
}

#[tokio::test]
async fn gutenberg_opds_only_offers_direct_epubs_for_numeric_book_ids() {
    let (rows, _) = run("gutenberg", &context(), |req| {
        assert_eq!(req.url.path(), "/ebooks/search.opds/");
        ready(Ok(r#"<feed xmlns="http://www.w3.org/2005/Atom">
            <entry><id>/authors/10.opds</id><title>A</title></entry>
            <entry><id>/ebooks/11.opds</id><title>A &amp; B</title><content>Author</content></entry>
            <entry><id>/ebooks/12/../13.opds</id><title>Z</title></entry>
        </feed>"#
            .into()))
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.info_hash, "gutenberg:11");
    assert_eq!(row.name, "A & B - Author");
    assert_eq!(
        row.direct_url.as_deref(),
        Some("https://index.example.org/ebooks/11.epub3.images")
    );
    assert!(row.magnet.is_empty() && row.seeders.is_none() && row.size_bytes.is_none());
    run(
        "gutenberg",
        &Context {
            category: Category::Music,
            ..context()
        },
        ignored,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn librivox_combines_author_and_title_accepting_404_only_for_empty_results() {
    let (rows,_) = run("librivox",&context(),|req|{
        let mut books=vec![json!({"id":"4","title":"My &amp; Book", "url_zip_file":"https://cdn.example.org/A B.zip",
            "authors":[{"first_name":"A","last_name":"B"}]})];
        match req.url.query().unwrap() {
            "author=A%26B&format=json&limit=12"=>books.push(json!({"id":7,"title":"Other","url_zip_file":"https://cdn.example.org/7.zip"})),
            "title=My%20A%26B&format=json&limit=12"=>books.push(json!({"id":5,"title":"No","url_zip_file":"http://cdn.example.org/A.zip"})),
            _=>panic!("unexpected query")
        }
        ready(Ok(json!({"books":books}).to_string()))
    }).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "My & Book - A B (audiobook)");
    assert_eq!(
        rows[0].direct_url.as_deref(),
        Some("https://cdn.example.org/A%20B.zip")
    );
    assert_eq!(rows[1].info_hash, "librivox:7");
    assert!(
        run("librivox", &context(), |_| ready(Err(Error::NotFound)))
            .await
            .unwrap()
            .0
            .is_empty()
    );
    assert_eq!(
        run("librivox", &context(), |_| ready(Err(Error::Network)))
            .await
            .err(),
        Some(Error::Network)
    );
}

#[tokio::test]
async fn epublibre_returns_only_same_origin_books_for_later_resolution() {
    let (rows, _) = run("epublibre", &context(), |req| {
        assert!(req.url.path().ends_with("/My%20A%26B/ajax"));
        ready(Ok(
            json!({"contenido":r#"<div class="span2"><a id="stk" href="/libro/detalle/47">
            <div class="texto-portada"><h2>Author</h2><h1>Title</h1></div>
            <div class="span2"><a id="stk" href="https://other.example.org/book">
            <div class="texto-portada"><h1>External</h1></div>"#})
            .to_string(),
        ))
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Title - Author");
    assert_eq!(rows[0].info_hash, "epublibre:47");
    assert!(rows[0].magnet.is_empty() && rows[0].direct_url.is_none());
}

#[tokio::test]
async fn anilibria_bounds_release_fanout_and_skips_failed_lookups() {
    let calls = Cell::new(0);
    let (rows, _) = run("anilibria", &context(), |req| {
        calls.set(calls.get() + 1);
        match req.url.path() {
            "/api/v1/app/search/releases" => ready(Ok(Value::Array(
                (1..=12)
                    .map(|n| json!({"id":n,"name":{"english":"Demo"}}))
                    .collect(),
            )
            .to_string())),
            "/api/v1/anime/torrents/release/2" => ready(Ok(
                json!([{"hash":HASH,"size":16,"seeders":"9"}]).to_string(),
            )),
            _ => ready(Err(Error::Network)),
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.get(), 11);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Demo");
    assert_eq!(rows[0].seeders, Some(9));
}

#[tokio::test]
async fn anime_feeds_handle_hidden_releases_sizes_and_missing_counts() {
    let (rows, _) = run("nekobt", &context(), |_| {
        ready(Ok(json!({"data":{"results":[
            {"infohash":HASH,"title":"No","hidden":true},
            {"infohash":HASH,"title":"Not yet","waiting_approve":true},
            {"infohash":OTHER,"title":"Demo","uploaded_at":1122,"filesize":"777"}
        ]}})
        .to_string()))
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].published_at, Some(1122));
    assert_eq!(rows[0].size_bytes, Some(777));
    let (rows,_) = run("bangumimoe",&context(),|req|{
        assert_eq!(req.body,Some(json!({"query":"My A&B"})));
        ready(Ok(json!({"torrents":[{"magnet":format!("magnet:?xt=urn:btih:{HASH}"), "title":"Demo","size":"1.5 GB"}]}).to_string()))
    }).await.unwrap();
    assert_eq!(rows[0].size_bytes, Some(1_500_000_000));
    let (rows, _) = run("subsplease", &context(), |_| {
        ready(Ok(json!({"Demo":{
        "show":"Demo","episode":"07","downloads":[
            {"magnet":"magnet:?xt=urn:btih:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB&dn=Demo%2001&xl=123"},
            {"magnet":format!("magnet:?xt=urn:btih:{HASH}"),"res":"720"}
        ]
    }}).to_string()))
    })
    .await
    .unwrap();
    assert_eq!(rows[0].name, "Demo 01");
    assert_eq!(rows[0].size_bytes, Some(123));
    assert_eq!(rows[0].seeders, None);
    assert_eq!(rows[1].name, "[SubsPlease] Demo - 07 (720p)");
}

#[tokio::test]
async fn dht_indexes_strip_highlighting_and_preserve_unknown_counts() {
    let (rows, _) = run("btsow", &context(), |req| {
        assert_eq!(req.body, Some(json!([{"search":"My A&B"},12,1])));
        ready(Ok(
            json!({"data":[{"name":"<em>Linux</em>\u{200b}.iso","hash":HASH}]}).to_string(),
        ))
    })
    .await
    .unwrap();
    assert_eq!(rows[0].name, "Linux.iso");
    assert_eq!(rows[0].seeders, None);
    let (rows,_) = run("filemood",&context(),|req|{
        assert_eq!(req.url.query(),Some("q=My%20A%26B+in%3Atitle"));
        ready(Ok(format!(r#"<table><tr><td class="dn-title"><a href="/linux-{HASH}.html"><b>Linux</b>.iso</a></td>
            <td class="dn-size">6.5 GB</td><td class="dn-status">1918/70</td></tr></table>"#)))
    }).await.unwrap();
    assert_eq!(rows[0].name, "Linux.iso");
    assert_eq!(
        (rows[0].seeders, rows[0].leechers, rows[0].size_bytes),
        (Some(1918), Some(70), Some(6_500_000_000))
    );
}

#[tokio::test]
async fn wrong_shape_does_not_turn_into_a_successful_empty_search() {
    for id in [
        "knaben",
        "yts",
        "tpb",
        "archive",
        "torrentscsv",
        "eztv",
        "subsplease",
        "gutenberg",
        "librivox",
        "epublibre",
        "anilibria",
        "nekobt",
        "bangumimoe",
        "filemood",
        "btsow",
    ] {
        assert_eq!(
            run(id, &context(), |_| ready(Ok("null".into())))
                .await
                .err(),
            Some(Error::Parse),
            "{id}"
        );
    }
}

#[test]
fn oversized_shared_fields_cannot_expand_into_every_movie_variant() {
    let data = json!({"data":{"movies":[{
        "title":"z".repeat(16*1024+1),
        "torrents":[{"hash":HASH},{"hash":OTHER}]
    }]}});
    assert!(rows::parse("yts", &data, &context()).unwrap().is_empty());
}

/// Exercise Maglev's recorded v1.8 responses without redistributing the fixtures.
#[tokio::test]
#[ignore = "requires MAGLEV_CHECKOUT pointing to a Maglev v1.8 checkout"]
async fn replay_maglev_json_providers() {
    let root = std::path::PathBuf::from(std::env::var_os("MAGLEV_CHECKOUT").unwrap())
        .join("scripts/fixtures/search");
    for (id, file, minimum) in [
        ("knaben", "knaben.json", 2),
        ("archive", "archive.json", 3),
        ("torrentscsv", "torrentscsv.json", 3),
        ("yts", "yts.json", 4),
        ("tpb", "tpb.json", 3),
        ("eztv", "eztv.json", 3),
        ("subsplease", "subsplease.json", 4),
        ("nekobt", "nekobt_search.json", 15),
        ("bangumimoe", "bangumimoe_search.json", 15),
        ("anilibria", "anilibria_torrents_9542.json", 2),
        ("btsow", "btsow_search.json", 5),
        ("filemood", "filemood_search.html", 15),
        ("gutenberg", "gutenberg_search.xml", 4),
        ("librivox", "librivox_title.json", 3),
        ("epublibre", "epublibre_search.json", 5),
    ] {
        let ctx = Context {
            base: if id == "epublibre" {
                "https://epublibre.org"
            } else {
                context().base
            },
            limit: 200,
            ..context()
        };
        let (rows, _) = run(id, &ctx, |req| {
            let file = match id {
                "eztv" if req.url.path().starts_with("/suggestion/") => "imdb_suggest.json",
                "eztv" => {
                    assert!(req.url.as_str().contains("imdb_id=0903747"));
                    file
                }
                "librivox" if req.url.query().unwrap().starts_with("author=") => {
                    "librivox_author.json"
                }
                "anilibria" if req.url.path().ends_with("/app/search/releases") => {
                    "anilibria_releases.json"
                }
                "anilibria" if !req.url.path().ends_with("/release/9542") => {
                    return ready(Err(Error::Network));
                }
                _ => file,
            };
            ready(Ok(std::fs::read_to_string(root.join(file)).unwrap()))
        })
        .await
        .unwrap();
        assert!(
            rows.len() >= minimum,
            "{id} returned just {} rows",
            rows.len()
        );
        for row in &rows {
            assert!(!row.name.is_empty(), "{id}");
            match id {
                "gutenberg" | "librivox" => {
                    assert!(row.magnet.is_empty() && row.direct_url.is_some())
                }
                "epublibre" => assert!(row.magnet.is_empty() && row.detail_url.is_some()),
                _ => assert_eq!(
                    magnet_hash(&row.magnet).as_ref(),
                    Some(&row.info_hash),
                    "{id}"
                ),
            }
        }
        match id {
            "btsow" => assert_eq!(rows[0].name, "ubuntu-24.04.2-desktop-amd64.iso"),
            "filemood" => assert_eq!(rows[0].name, "ubuntu-26.04.1-desktop-amd64.iso"),
            "nekobt" => assert_eq!(rows[0].published_at, Some(1_787_099_818_069)),
            "bangumimoe" => assert_eq!(rows[0].size_bytes, Some(52_020_000_000)),
            "anilibria" => assert_eq!(rows[0].seeders, Some(114)),
            "gutenberg" => assert!(
                rows.iter()
                    .any(|r| r.name == "Pride and Prejudice - Jane Austen")
            ),
            "librivox" => assert_eq!(
                rows[0].name,
                "Pride and Prejudice - Jane Austen (audiobook)"
            ),
            "eztv" => assert_eq!(rows[0].published_at, Some(1_556_999_716_000)),
            _ => {}
        }
    }
}
