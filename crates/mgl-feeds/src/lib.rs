//! RSS, Atom and torznab item parsing and filtering, ported from Maglev
//! v1.8 FeedParser.kt, FeedRuleMatcher.kt and FeedWorker.kt.
//!
//! Feed data is untrusted. The parser does no I/O. Validate the returned
//! source through your downloader's network policy before admission.
//!
//! ```
//! use mgl_feeds::{parse, Rule};
//! let items = parse("<rss><channel><item><title>Show S02E01</title>\
//!     <link>https://example.org/show.torrent</link></item></channel></rss>")?;
//! let rule = Rule::new("Show", "sample", true);
//! assert!(rule.matches(&items[0].title, &Default::default()));
//! # Ok::<(), mgl_feeds::Error>(())
//! ```

mod rules;
use roxmltree::{Document, Node, ParsingOptions};
pub use rules::*;

/// The original feed worker's response size limit, in UTF-8 bytes.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("feed exceeds the 2 MiB limit")]
    TooLarge,
    #[error("nested feed entry")]
    NestedItem,
    #[error("invalid feed XML")]
    InvalidXml(#[from] roxmltree::Error),
}

/// GUID is local to the feed. A title or source may contain sensitive data.
#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub guid: String,
    /// A magnet or web URL candidate. No request has been made.
    pub source: Option<String>,
}

fn magnet(value: &str) -> bool {
    value
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
}
fn fetchable(value: &str) -> bool {
    magnet(value)
        || ["http://", "https://"].iter().any(|p| {
            value
                .get(..p.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(p))
        })
}
fn torrentish(value: &str) -> bool {
    magnet(value)
        || value
            .split('?')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .ends_with(".torrent")
}
fn attr<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(key))
        .map(|a| a.value())
}
fn text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn item(root: Node<'_, '_>) -> Option<Item> {
    let mut title = String::new();
    let mut guid = String::new();
    let mut link = String::new();
    let mut enclosure = None;
    let mut direct = None;
    let mut hash = None;
    for n in root.descendants().skip(1).filter(Node::is_element) {
        match n.tag_name().name().to_ascii_lowercase().as_str() {
            "title" => title = text(n),
            "guid" | "id" => guid = text(n),
            "link" => match (attr(n, "href"), attr(n, "rel")) {
                (Some(url), Some("enclosure")) => {
                    enclosure.get_or_insert(url);
                }
                (Some(url), rel)
                    if link.is_empty() || rel.is_none() || rel == Some("alternate") =>
                {
                    link = url.to_owned()
                }
                (None, _) => link = text(n),
                _ => {}
            },
            "enclosure" => {
                if let Some(url) = attr(n, "url") {
                    if torrentish(url)
                        || attr(n, "type")
                            .is_some_and(|t| t.to_ascii_lowercase().contains("bittorrent"))
                    {
                        enclosure.get_or_insert(url);
                    }
                }
            }
            "attr" => match attr(n, "name")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "magneturl" => {
                    if let Some(value) = attr(n, "value").filter(|v| magnet(v)) {
                        direct = Some(value.to_owned());
                    }
                }
                "infohash" => hash = attr(n, "value").map(String::from),
                _ => {}
            },
            "magneturl" | "magneturi" if direct.is_none() => {
                let value = text(n);
                if magnet(&value) {
                    direct = Some(value)
                }
            }
            "infohash" => hash = Some(text(n)),
            _ => {}
        }
    }
    let source = direct
        .or_else(|| {
            enclosure
                .map(str::trim)
                .filter(|s| fetchable(s))
                .map(String::from)
        })
        .or_else(|| (torrentish(&link) && fetchable(&link)).then(|| link.clone()))
        .or_else(|| magnet(&guid).then(|| guid.clone()))
        .or_else(|| {
            let h = hash.as_deref()?.trim();
            if h.len() != 40 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let mut result = format!("magnet:?xt=urn:btih:{}", h.to_ascii_lowercase());
            if !title.is_empty() {
                result.push_str("&dn=");
                result.extend(form_urlencoded::byte_serialize(title.as_bytes()));
            }
            Some(result)
        });
    if guid.is_empty() {
        guid = link;
    }
    if guid.is_empty() {
        guid = title.clone();
    }
    (!guid.is_empty()).then_some(Item {
        title,
        guid,
        source,
    })
}

/// Read a bounded UTF-8 XML document in source order. DTDs and nested entries
/// are rejected. Namespace prefixes do not affect recognized local names.
pub fn parse(xml: &str) -> Result<Vec<Item>, Error> {
    if xml.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )?;
    let mut items = Vec::new();
    let mut end = 0;
    for node in doc.descendants().filter(Node::is_element) {
        let tag = node.tag_name().name();
        if tag.eq_ignore_ascii_case("item") || tag.eq_ignore_ascii_case("entry") {
            if node.range().start < end {
                return Err(Error::NestedItem);
            }
            end = node.range().end;
            items.extend(item(node));
        }
    }
    Ok(items)
}
