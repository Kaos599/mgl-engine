//! Keep markup and literal CDATA separate, including item boundaries. Some
//! indexers emit torznab:attr without a matching namespace declaration.
use super::{Enclosure, Error, HashMap, Item};
use quick_xml::{
    Reader,
    escape::{resolve_xml_entity, unescape},
    events::{BytesStart, Event},
};

fn attributes(tag: &BytesStart<'_>) -> Result<HashMap<String, String>, Error> {
    let mut out = HashMap::new();
    for attr in tag.attributes() {
        let attr = attr.map_err(|_| Error::Parse)?;
        let key = std::str::from_utf8(attr.key.as_ref())
            .map_err(|_| Error::Parse)?
            .to_ascii_lowercase();
        // Keep raw whitespace until magnet parsing, which strips tabs and
        // newlines like the URL parser. XML normalization replaces them by spaces.
        let raw = std::str::from_utf8(&attr.value).map_err(|_| Error::Parse)?;
        let value = unescape(raw).map_err(|_| Error::Parse)?.into_owned();
        if out.insert(key, value).is_some() {
            return Err(Error::Parse);
        }
    }
    Ok(out)
}

impl Item {
    fn begin(&mut self, field: &str, tag: &BytesStart<'_>) -> Result<(), Error> {
        match field {
            "torznab:attr" | "newznab:attr" => {
                let mut map = attributes(tag)?;
                if let Some(name) = map.remove("name") {
                    self.attrs
                        .entry(name.trim().to_ascii_lowercase())
                        .or_default()
                        .push(map.remove("value").unwrap_or_default());
                }
            }
            "prowlarrindexer" => {
                self.tags
                    .entry("type".into())
                    .or_default()
                    .push(attributes(tag)?.remove("type").unwrap_or_default());
            }
            "enclosure" => {
                let mut map = attributes(tag)?;
                let mime = map
                    .get("type")
                    .and_then(|t| t.split(';').next())
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if !mime.starts_with("image/") {
                    self.enclosures.push(Enclosure {
                        url: map.remove("url").unwrap_or_default(),
                        length: map.get("length").and_then(|s| s.trim().parse().ok()),
                        mime,
                    });
                }
            }
            _ => (),
        }
        Ok(())
    }
}

pub(super) fn read(body: &str, mut emit: impl FnMut(Item)) -> Result<(), Error> {
    let mut reader = Reader::from_str(body);
    reader.config_mut().expand_empty_elements = true;
    let mut root = false;
    let mut depth = 0;
    let mut item = Item::default();
    let mut item_depth = None;
    let mut field = String::new();
    let mut text = String::new();
    loop {
        match reader.read_event().map_err(|_| Error::Parse)? {
            Event::Start(tag) => {
                let name = std::str::from_utf8(tag.name().as_ref())
                    .map_err(|_| Error::Parse)?
                    .to_ascii_lowercase();
                if name == "error" {
                    return Err(Error::Indexer);
                }
                if depth == 0 {
                    if root || !matches!(name.as_str(), "rss" | "channel") {
                        return Err(Error::Parse);
                    }
                    root = true;
                }
                depth += 1;
                if name == "item" {
                    if item_depth.replace(depth).is_some() {
                        return Err(Error::Parse);
                    }
                } else if let Some(start) = item_depth {
                    if depth == start + 1 {
                        item.begin(&name, &tag)?;
                        if matches!(
                            name.as_str(),
                            "title" | "type" | "link" | "size" | "pubdate" | "comments" | "guid"
                        ) {
                            field = name;
                            text.clear();
                        }
                    } else if !field.is_empty() {
                        // A nested type tag must never authorize public discovery.
                        if field == "type" {
                            item.tags
                                .entry("type".into())
                                .or_default()
                                .push(String::new())
                        }
                        field.clear();
                    }
                }
            }
            Event::End(_) => {
                if let Some(start) = item_depth {
                    if start == depth {
                        emit(std::mem::take(&mut item));
                        item_depth = None;
                    } else if depth == start + 1 && !field.is_empty() {
                        item.tags
                            .entry(std::mem::take(&mut field))
                            .or_default()
                            .push(text.trim().to_owned());
                    }
                }
                depth -= 1;
            }
            Event::Text(t) => {
                let s = t.decode().map_err(|_| Error::Parse)?;
                if depth == 0 && !s.trim().is_empty() {
                    return Err(Error::Parse);
                }
                if !field.is_empty() {
                    text.push_str(&s)
                }
            }
            Event::CData(data) if !field.is_empty() => {
                text.push_str(&data.decode().map_err(|_| Error::Parse)?)
            }
            Event::GeneralRef(reference) if !field.is_empty() => {
                if let Some(c) = reference.resolve_char_ref().map_err(|_| Error::Parse)? {
                    text.push(c);
                } else {
                    let name = reference.decode().map_err(|_| Error::Parse)?;
                    text.push_str(resolve_xml_entity(&name).ok_or(Error::Parse)?);
                }
            }
            Event::DocType(_) => return Err(Error::Parse),
            Event::Eof => {
                return if root && depth == 0 {
                    Ok(())
                } else {
                    Err(Error::Parse)
                };
            }
            _ => (),
        }
    }
}
