//! Media classification from Maglev v1.8 FoundClassifier.kt. Consumers
//! supply observations. This crate neither captures nor requests traffic.
//!
//! ```
//! use mgl_sniffer::{by_mime, Stream};
//! let item = by_mime("https://example.org/player", "application/dash+xml").unwrap();
//! assert_eq!(item.stream, Some(Stream::Dash));
//! ```

use url::Url;

/// General file kind inferred from host-provided evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Image,
    Document,
    Other,
}

/// Manifest format. Media segments may also have video or audio extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Hls,
    Dash,
}

/// Classification only. MIME and file extensions do not prove that a file
/// is safe to open or execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classified {
    pub kind: Kind,
    pub extension: Option<String>,
    pub stream: Option<Stream>,
    pub installer: bool,
}

fn web(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

fn extension(url: &Url) -> Option<String> {
    let leaf = url.path_segments()?.next_back()?;
    let (_, ext) = leaf.rsplit_once('.')?;
    ((1..=7).contains(&ext.len()) && ext.bytes().all(|c| c.is_ascii_alphanumeric()))
        .then(|| ext.to_ascii_lowercase())
}
fn classified(kind: Kind, ext: Option<String>) -> Classified {
    Classified {
        kind,
        extension: ext,
        stream: None,
        installer: false,
    }
}

fn known(ext: &str) -> Option<Classified> {
    use Kind::*;
    let kind = match ext {
        "m3u8" | "mpd" | "mp4" | "m4v" | "webm" | "mkv" | "mov" | "avi" | "ts" => Video,
        "mp3" | "m4a" | "aac" | "flac" | "ogg" | "opus" | "wav" => Audio,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "bmp" | "svg" => Image,
        "pdf" | "epub" | "mobi" | "djvu" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx"
        | "odt" | "ods" | "odp" | "txt" | "rtf" | "csv" | "md" => Document,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "apk" | "exe" | "dmg"
        | "torrent" | "srt" | "vtt" | "ass" | "msi" | "bat" | "cmd" | "scr" => Other,
        _ => return None,
    };
    let mut item = classified(kind, Some(ext.to_owned()));
    item.installer = matches!(ext, "apk" | "exe" | "msi" | "dmg" | "bat" | "cmd" | "scr");
    item.stream = match ext {
        "m3u8" => Some(Stream::Hls),
        "mpd" => Some(Stream::Dash),
        _ => None,
    };
    Some(item)
}

/// Page links use known extensions first, then a media element hint.
pub fn page(raw: &str, hint: Option<Kind>) -> Option<Classified> {
    let ext = extension(&web(raw)?);
    ext.as_deref().and_then(known).or_else(|| {
        hint.filter(|kind| matches!(kind, Kind::Video | Kind::Audio | Kind::Image))
            .map(|kind| classified(kind, ext))
    })
}

/// Request metadata can identify an extensionless media request if it has
/// both Range and an audio/video Accept. Suppress numbered TS fragments
/// after seeing an HLS manifest.
pub fn network(
    raw: &str,
    accept: Option<&str>,
    has_range: bool,
    hls_seen: bool,
) -> Option<Classified> {
    let url = web(raw)?;
    let ext = extension(&url);
    if let Some(item) = ext.as_deref().and_then(known) {
        if item.extension.as_deref() == Some("ts")
            && hls_seen
            && url
                .path_segments()?
                .next_back()?
                .bytes()
                .any(|c| c.is_ascii_digit())
        {
            return None;
        }
        return matches!(item.kind, Kind::Audio | Kind::Video).then_some(item);
    }
    if !has_range {
        return None;
    }
    let accept = accept?.trim().to_ascii_lowercase();
    if accept.starts_with("video/") {
        Some(classified(Kind::Video, ext))
    } else if accept.starts_with("audio/") {
        Some(classified(Kind::Audio, ext))
    } else {
        None
    }
}

/// A playlist MIME type can identify a manifest behind an unrelated extension.
pub fn by_mime(raw: &str, mime: &str) -> Option<Classified> {
    web(raw)?;
    match mime.split(';').next()?.trim().to_ascii_lowercase().as_str() {
        "application/vnd.apple.mpegurl"
        | "application/x-mpegurl"
        | "audio/mpegurl"
        | "audio/x-mpegurl" => known("m3u8"),
        "application/dash+xml" => known("mpd"),
        _ => None,
    }
}

/// A player loaded an unknown resource before any HLS evidence.
pub fn loaded(raw: &str, media: Kind, hls_seen: bool) -> Option<Classified> {
    let ext = extension(&web(raw)?);
    if hls_seen
        || !matches!(media, Kind::Audio | Kind::Video)
        || ext.as_deref().and_then(known).is_some()
    {
        return None;
    }
    Some(classified(media, ext))
}

/// Type inferred by a host from the first bytes of a complete file.
pub fn whole(raw: &str, mime: &str) -> Option<Classified> {
    if extension(&web(raw)?).as_deref().and_then(known).is_some() {
        return None;
    }
    let ext = match mime {
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" | "audio/webm" => "webm",
        "video/x-matroska" => "mkv",
        "audio/mp4" => "m4a",
        "audio/mpeg" => "mp3",
        "audio/flac" => "flac",
        "audio/ogg" => "ogg",
        "audio/wav" => "wav",
        _ => return None,
    };
    Some(classified(
        if mime.starts_with("video/") {
            Kind::Video
        } else {
            Kind::Audio
        },
        Some(ext.to_owned()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_and_unnamed() {
        assert_eq!(
            network("https://x.test/a.MP4?token=a.txt", None, false, false)
                .unwrap()
                .kind,
            Kind::Video
        );
        assert!(network("https://x.test/a.jpg", Some("video/*"), true, false).is_none());
        assert!(network("https://x.test/a", Some("audio/*"), false, false).is_none());
        assert_eq!(
            network("https://x.test/a", Some("audio/*"), true, false)
                .unwrap()
                .kind,
            Kind::Audio
        );
        assert!(
            page("https://x.test/a.exe", Some(Kind::Video))
                .unwrap()
                .installer
        );
        assert_eq!(
            page("https://x.test/get", Some(Kind::Image)).unwrap().kind,
            Kind::Image
        );
        assert_eq!(
            whole("https://x.test/raw", "audio/webm").unwrap().kind,
            Kind::Audio
        );
        assert!(whole("https://x.test/raw.avi", "audio/webm").is_none());
    }
    #[test]
    fn stream_detection() {
        assert_eq!(
            by_mime(
                "https://x.test/file.jpg",
                "Application/X-MpegURL; charset=utf-8"
            )
            .unwrap()
            .stream,
            Some(Stream::Hls)
        );
        assert_eq!(
            network("https://x.test/stream.mpd", None, false, false)
                .unwrap()
                .stream,
            Some(Stream::Dash)
        );
        assert!(network("https://x.test/frag012.ts", None, true, true).is_none());
        assert!(network("https://x.test/file.ts?v=2", None, true, true).is_some());
        assert!(loaded("https://x.test/f", Kind::Audio, true).is_none());
        assert!(loaded("https://x.test/f", Kind::Audio, false).is_some());
    }
    #[test]
    fn ignore_non_web_schemes() {
        for url in [
            "data:video/mp4,a",
            "blob:https://x.test/x.mp4",
            "file:///movie.mp4",
            "invalid.mp4",
        ] {
            assert!(page(url, Some(Kind::Video)).is_none());
            assert!(by_mime(url, "application/dash+xml").is_none());
            assert!(network(url, None, false, false).is_none());
        }
    }
}
