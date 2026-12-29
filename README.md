# MGL Engine

Portable Rust components extracted from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/v1.8), under GPL-3.0. Development takes place on feature branches targeting `dev`. See [the roadmap](ROADMAP.md) for scope and outstanding work.

The optional `mgl-media` crate provides MP4 tags, Ogg Opus writing, lyrics and timed text. Run `cargo test -p mgl-media`. For just SRT and WebVTT parsing, disable default features and enable `subtitles`.
