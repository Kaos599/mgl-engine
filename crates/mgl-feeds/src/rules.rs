use crate::Item;
use regex::{Regex, RegexBuilder};
use std::{collections::HashSet, sync::LazyLock};

static SEASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)s([0-9]{1,2})e([0-9]{1,3})").unwrap());
static SHORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b([0-9]{1,2})x([0-9]{2,3})\b").unwrap());
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s-\s([0-9]{1,4})(?:v[0-9]+)?(?:[\s\[(.]|$)").unwrap());
static GROUPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());
static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[._\-]+").unwrap());
static QUALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:web ?dl|web ?rip|blu ?ray|h ?26[45]|x ?26[45])\b").unwrap());

const TAGS: &[&str] = &[
    "480p", "576p", "720p", "1080p", "1440p", "2160p", "4k", "uhd", "hd", "web", "webdl", "webrip",
    "bluray", "bdrip", "brrip", "hdrip", "hdtv", "dvdrip", "remux", "x264", "x265", "h264", "h265",
    "hevc", "avc", "xvid", "aac", "ac3", "10bit", "hdr", "proper", "repack",
];

/// Source-compatible key such as s2e3. For a range use the first episode.
pub fn episode_key(title: &str) -> Option<String> {
    if let Some(c) = SEASON.captures(title).or_else(|| SHORT.captures(title)) {
        return Some(format!(
            "s{}e{}",
            c[1].parse::<u16>().ok()?,
            c[2].parse::<u16>().ok()?
        ));
    }
    let c = NUMBER.captures(title)?;
    Some(format!("s1e{}", c[1].parse::<u16>().ok()?))
}

/// Normalize the show name, preserving year-only titles.
pub fn show_name(title: &str) -> String {
    let Some(start) = [&*SEASON, &*SHORT, &*NUMBER]
        .iter()
        .filter_map(|r| r.find(title).map(|m| m.start()))
        .min()
    else {
        return String::new();
    };
    let base = GROUPS.replace_all(&title[..start], " ").to_lowercase();
    let normalized = SEPARATORS.replace_all(&base, " ");
    let clean = QUALITY.replace_all(&normalized, |c: &regex::Captures<'_>| c[0].replace(' ', ""));
    let words: Vec<_> = clean.split_whitespace().collect();
    let named: Vec<_> = words
        .iter()
        .copied()
        .filter(|w| !TAGS.contains(w))
        .collect();
    let no_year: Vec<_> = named
        .iter()
        .copied()
        .filter(|w| !(w.len() == 4 && w.parse::<u16>().is_ok_and(|y| (1900..2100).contains(&y))))
        .collect();
    if !no_year.is_empty() {
        no_year.join(" ")
    } else if !named.is_empty() {
        named.join(" ")
    } else {
        words.join(" ")
    }
}

/// Show-qualified episode key used for successful adds and in-flight jobs.
pub fn episode_identity(title: &str) -> Option<String> {
    Some(format!("{}|{}", show_name(title), episode_key(title)?))
}

enum Pattern {
    Words(Vec<String>),
    Re(Regex),
    Invalid,
}

impl Pattern {
    fn parse(value: &str) -> Self {
        let value = value.trim();
        if value.len() > 2 && value.starts_with('/') && value.ends_with('/') {
            return RegexBuilder::new(&value[1..value.len() - 1])
                .case_insensitive(true)
                .size_limit(2 * 1024 * 1024)
                .build()
                .map_or(Self::Invalid, Self::Re);
        }
        Self::Words(value.split_whitespace().map(str::to_lowercase).collect())
    }
    fn test(&self, title: &str, lower: &str, all: bool) -> bool {
        match self {
            Self::Invalid => false,
            Self::Re(re) => re.is_match(title),
            Self::Words(words) if all => words.iter().all(|w| lower.contains(w)),
            Self::Words(words) => words.iter().any(|w| lower.contains(w)),
        }
    }
}

/// One precompiled feed rule. The caller chooses enabled rules per feed.
pub struct Rule {
    include: Pattern,
    exclude: Pattern,
    new_only: bool,
}

impl Rule {
    /// Include all words and exclude any matching word. Slash-delimited
    /// expressions use Rust's case-insensitive regex syntax. Invalid or
    /// unsupported expressions never match, including exclusions.
    pub fn new(include: &str, exclude: &str, new_only: bool) -> Self {
        Self {
            include: Pattern::parse(include),
            exclude: Pattern::parse(exclude),
            new_only,
        }
    }
    /// Check this before enabling a rule. A malformed exclusion alone will
    /// not block an item under Maglev's matching semantics.
    pub fn is_valid(&self) -> bool {
        !matches!(self.include, Pattern::Invalid) && !matches!(self.exclude, Pattern::Invalid)
    }

    /// Combine completed and pending episode keys when calling. Legacy bare
    /// keys suppress that episode across shows.
    pub fn matches(&self, title: &str, seen: &HashSet<String>) -> bool {
        let lower = title.to_lowercase();
        if !self.include.test(title, &lower, true) || self.exclude.test(title, &lower, false) {
            return false;
        }
        if self.new_only {
            if let Some(key) = episode_key(title) {
                return !seen.contains(&key)
                    && !seen.contains(&format!("{}|{key}", show_name(title)));
            }
        }
        true
    }
}

/// Result of one poll. Persist the GUIDs and pending work atomically. Commit
/// episode keys as seen only after the corresponding add succeeds.
pub struct Batch<'a> {
    pub new_guids: Vec<&'a str>,
    pub matches: Vec<&'a Item>,
}

/// Select matches in oldest-first order for a single feed and rule. Pass None
/// on the first fetch to remember existing entries without downloading them.
/// Each feed needs its own GUID set, and each rule its own episode set.
/// The admission callback can reject unsupported or untrusted sources.
pub fn select<'a>(
    items: &'a [Item],
    rule: &Rule,
    prior: Option<&HashSet<String>>,
    episodes: &HashSet<String>,
    mut allowed: impl FnMut(&str) -> bool,
) -> Batch<'a> {
    let mut batch = Batch {
        new_guids: Vec::new(),
        matches: Vec::new(),
    };
    let mut pending = HashSet::new();
    let mut seen = HashSet::new();
    for item in items.iter().rev() {
        if prior.is_some_and(|s| s.contains(&item.guid)) || !seen.insert(&item.guid) {
            continue;
        }
        batch.new_guids.push(&item.guid);
        if prior.is_none()
            || !item.source.as_deref().is_some_and(&mut allowed)
            || !rule.matches(&item.title, episodes)
        {
            continue;
        }
        if rule.new_only {
            if let Some(identity) = episode_identity(&item.title) {
                if !pending.insert(identity) {
                    continue;
                }
            }
        }
        batch.matches.push(item);
    }
    batch
}
