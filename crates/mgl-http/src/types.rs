use serde::{Deserialize, Serialize};
/// Longest text a stats tag keeps for `via`, `format` and `batch`.
const STATS_TEXT_MAX: usize = 24;
/// Longest `site`: the longest host name there is.
const STATS_SITE_MAX: usize = 253;
/// A duration outside this many seconds (1 s to 48 h) is not a real video length, so it is not kept.
const STATS_DURATION_MAX: u64 = 172_800;

/// The origin of an add, tagged by the app and stored unchanged with the item. Older files and older builds
/// never see it: every field is optional and an empty tag is not stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StatsTag {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_seconds"
    )]
    pub duration_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_site: bool,
    /// The video page of a private add was read with your account, because you asked for it: fresh links may be too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub account: bool,
}

/// Reads a length in seconds from any JSON value. A whole or fractional positive number is rounded; anything else
/// (negative, not a number, too big for the type) reads as absent. A stray stats value must never fail an add.
fn lenient_seconds<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64()
        .filter(|f| f.is_finite() && *f >= 0.0 && *f < u64::MAX as f64)
        .map(|f| f.round() as u64))
}

impl StatsTag {
    /// The tag with every field that is too long or out of range dropped, or `None` when nothing is left.
    /// Done where the tag comes in, so a stray value from any caller never reaches the saved record.
    pub fn cleaned(self) -> Option<StatsTag> {
        fn text(v: Option<String>, max: usize) -> Option<String> {
            v.map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s.chars().count() <= max)
        }
        let tag = StatsTag {
            via: text(self.via, STATS_TEXT_MAX),
            format: text(self.format, STATS_TEXT_MAX),
            duration_sec: self
                .duration_sec
                .filter(|d| (1..=STATS_DURATION_MAX).contains(d)),
            batch: text(self.batch, STATS_TEXT_MAX),
            site: text(self.site, STATS_SITE_MAX),
            no_site: self.no_site,
            account: self.account,
        };
        (tag != StatsTag::default()).then_some(tag)
    }
}
pub fn can_open_for_write(p: &std::path::Path) -> bool {
    std::fs::OpenOptions::new().write(true).open(p).is_ok()
}
