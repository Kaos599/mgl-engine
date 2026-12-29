//! Portable media processing from Maglev v1.8. No network or codec service is required.
//! Enable just `subtitles` for SRT and WebVTT parsing and sample layout.
#[cfg(feature = "media")]
pub mod lyrics_tags;
#[cfg(feature = "media")]
pub mod mp4_tags;
#[cfg(feature = "media")]
pub mod mp4_text;
#[cfg(feature = "media")]
pub mod ogg_opus;
#[cfg(feature = "subtitles")]
pub mod subtitle_cues;
