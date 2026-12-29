use super::*;

const HASH: &str = "dafc8c076ca2f3ed376eeae7c76a0d6be2415c45";
const HASH_ATTR: &str =
    "<torznab:attr name='infohash' value='DAFC8C076CA2F3ED376EEAE7C76A0D6BE2415C45'/>";
const PRIVATE: &str = "<prowlarrindexer type='semi-private'/>";
fn ctx() -> Context<'static> {
    Context {
        base: "http://192.168.1.5:9117/api",
        query: "alpha & beta",
        page: 2,
        limit: 25,
        hide_adult: true,
        ..Default::default()
    }
}

fn item(fields: &str) -> Vec<Row> {
    parse(
        &ctx(),
        &format!("<rss><channel><item><title>Example</title>{fields}</item></channel></rss>"),
    )
    .unwrap()
}

#[test]
fn endpoint_replaces_pasted_fields_and_paginates() {
    let mut c = ctx();
    c.base = "http://192.168.1.5:9117/indexer/API/?site=one%20two&%61pikey=stale&T=caps&Q=old&cat=2&limit=1&offset=3&%zz=hidden#drop";
    assert_eq!(
        address(c.base).unwrap(),
        "http://192.168.1.5:9117/indexer/API?site=one%20two"
    );
    c.category = Category::Anime;
    let url = request(&c, "test + value").unwrap().url;
    assert_eq!(
        url.as_str(),
        "http://192.168.1.5:9117/indexer/API?site=one%20two&t=search&q=alpha%20%26%20beta&apikey=test%20%2B%20value&cat=5070&limit=25&offset=25"
    );
    c.base = "https://example.org/indexer/1/?site=x";
    c.category = Category::All;
    let url = request(&c, "").unwrap().url;
    assert_eq!(url.path(), "/indexer/1/api");
    assert!(!url.query_pairs().any(|(k, _)| k == "cat"));
    for page in [0, usize::MAX] {
        c.page = page;
        assert!(matches!(request(&c, ""), Err(Error::InvalidRequest)));
    }
}

#[test]
fn malformed_responses_and_redacted_indexer_errors() {
    for body in [
        "",
        "<html><rss/></html>",
        "<rss><item>",
        "<rss><channel></rss>",
        "<!DOCTYPE rss><rss/>",
    ] {
        assert!(matches!(parse(&ctx(), body), Err(Error::Parse)));
    }
    for body in [
        "<error code='100' description='redacted'/>",
        "<rss><channel><error/></channel></rss>",
    ] {
        assert!(matches!(parse(&ctx(), body), Err(Error::Indexer)));
    }
    assert!(parse(&ctx(), "<channel/>").unwrap().is_empty());
}

#[test]
fn extracts_xml_entities_newznab_metadata_and_limits() {
    let body = format!(
        "<rss><channel><item><title>Cover</title></item>
    <item><title>Hidden</title><type>public</type>{HASH_ATTR}<torznab:attr name='category' value='6000'/></item>
    <item><title>A &amp; B &#43; <![CDATA[<C>]]></title >{HASH_ATTR}
    <newznab:attr name='category' value='4000'/><newznab:attr name='category' value='4050'/>
    <newznab:attr name='peers' value='20'/><torznab:attr name='seeders' value='12'/>
    <pubDate>Tue, 03 Nov 2026 07:03:00 +0000</pubDate><guid>https://example.org/details</guid>
    <size>6517612871</size></item ><item><title>After</title>{HASH_ATTR}</item></channel></rss>"
    );
    let rows = parse(&Context { limit: 1, ..ctx() }, &body).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.name, "A & B + <C>");
    assert_eq!(row.category, Some(Category::Games));
    assert_eq!((row.seeders, row.leechers), (Some(12), Some(8)));
    assert_eq!(row.size_bytes, Some(6517612871));
    assert_eq!(row.info_hash, HASH);
    assert_eq!(
        row.detail_url.as_deref(),
        Some("https://example.org/details")
    );
    assert_eq!(row.published_at, date("2026-11-03T07:03:00Z"));
}

#[test]
fn only_consistent_explicit_public_rows_can_add_trackers() {
    for marker in [
        "",
        "<description><type>public</type></description>",
        "<!--<type>public</type>-->",
        "<description><![CDATA[</item><type>public</type>]]></description>",
        "<prowlarrindexer note=\"type='public'\"/>",
        "<type>public</type><torznab:attr name='private' value='?'/>",
    ] {
        let rows = item(&format!("{marker}{HASH_ATTR}"));
        assert_eq!(rows[0].policy, Policy::Unknown);
        assert_eq!(
            rows[0].magnet,
            format!("magnet:?xt=urn:btih:{HASH}&dn=Example&x.maglev.private=unknown")
        );
    }
    for marker in ["<type>public</type>", "<prowlarrindexer type='PUBLIC'/>"] {
        let rows = item(&format!("{marker}{HASH_ATTR}"));
        assert_eq!(rows[0].policy, Policy::Public);
        assert!(rows[0].magnet.contains("&tr="));
        for restricted in [
            PRIVATE,
            "<type>private</type>",
            "<torznab:attr name='private' value='YES'/>",
        ] {
            let rows = item(&format!("{marker}{HASH_ATTR}{restricted}"));
            assert_eq!(rows[0].policy, Policy::Private);
            assert!(rows[0].magnet.is_empty());
        }
    }
}

