use mgl_feeds::*;
use std::collections::HashSet;

#[test]
fn shared_maglev_vectors() {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("rule-vectors.json")).unwrap();
    assert_eq!(rows.len(), 34);
    for row in rows {
        let rule = &row["rule"];
        let title = row["title"].as_str().unwrap();
        let seen = serde_json::from_value(row["seenEpisodes"].clone()).unwrap();
        let rule = Rule::new(
            rule["include"].as_str().unwrap(),
            rule["exclude"].as_str().unwrap(),
            rule["episodes"] == "new_only",
        );
        let note = &row["note"];
        assert_eq!(row["expect"]["match"], rule.matches(title, &seen), "{note}");
        assert_eq!(
            row["expect"]["episode"].as_str(),
            episode_key(title).as_deref(),
            "{note}"
        );
        if let Some(key) = row["expect"].get("key") {
            assert_eq!(key.as_str(), episode_identity(title).as_deref(), "{note}");
        }
    }
}

#[test]
fn rss_priorities_cdata_and_restricted_schemes() {
    let items=parse(r#"<rss xmlns:t="urn:torznab"><channel>
        <item><guid>a</guid><title><![CDATA[Other & more]]></title><link>https://example.org/view</link>
        <enclosure url="https://example.org/raw" type="application/x-bittorrent"/></item>
        <item><title>b</title><link>https://example.org/b.torrent</link>
        <t:magnetURI>magnet:?xt=x&amp;dn=title</t:magnetURI><t:magnetURI>magnet:?xt=y</t:magnetURI></item>
        <item><title>c</title><link>file:///c.torrent</link>
        <enclosure url="content://local" type="application/x-bittorrent"/></item>
        <item><title>A B</title><t:attr name="infohash" value="DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD"/></item>
        <item><guid>e</guid><enclosure url="https://example.org/archive.torrent"/>
        <t:attr name="magneturl" value="magnet:?xt=z"/></item>
        <item><title>Podcast</title><enclosure url="https://example.org/a.mp3" type="audio/mpeg"/></item>
        <item/>
        </channel></rss>"#).unwrap();
    assert_eq!(items.len(), 6);
    assert_eq!(items[0].title, "Other & more");
    assert_eq!(items[0].source.as_deref(), Some("https://example.org/raw"));
    assert_eq!(items[1].source.as_deref(), Some("magnet:?xt=x&dn=title"));
    assert!(items[2].source.is_none());
    assert_eq!(
        items[3].source.as_deref(),
        Some("magnet:?xt=urn:btih:dddddddddddddddddddddddddddddddddddddddd&dn=A+B")
    );
    assert_eq!(items[4].source.as_deref(), Some("magnet:?xt=z"));
    assert!(items[5].source.is_none());
}

#[test]
fn atom_first_poll_and_oldest_episode() {
    let items=parse(r#"<feed xmlns="http://www.w3.org/2005/Atom">
      <entry><title>Show S01E01</title><id>second</id><link rel="enclosure" href="https://example.org/a.torrent"/></entry>
      <entry><title>Show S01E01</title><id>first</id><link href="https://example.org/b.torrent"/></entry>
      </feed>"#).unwrap();
    assert_eq!(
        items[0].source.as_deref(),
        Some("https://example.org/a.torrent")
    );
    let seen = HashSet::new();
    let rule = Rule::new("show", "", true);
    let initial = select(&items, &rule, None, &seen, |_| true);
    assert_eq!(initial.new_guids, ["first", "second"]);
    assert!(initial.matches.is_empty());
    let plan = select(&items, &rule, Some(&seen), &seen, |_| true);
    assert_eq!(plan.matches.len(), 1);
    assert_eq!(plan.matches[0].guid, "first");
    assert!(select(&items, &rule, Some(&seen), &seen, |_| false)
        .matches
        .is_empty());
}

#[test]
fn bounded_xml() {
    assert!(matches!(
        parse(&" ".repeat(MAX_BYTES + 1)),
        Err(Error::TooLarge)
    ));
    assert!(parse("<!DOCTYPE rss><rss/>").is_err());
    assert!(parse("<rss><item><item/></item></rss>").is_err());
    assert!(parse("<rss><item>").is_err());
}

#[test]
fn malformed_exclusion_is_reported() {
    let rule = Rule::new("", "/bad(/", false);
    assert!(!rule.is_valid());
    assert!(rule.matches("item", &HashSet::new()));
    assert!(Rule::new("series", "/sample/", true).is_valid());
}
