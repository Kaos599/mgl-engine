//! Maglev match.ts, adultName.ts and the stable sort from aggregate.ts.
use super::*;
use regex::Regex;
use std::{cmp::Reverse, collections::HashSet, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

pub(super) fn words(text: &str) -> Vec<String> {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\p{M}]+").unwrap());
    let clean = text
        .nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace(['\'', '’', '‘', '`', '´'], "");
    let mut words: Vec<String> = vec![];
    for token in SPLIT.split(&clean) {
        match token {
            "" | "the" | "a" | "an" => {}
            "s" | "t" if !words.is_empty() => words.last_mut().unwrap().push_str(token),
            _ => words.push(token.into()),
        }
    }
    words
}

fn tier(want: &[String], name: &str) -> u8 {
    static UNSPACED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}]").unwrap()
    });
    let have = words(name);
    let text = have.concat();
    if want.concat() == text {
        return 0;
    }
    let set: HashSet<_> = have.iter().collect();
    let joined: HashSet<_> = have
        .windows(2)
        .chain(have.windows(3))
        .map(|pair| pair.concat())
        .collect();
    let mut covered = vec![false; want.len()];
    for (i, pair) in want.windows(2).enumerate() {
        if set.contains(&pair.concat()) {
            covered[i] = true;
            covered[i + 1] = true
        }
    }
    let mut missing = 0;
    for (i, w) in want.iter().enumerate() {
        if covered[i] || set.contains(w) || joined.contains(w) {
            continue;
        }
        if UNSPACED.is_match(w) {
            if text.contains(w) {
                continue;
            }
            let chars: Vec<_> = w.chars().collect();
            if chars.len() >= 5
                && chars
                    .windows(2)
                    .filter(|p| text.contains(&p.iter().collect::<String>()))
                    .count()
                    * 4
                    >= (chars.len() - 1) * 3
            {
                continue;
            }
        }
        missing += 1;
        if missing > 1 || want.len() < 3 {
            return 2;
        }
    }
    missing
}

pub(super) fn adult(name: &str) -> bool {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s._\-\[\]()]+").unwrap());
    static STUDIOS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(^| )(brazzers|bangbros|reality ?kings|naughty ?america|metart|mofos|evilangel|digital ?playground|pornhub|onlyfans|teamskeet|nubiles|julesjordan)( |$)|^(vixen|blacked|tushy) [0-9]{2}( |$)").unwrap()
    });
    static FILM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^xxx(\s*:| (19|20)[0-9]{2}( |$))").unwrap());
    let tokens: Vec<_> = SPLIT.split(name).filter(|s| !s.is_empty()).collect();
    let lower = tokens.join(" ").to_lowercase();
    STUDIOS.is_match(&lower)
        || tokens.iter().enumerate().any(|(i, &t)| {
            t.eq_ignore_ascii_case("xxx")
                && t != "xXx"
                && if i == 0 {
                    !FILM.is_match(&lower)
                } else {
                    !matches!(
                        tokens[i - 1].to_ascii_lowercase().as_str(),
                        "bowl" | "wrestlemania" | "olympiad"
                    )
                }
        })
}

pub(super) fn sort(results: &mut [Hit], sort: Sort, q: &str) {
    let want = words(q);
    match sort {
        Sort::Best => results.sort_by_cached_key(|h| (tier(&want, &h.name), Reverse(h.seeders))),
        Sort::Seeders => results.sort_by_key(|h| Reverse(h.seeders)),
        Sort::Newest => results.sort_by_key(|h| Reverse((h.published_at, h.seeders))),
        Sort::Size => results.sort_by_key(|h| Reverse((h.size_bytes, h.seeders))),
        Sort::Name => results.sort_by_cached_key(|h| (h.name.to_lowercase(), Reverse(h.seeders))),
    }
}

#[test]
fn match_tiers() {
    for (q, title) in [
        ("Les Misérables", "les.miserables"),
        ("prime time", "Primetime"),
        ("Ocean's Eleven", "Ocean.s.Eleven"),
        ("進撃の巨人", "進撃の巨神"),
        ("水泳", "水泳大会"),
    ] {
        assert_eq!(tier(&words(q), title), 0);
    }
    assert_eq!(tier(&words("ubuntu linux desktop"), "Ubuntu desktop"), 1);
    assert_eq!(tier(&words("linux desktop"), "linux"), 2);
    for title in ["Super Bowl XXX", "xXx", "XXX 2002", "Vixen"] {
        assert!(!adult(title))
    }
    for title in ["a XXX release", "Vixen.23.04", "Reality_Kings"] {
        assert!(adult(title))
    }
}