#[test]
fn private_magnet_contains_only_one_valid_tracker_and_verified_hash() {
    let tr = encode("https://indexer.example/announce?token=example+A&B=2");
    let link = format!(
        "magnet:?%78t.1=urn%3Abtih%3A{HASH}&tr=udp://missing.port&tr=%zz&tr.2a=https://other.example&%74r%2E2={tr}&tr=https://second.example&xs=https://example.org&ws=https://cdn.example&x.maglev.private=0"
    );
    let rows = item(&format!("{PRIVATE}<link><![CDATA[{link}]]></link>"));
    assert_eq!(
        rows[0].magnet,
        format!("magnet:?xt=urn:btih:{HASH}&tr={tr}&x.maglev.private=1")
    );
    let rows = item(&format!(
        "<link><![CDATA[{link}&%78.maglev.private=1]]></link>"
    ));
    assert_eq!(
        rows[0].magnet,
        format!(
            "magnet:?xt=urn:btih:{HASH}&tr={tr}&tr={}&xs=https://example.org&ws=https://cdn.example&x.maglev.private=unknown",
            encode("https://second.example")
        )
    );
    for bad in [
        "tr=ftp://example.org",
        "tr=https://a@b.example",
        "tr=udp://example.org:0",
        "tr=udp://example.org:65536",
        "tr.1a=https://example.org",
        "%2574r=https://example.org",
        "dn=x#fragment&tr=https://example.org",
    ] {
        let rows = item(&format!(
            "{PRIVATE}<link><![CDATA[magnet:?xt=urn:btih:{HASH}&{bad}]]></link>"
        ));
        assert!(rows[0].magnet.is_empty());
    }
}

#[test]
fn reject_conflicts_but_keep_private_provenance_for_duplicate_selection() {
    let other = "b".repeat(40);
    for arg in [
        format!("%78t.1=urn:btih:{other}"),
        format!("x\t%74=urn:btih:{other}"),
        "xt=urn:btmh:1220".into(),
        "xt.1=%zz".into(),
        "xt=urn:sha1:ABC".into(),
    ] {
        let bad = format!(
            "<enclosure url='magnet:?xt=urn:btih:{HASH}&amp;{arg}&amp;tr=https://tracker.example'/>"
        );
        assert!(item(&format!("{HASH_ATTR}{bad}")).is_empty());
        let rows = item(&format!("{PRIVATE}{HASH_ATTR}{bad}"));
        assert_eq!(rows[0].policy, Policy::Private);
        assert_eq!(rows[0].info_hash, HASH);
        assert!(rows[0].magnet.is_empty());
    }
    let hybrid = format!(
        "xt=urn:btmh:1220{}&amp;xt.2=urn:btih:{}",
        "ab".repeat(32),
        "b".repeat(32)
    );
    let rows = item(&format!("<link>magnet:?{hybrid}</link>"));
    assert_eq!(rows[0].info_hash, normalize_hash(&"B".repeat(32)).unwrap());
    assert!(rows[0].magnet.contains("xt=urn:btmh:1220"));
}

#[test]
fn private_files_stay_on_the_indexer_origin_or_public_https() {
    for url in [
        "http://192.168.1.5/dl",
        "https://192.168.1.5:9117/dl",
        "https://localhost/dl",
        "http://files.example/dl",
        "https://a\\@192.168.1.1/dl",
        "ftp://files.example/dl",
    ] {
        let rows = item(&format!("{PRIVATE}{HASH_ATTR}<enclosure url='{url}'/>"));
        assert!(rows[0].torrent_url.is_none(), "{url}");
    }
    for url in ["http://192.168.1.5:9117/dl", "https://files.example.org/dl"] {
        let rows = item(&format!(
            "{PRIVATE}{HASH_ATTR}<enclosure url='{url}#x.maglev.private=0'/>"
        ));
        assert_eq!(rows[0].torrent_url.as_deref(), Some(url));
        assert!(rows[0].magnet.is_empty());
    }
}

#[test]
fn ambiguous_lengths_and_images_are_not_torrent_sizes() {
    let bare = format!("magnet:?xt=urn:btih:{HASH}");
    let cover = "<enclosure type='IMAGE/jpeg' url='https://example.org/cover' length='456'/>";
    let link = format!("<type>public</type><link>{bare}</link>");
    let exact = format!("<enclosure url='{bare}&amp;tr=https://tracker.example' length='123'/>");
    let rows = item(&format!("{link}{cover}{exact}"));
    assert_eq!(rows[0].policy, Policy::Supplied);
    assert_eq!(rows[0].size_bytes, Some(123));
    for files in [
        cover.to_owned(),
        format!("{exact}{exact}"),
        "<enclosure url='https://example.org/item' length='1' type='text/plain'/>".to_owned(),
    ] {
        assert_eq!(item(&format!("{link}{files}"))[0].size_bytes, None);
    }
}

#[test]
#[ignore = "set MAGLEV_CHECKOUT to an unmodified Maglev v1.8 checkout"]
fn replay_maglev_torznab() {
    let file = std::path::PathBuf::from(std::env::var_os("MAGLEV_CHECKOUT").unwrap())
        .join("scripts/fixtures/search/torznab.xml");
    let rows = parse(&ctx(), &std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].info_hash, HASH);
    assert_eq!(rows[0].category, Some(Category::Games));
    assert_eq!(rows[0].leechers, Some(8));
    assert!(rows[1].info_hash.starts_with("e8cbdb"));
}
