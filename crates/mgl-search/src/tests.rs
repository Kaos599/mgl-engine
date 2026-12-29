use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

async fn server(handler: impl Fn(&str, &str) -> String + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let origin = base.clone();
    tokio::spawn(async move {
        loop {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut lines = BufReader::new(&mut conn).lines();
            let Some(first) = lines.next_line().await.unwrap() else {
                continue;
            };
            while !lines.next_line().await.unwrap().unwrap().is_empty() {}
            let body = handler(&origin, first.split_whitespace().nth(1).unwrap());
            let _ = conn
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    base
}

const HASH: &str = "0123456789012345678901234567890123456789";
fn item(hash: &str, title: &str, attrs: &str) -> String {
    format!(
        "<item><title>{title}</title><torznab:attr name='infohash' value='{hash}'/>{attrs}</item>"
    )
}
fn index(id: &str, base: &str) -> Indexer {
    Indexer::torznab(id, base, "test-key").unwrap()
}

#[test]
fn provider_registry_and_defaults() {
    assert_eq!(PROVIDERS.len(), 46);
    assert_eq!(
        PROVIDERS.iter().map(|p| p.id).collect::<HashSet<_>>().len(),
        46
    );
    let q = Query::defaults("sample");
    assert_eq!(
        q.indexers.iter().map(Indexer::id).collect::<Vec<_>>(),
        ["knaben", "archive", "nyaa", "yts", "gutenberg", "librivox"]
    );
    for p in PROVIDERS {
        assert!(p.mirrors.iter().all(|s| public_https(s)));
        if p.adult {
            assert!(!Indexer::builtin(p.id).unwrap().eligible(&q))
        }
    }
    assert_eq!(date("4/18/2019"), date("2019-04-18"));
    assert!(first_magnet(&format!("<script>magnet:?xt=urn:btih:{HASH}</script>")).is_none());
}

#[tokio::test]
async fn timeouts_partial_failures_health_and_ranking() {
    let good=server(|_,_|{
        let mut feed=String::from("<rss><channel>");
        for (i,(name,seeds,size)) in [("Other",80,40),("Ubuntu Linux",2,60),("Unshared",0,50),("Ubuntu Linux Demo",4,99)].into_iter().enumerate(){
            feed+=&item(&format!("{:040x}",i+1),name,&format!("<type>public</type><size>{size}</size><torznab:attr name='seeders' value='{seeds}'/>"));
        }
        feed+&item(HASH,"Unknown","<type>public</type>")+"</channel></rss>"
    }).await;
    let bad = server(|_, _| "<error description='test-key'/>".into()).await;
    let stalled = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow = format!("http://{}", stalled.local_addr().unwrap());
    let engine = Search::new().unwrap();
    let mut q = Query::new(
        "ubuntu linux",
        vec![
            index("slow", &slow),
            index("good", &good),
            index("bad", &bad),
        ],
    );
    q.timeout = Duration::from_secs(1);
    let progress = Mutex::new(vec![]);
    let reply = engine
        .search_with_progress(&q, |s| progress.lock().unwrap().push(s.id.clone()))
        .await
        .unwrap();
    assert_eq!(reply.sources()[0].error, Some(Error::Timeout));
    assert_eq!(progress.lock().unwrap().last().unwrap(), "torznab:slow");
    assert_eq!(reply.sources()[2].error, Some(Error::Indexer));
    assert_eq!(
        reply
            .results()
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Ubuntu Linux Demo", "Ubuntu Linux", "Other", "Unknown"]
    );
    assert!(!serde_json::to_string(&reply).unwrap().contains("test-key"));
    q.indexers.remove(0);
    q.sort = Sort::Seeders;
    q.max_size = Some(70);
    let reply = engine.search(&q).await.unwrap();
    assert_eq!(reply.results().len(), 3);
    assert_eq!(reply.results()[0].name, "Other");
    q.sort = Sort::Size;
    assert_eq!(
        engine.search(&q).await.unwrap().results()[0].name,
        "Ubuntu Linux"
    );
    assert_eq!(
        engine.search(&q).await.unwrap().sources()[1].error,
        Some(Error::Unavailable)
    );
}

#[tokio::test]
async fn hidden_private_policy_follows_deferred_hash() {
    let site = server(|_, path| {
        if path.starts_with("/search/") {
            r#"<table><tr><a href="/torrent/9/demo/">demo</a></tr></table>"#.into()
        } else {
            format!(r#"<a href="magnet:?xt=urn:btih:{HASH}">Get</a>"#)
        }
    })
    .await;
    let home=server(|_,_|format!("<rss><channel>{}</channel></rss>",item(HASH,"Hidden",&format!("<type>private</type><torznab:attr name='seeders' value='0'/><link><![CDATA[magnet:?xt=urn:btih:{HASH}&tr=https://example.org/pass]]></link>")))).await;
    let mut q = Query::new(
        "demo",
        vec![
            Indexer::mirror("x1337", &site).unwrap(),
            index("lab", &home),
        ],
    );
    let engine = Search::new().unwrap();
    let reply = engine.search(&q).await.unwrap();
    assert_eq!(reply.results().len(), 1);
    let Download::Magnet(m) = reply.resolve("x1337:9").await.unwrap() else {
        panic!()
    };
    assert!(m.contains("x.maglev.private=1") && !m.contains("opentrackr"));
    q.indexers.pop();
    assert_ne!(
        reply.results()[0].selection,
        engine.search(&q).await.unwrap().results()[0].selection
    );
}

#[tokio::test]
async fn restricted_rows_survive_filters_and_tracked_magnet_wins() {
    let a = server(|_, _| {
        format!(
            "<rss><channel>{}</channel></rss>",
            item(
                HASH,
                "Untracked",
                "<torznab:attr name='seeders' value='99'/>"
            )
        )
    })
    .await;
    let b = server(|_, _| {
        format!(
            "<rss><channel>{}</channel></rss>",
            item(
                HASH,
                "Tracked",
                &format!(
                    "<link><![CDATA[magnet:?tr=https://example.org/t&xt=urn:btih:{HASH}]]></link>"
                )
            )
        )
    })
    .await;
    let c = server(|_, _| {
        format!(
            "<rss><channel>{}</channel></rss>",
            item(
                HASH,
                "Filtered",
                "<type>private</type><torznab:attr name='category' value='6000'/>"
            )
        )
    })
    .await;
    let mut q = Query::new("demo", vec![index("a", &a), index("b", &b)]);
    let engine = Search::new().unwrap();
    let reply = engine.search(&q).await.unwrap();
    assert_eq!(reply.results()[0].name, "Tracked");
    assert_eq!(reply.results()[0].seeders, Some(99));
    q.indexers.push(index("c", &c));
    assert!(engine.search(&q).await.unwrap().results().is_empty());
}

#[tokio::test]
async fn signed_private_file_requires_matching_hash() {
    const META: &str = "d8:announce26:https://example.org/secret4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:12345678901234567890ee";
    let hash = librqbit_core::torrent_metainfo::torrent_from_bytes(META.as_bytes())
        .unwrap()
        .info_hash
        .as_string();
    let base=server(move |base,path|{
        if path.starts_with("/download"){return META.into()}
        let link=format!("<type>private</type><enclosure url='{base}/download?key=token' type='application/x-bittorrent'/>");
        format!("<rss><channel>{}{}</channel></rss>",item(&hash,"Right",&link),item(HASH,"Wrong",&link))
    }).await;
    let q = Query::new("demo", vec![index("home", &base)]);
    let reply = Search::new().unwrap().search(&q).await.unwrap();
    assert!(!serde_json::to_string(&reply).unwrap().contains("token"));
    let Download::PrivateFile(bytes) = reply.resolve(&reply.results()[0].id).await.unwrap() else {
        panic!()
    };
    assert_eq!(bytes, META.as_bytes());
    assert!(matches!(reply.resolve(HASH).await, Err(Error::Parse)));
}
