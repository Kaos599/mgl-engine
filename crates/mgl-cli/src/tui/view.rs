use super::*;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const NIGHT: Color = Color::Rgb(5, 7, 10);
const SURFACE: Color = Color::Rgb(13, 17, 23);
const FOCUS: Color = Color::Rgb(30, 42, 21);
const TEXT: Color = Color::Rgb(243, 244, 246);
const MUTED: Color = Color::Rgb(156, 163, 175);
const EDGE: Color = Color::Rgb(45, 58, 75);
const LIME: Color = Color::Rgb(204, 255, 0);
const CYAN: Color = Color::Rgb(0, 229, 255);
const PINK: Color = Color::Rgb(255, 77, 121);
const AMBER: Color = Color::Rgb(255, 176, 32);

fn size(n: u64) -> String {
    let mut n = n as f64;
    let mut u = 0;
    while n >= 1024. && u < 5 {
        n /= 1024.;
        u += 1;
    }
    format!("{n:.1} {}", ["B", "KiB", "MiB", "GiB", "TiB", "PiB"][u])
}
fn line(f: &mut Frame, y: u16, text: impl Into<String>, color: Color) {
    let area = f.area();
    f.render_widget(
        Paragraph::new(text.into()).fg(color).centered(),
        Rect::new(0, y, area.width, 1),
    )
}
fn put(f: &mut Frame, x: u16, y: u16, w: u16, text: &str, c: Color) {
    f.buffer_mut()
        .set_stringn(x, y, text, w as usize, Style::new().fg(c));
}
fn divider(f: &mut Frame, y: u16) {
    line(f, y, "─".repeat(f.area().width as usize), EDGE);
}
fn footer(f: &mut Frame, a: &App, keys: &str, detail: &str) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    divider(f, h - 4);
    put(
        f,
        2,
        h - 3,
        w - 4,
        if a.notice.is_empty() {
            detail
        } else {
            &a.notice
        },
        if a.notice.is_empty() { MUTED } else { AMBER },
    );
    put(f, 2, h - 2, w - 4, keys, LIME);
    let bottom = if w >= 78 {
        "Tab Switch  / Search  A Add  , Settings  ? Keys  Q Quit"
    } else {
        "Tab Switch  / Search  ? Keys  Q Quit"
    };
    put(
        f,
        2,
        h - 1,
        w - 4,
        if a.mode == Mode::List {
            bottom
        } else {
            "Esc Back  F1 Keys  Ctrl+C Quit"
        },
        MUTED,
    );
}
fn field(f: &mut Frame, a: &App, y: u16, name: &str, hint: &str) {
    let w = f.area().width.saturating_sub(6).min(80);
    let x = (f.area().width - w) / 2;
    f.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(LIME))
            .title(format!(" {name} "))
            .bg(SURFACE),
        Rect::new(x, y, w, 3),
    );
    put(f, x + 2, y + 1, 2, "❯", LIME);
    let cells = w as usize - 7;
    let text = &a.editor.value;
    let mut start = a.editor.at;
    let mut offset = 0;
    for c in text[..start].chars().rev() {
        let n = c.width().unwrap_or(0);
        if offset + n >= cells {
            break;
        }
        offset += n;
        start -= c.len_utf8();
    }
    if text.is_empty() {
        put(f, x + 5, y + 1, cells as u16, hint, MUTED)
    } else {
        put(f, x + 4, y + 1, cells as u16, &text[start..], TEXT)
    }
    f.set_cursor_position((x + 4 + offset as u16, y + 1));
}
fn shortcuts(f: &mut Frame, y: u16, items: &[(&str, &str)]) {
    let mut spans = Vec::new();
    for (key, action) in items {
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", Style::new().fg(MUTED)));
        }
        spans.push(Span::styled(*key, Style::new().fg(CYAN).bold()));
        spans.push(Span::styled(format!(" {action}"), Style::new().fg(TEXT)));
    }
    f.render_widget(
        Line::from(spans).centered(),
        Rect::new(0, y, f.area().width, 1),
    );
}
fn landing(f: &mut Frame, a: &App) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    let tall = h >= 22;
    let height = (h.saturating_sub(13)).clamp(5, 13);
    let start = (h.saturating_sub(height + 13)) / 2;
    brand::draw(f, Rect::new(0, start, w, height), a.tick);
    let y = start + height;
    if tall {
        line(f, y, "HTTP · BitTorrent · Index search", TEXT);
    }
    let active = a.snapshot.jobs.iter().filter(|j| j.active).count();
    let status = if a.snapshot.config.offline {
        "Indexers offline".into()
    } else if a.prefs.indexers.len() == 1 {
        "1 indexer".into()
    } else {
        format!("{} indexers", a.prefs.indexers.len())
    };
    let count = a.snapshot.jobs.len();
    let noun = if count == 1 { "transfer" } else { "transfers" };
    let summary = format!("{status} · {active} active · {count} {noun}");
    let status_line = Line::from(vec![
        Span::styled("F2 ", Style::new().fg(CYAN).bold()),
        Span::styled(summary, Style::new().fg(MUTED)),
    ]);
    f.render_widget(
        status_line.centered(),
        Rect::new(0, y + u16::from(tall), w, 1),
    );
    let input = y + if tall { 3 } else { 2 };
    field(
        f,
        a,
        input,
        "Search",
        if w >= 58 {
            "Find a title, paste a link or drop a .torrent"
        } else {
            "Title, URL, hash or .torrent"
        },
    );
    shortcuts(
        f,
        input + 4,
        &[("Enter", "Search or browse"), ("Tab", "Transfers")],
    );
    shortcuts(
        f,
        input + 5,
        &[
            ("Shift+Tab", "Settings"),
            ("F1", "Keys"),
            ("Ctrl+C", "Quit"),
        ],
    );
    if !a.notice.is_empty() {
        line(f, h - 1, &a.notice, AMBER)
    } else if !a.editor.value.is_empty() {
        line(f, h - 2, "Ctrl+U Clear · Esc List shortcuts", MUTED);
    } else if h >= 22 {
        line(
            f,
            h - 2,
            format!(
                "Save to {}",
                std::env::home_dir()
                    .and_then(|home| a.backend.downloads.strip_prefix(home).ok())
                    .map(|path| format!("~/{}", visible(&path.to_string_lossy())))
                    .unwrap_or_else(|| visible(&a.backend.downloads.to_string_lossy()))
            ),
            MUTED,
        )
    }
}
fn header(f: &mut Frame, a: &App) {
    let w = f.area().width;
    let mut pieces = vec![Span::styled(
        " MAGLEV ",
        Style::new().bg(LIME).fg(NIGHT).bold(),
    )];
    for tab in TABS {
        let name = if w >= 64 {
            format!("{tab:?}")
        } else {
            ["Find", "Jobs", "Sites", "Media", "Set"][tab as usize].into()
        };
        pieces.push(Span::styled(
            format!(" {name} "),
            if a.tab == tab {
                Style::new().fg(LIME).bg(FOCUS).bold()
            } else {
                Style::new().fg(MUTED)
            },
        ))
    }
    f.render_widget(
        Paragraph::new(Line::from(pieces)),
        Rect::new(1, 0, w - 1, 1),
    );
    if w >= 84 {
        put(
            f,
            w - 18,
            0,
            18,
            &format!("Worker {}", a.snapshot.worker),
            if a.snapshot.worker == "failed" {
                PINK
            } else {
                CYAN
            },
        );
    }
    divider(f, 1);
}
fn table(
    f: &mut Frame,
    at: usize,
    len: usize,
    caption: &str,
    right: &str,
    rows: impl Fn(usize) -> (String, String, Color),
) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    let avail = h as usize - 12;
    let start = at.saturating_sub(avail / 2).min(len.saturating_sub(avail));
    let split = w.saturating_sub(right.width() as u16 + 3);
    put(f, 3, 5, split - 4, caption, MUTED);
    put(f, split, 5, w - split, right, MUTED);
    for i in start..len.min(start + avail) {
        let y = 6 + (i - start) as u16;
        let (title, values, c) = rows(i);
        if i == at {
            f.render_widget(Block::new().bg(FOCUS), Rect::new(1, y, w - 2, 1));
            put(f, 1, y, 2, "❯", LIME)
        }
        put(
            f,
            3,
            y,
            split - 4,
            &title,
            if i == at { LIME } else { TEXT },
        );
        put(f, split, y, w - split - 1, &values, c);
    }
    if len > 0 {
        put(f, 2, h - 6, 13, &format!("{}/{}", at + 1, len), CYAN)
    }
}
fn warning(text: &str, width: u16) -> &str {
    if text.width() <= usize::from(width) {
        text
    } else {
        "Malware risk. Check names and sizes."
    }
}
fn results(f: &mut Frame, a: &App) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    put(f, 2, 2, w - 4, &format!("⌕  {}", a.query), TEXT);
    put(
        f,
        2,
        3,
        w - 4,
        &format!(
            "{:?} · {:?} · {} source{} · Page {}",
            a.category,
            a.sort,
            a.prefs.indexers.len(),
            if a.prefs.indexers.len() == 1 { "" } else { "s" },
            a.page
        ),
        CYAN,
    );
    if a.hits().is_empty() {
        let message = if a.search.is_some() {
            "Searching indexers…"
        } else if a.reply.is_some() {
            "No matches. Try another category or source."
        } else {
            "Press / to search or A to add a link."
        };
        line(f, h / 2 - 1, message, TEXT);
        line(f, h / 2 + 1, a.progress.join("   "), MUTED);
        footer(
            f,
            a,
            "S Sort  C Category  I Indexers  T Jobs",
            if a.search.is_some() {
                "Esc cancels a search"
            } else {
                "Review your title before sending."
            },
        );
        return;
    }
    let wide = w >= 82;
    let caption = if wide {
        "       SOURCE        SIZE   SEED   LEECH"
    } else {
        "      SIZE   SEED"
    };
    table(f, a.at[0], a.hits().len(), "TITLE", caption, |i| {
        let hit = &a.hits()[i];
        let mark = if a.added.contains(&hit.selection) {
            "✓"
        } else if a.marks.contains(&i) {
            "●"
        } else if !hit.available {
            "×"
        } else {
            "○"
        };
        let opt = |n: Option<u64>| n.map(|v| v.to_string()).unwrap_or("—".into());
        let cols = format!(
            "{:>10} {:>6}",
            hit.size_bytes.map(size).unwrap_or("—".into()),
            opt(hit.seeders)
        );
        let right = if wide {
            format!("{:>13.13}  {cols} {:>7}", hit.provider, opt(hit.leechers))
        } else {
            cols
        };
        (
            format!("{mark} {}", a.backend.title(hit)),
            right,
            if hit.available { CYAN } else { MUTED },
        )
    });
    let hit = &a.hits()[a.at[0]];
    put(
        f,
        15,
        h - 6,
        w - 16,
        &format!(
            "{} · {:?} · {}",
            if hit.direct { "File" } else { "Torrent" },
            hit.policy,
            hit.sources.join(", ")
        ),
        MUTED,
    );
    put(f, 2, h - 5, w - 4, &a.backend.title(hit), TEXT);
    footer(
        f,
        a,
        if w >= 76 {
            "Space Mark  D Download  Enter Review  S Sort  C Category  [ ] Pages"
        } else {
            "Space Mark  D Batch  Enter Review  [] Page"
        },
        hit.warning
            .map(|text| warning(text, w - 4))
            .unwrap_or(&format!(
                "{} marked · {} results",
                a.marks.len(),
                a.hits().len()
            )),
    );
}
fn transfers(f: &mut Frame, a: &App) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    let jobs = &a.snapshot.jobs;
    put(
        f,
        2,
        2,
        w - 4,
        &format!(
            "Transfers · {} active · {} completed",
            jobs.iter().filter(|j| j.active).count(),
            jobs.iter().filter(|j| j.state == State::Complete).count()
        ),
        TEXT,
    );
    put(
        f,
        2,
        3,
        w - 4,
        &format!(
            "Worker {} · {} slots{}",
            a.snapshot.worker,
            a.snapshot.config.parallelism,
            if a.snapshot.config.offline {
                " · OFFLINE"
            } else {
                ""
            }
        ),
        MUTED,
    );
    if jobs.is_empty() {
        line(f, h / 2, "No transfers yet. Press A to add a link.", CYAN);
    }
    let wide = w >= 76;
    table(
        f,
        a.at[1],
        jobs.len(),
        "OUTPUT",
        if wide {
            "      SAVED      DONE       STATE"
        } else {
            " DONE       STATE"
        },
        |i| {
            let j = &jobs[i];
            let pct = progress(j);
            let meter = pct.map(|p| format!("{p}%")).unwrap_or_else(|| "—".into());
            let mut state = format!("{meter:>5}  {:>10}", format!("{:?}", j.state));
            if wide {
                state = format!("{:>11}     {state}", size(j.downloaded))
            }
            (
                j.output.to_string_lossy().into_owned(),
                state,
                match j.state {
                    State::Complete => LIME,
                    State::Running => CYAN,
                    State::Failed => PINK,
                    _ => MUTED,
                },
            )
        },
    );
    let mut context = "Select a row to see transfer details".to_string();
    if let Some(j) = jobs.get(a.at[1]) {
        put(
            f,
            15,
            h - 6,
            w - 16,
            &format!(
                "#{}  {}  {} / {}",
                j.id,
                j.protocol,
                size(j.downloaded),
                j.total.map(size).unwrap_or("—".into())
            ),
            TEXT,
        );
        f.render_widget(
            Paragraph::new(brand::train_progress(
                (w - 4) as usize,
                progress(j).unwrap_or(0),
            )),
            Rect::new(2, h - 5, w - 4, 1),
        );
        context = j
            .error
            .clone()
            .unwrap_or_else(|| j.output.to_string_lossy().into_owned());
        if let Some(rate) = a.rates.get(&j.id) {
            context = format!(
                "{} /s · {}",
                size(*rate as u64),
                j.total
                    .map(|n| format!(
                        "~{}s left",
                        (n.saturating_sub(j.downloaded) as f64 / rate).ceil() as u64
                    ))
                    .unwrap_or_else(|| "ETA unknown".into())
            );
        }
    }
    let worker = if a.snapshot.worker == "external" {
        "W Help"
    } else {
        "W Start worker"
    };
    let keys = if w >= 68 {
        format!("P Pause  R Resume  X Cancel  V Verify  D Remove  {worker}")
    } else if jobs.is_empty() {
        format!("A Add transfer  {worker}")
    } else {
        match jobs.get(a.at[1]).map(|j| j.state) {
            Some(State::Complete) => format!("V Verify  D Remove  {worker}"),
            Some(State::Cancelled) => format!("D Remove  {worker}"),
            Some(State::Running) => "P Pause  X Cancel".into(),
            Some(State::Queued) => format!("{worker}  P Pause  X Cancel"),
            _ => format!(
                "R Resume  X Cancel  D Remove  {}",
                worker.trim_end_matches(" worker")
            ),
        }
    };
    footer(f, a, &keys, &context)
}
fn progress(j: &mgl_engine::Job) -> Option<u16> {
    if j.state == State::Complete {
        return Some(100);
    }
    j.total
        .filter(|v| *v > 0)
        .map(|v| ((j.downloaded as u128 * 100 / v as u128).min(100)) as u16)
}
fn indexers(f: &mut Frame, a: &App) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    put(
        f,
        2,
        2,
        w - 4,
        &format!(
            "{} enabled · {} available",
            a.prefs.indexers.len(),
            a.backend.indexers.len()
        ),
        TEXT,
    );
    let risk = a.backend.indexers.get(a.at[2]).and_then(|p| p.warning);
    let (description, color) = match risk {
        Some(text) => (warning(text, w - 4), AMBER),
        None => ("Only enabled indexers get your searches.", MUTED),
    };
    put(f, 2, 3, w - 4, description, color);
    table(
        f,
        a.at[2],
        a.backend.indexers.len(),
        "INDEXER",
        "   LAST SEARCH    USE",
        |i| {
            let p = &a.backend.indexers[i];
            let on = a.prefs.indexers.contains(&p.id);
            let status = a
                .reply
                .as_ref()
                .and_then(|r| r.sources().iter().find(|s| s.id == p.id))
                .map(|s| {
                    s.error
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| s.count.to_string())
                })
                .unwrap_or_else(|| "—".into());
            (
                p.name.clone(),
                format!("{status:>14}  {:>5}", if on { "On" } else { "Off" }),
                if on { LIME } else { MUTED },
            )
        },
    );
    if let Some(p) = a.backend.indexers.get(a.at[2]) {
        put(f, 15, h - 6, w - 16, &p.id, CYAN);
        put(f, 2, h - 5, w - 4, &format!("{:?}", p.categories), MUTED);
        footer(
            f,
            a,
            "Space Toggle D Public defaults Enter Edit",
            "Selections are saved for future sessions.",
        );
    }
}
fn settings(f: &mut Frame, a: &App) {
    let Rect { width: w, .. } = f.area();
    put(f, 2, 2, w - 4, "Settings · saved locally", TEXT);
    put(
        f,
        2,
        3,
        w - 4,
        &format!("Files  {}", visible(&a.backend.downloads.to_string_lossy())),
        MUTED,
    );
    let values = a.values();
    table(
        f,
        a.at[4],
        SETTINGS.len(),
        "SETTING",
        "        VALUE",
        |i| (SETTINGS[i].into(), format!("{:>13}", values[i]), CYAN),
    );
    footer(
        f,
        a,
        "↑ ↓ Choose  Enter Change  I Indexers",
        prefs::NOTES[a.at[4]],
    )
}
fn media(f: &mut Frame, a: &App) {
    line(f, 3, "Media inspector", LIME);
    line(f, 5, "Classify a URL locally without opening it.", MUTED);
    line(f, 7, classify(&a.media, &a.mime), CYAN);
    line(
        f,
        9,
        if a.mime.is_empty() {
            "No MIME type supplied"
        } else {
            &a.mime
        },
        TEXT,
    );
    footer(
        f,
        a,
        "Enter URL  H MIME type  D Download",
        "HTTP saves the original file, including manifests.",
    )
}

pub(super) const HELP: [&str; 17] = [
    "Tab / Shift+Tab    Next / previous tab",
    "Esc                Back or stop search",
    "↑ ↓ / K J          Navigate lists",
    "Home End PgUp PgDn Jump through rows",
    "/                  Edit search",
    "A                  Add link or torrent",
    "Ctrl+U             Clear input",
    "F2 / I             Choose indexers",
    "S / C              Sort / category",
    "[ / ]              Previous / next page",
    "Space / D          Mark / review batch",
    "T                  Open transfers",
    "P R V              Pause, resume, verify",
    "X D W              Cancel, remove, start",
    "M / H              Media / MIME type",
    ",                  Settings",
    "Q / Ctrl+C         Quit list / quit now",
];
fn overlay(f: &mut Frame, a: &App) {
    let Rect {
        width: w,
        height: h,
        ..
    } = f.area();
    let detail = if a.snapshot.worker == "external" {
        "External worker · queue only"
    } else {
        "Starts the worker for all ready transfers"
    };
    match a.mode {
        Mode::Help => {
            line(f, 2, "Maglev / Keyboard guide", LIME);
            let rows = (h - 9) as usize;
            let offset = a.help.min(HELP.len().saturating_sub(rows));
            for (i, key) in HELP.iter().skip(offset).take(rows).enumerate() {
                put(f, w.saturating_sub(42) / 2, 4 + i as u16, w - 2, key, TEXT);
            }
            footer(
                f,
                a,
                "↑ ↓ Scroll  Esc Return",
                "Esc leaves a field for list shortcuts.",
            );
        }
        Mode::Sort | Mode::Category | Mode::Suggestions => {
            let (title, items): (&str, Vec<String>) = match a.mode {
                Mode::Sort => (
                    "Sort results",
                    SORTS.iter().map(|s| format!("{s:?}")).collect(),
                ),
                Mode::Category => (
                    "Choose a category",
                    CATEGORIES.iter().map(|s| format!("{s:?}")).collect(),
                ),
                _ => (
                    "Try a search",
                    PICKS.iter().map(|s| s.to_string()).collect(),
                ),
            };
            put(f, 2, 3, w - 4, title, LIME);
            table(f, a.menu, items.len(), "CHOOSE", "", |i| {
                (items[i].clone(), String::new(), CYAN)
            });
            footer(
                f,
                a,
                "↑ ↓ Choose  Enter Apply",
                "Uses your selected indexers.",
            );
        }
        Mode::Batch => {
            put(
                f,
                2,
                2,
                w - 4,
                &format!("Review {} downloads", a.drafts.len()),
                LIME,
            );
            put(
                f,
                2,
                3,
                w - 4,
                &visible(&a.backend.downloads.to_string_lossy()),
                MUTED,
            );
            table(f, a.menu, a.drafts.len(), "DESTINATION", " TYPE", |i| {
                let d = &a.drafts[i];
                (
                    d.opts.filename.clone(),
                    if d.http { " HTTP" } else { "  P2P" }.into(),
                    CYAN,
                )
            });
            put(f, 2, h - 5, w - 4, &a.drafts[a.menu].label, TEXT);
            footer(f, a, "Enter Queue all  Esc Back", detail);
        }
        Mode::Confirm(action, id) => {
            line(f, h / 2 - 2, format!("{action:?} transfer #{id}?"), AMBER);
            if let Some(job) = a.snapshot.jobs.iter().find(|job| job.id == id) {
                let name = job.output.file_name().unwrap_or_default();
                line(f, h / 2 - 1, visible(&name.to_string_lossy()), TEXT);
            }
            shortcuts(f, h / 2 + 1, &[("Y", "Confirm"), ("Esc", "Back")]);
            footer(
                f,
                a,
                "Y Confirm  Esc Back",
                if matches!(action, Action::Cancel) {
                    "Once cancelled, this job cannot resume."
                } else {
                    "Remove record only. Saved files stay."
                },
            );
        }
        Mode::Filename => {
            let d = &a.drafts[0];
            put(f, 2, 2, w - 4, &d.label, CYAN);
            put(
                f,
                2,
                3,
                w - 4,
                &visible(&a.backend.downloads.to_string_lossy()),
                MUTED,
            );
            field(
                f,
                a,
                5,
                if d.http {
                    "Download file"
                } else {
                    "Download folder"
                },
                "Name within your download directory",
            );
            let (note, keys) = if d.http {
                (
                    format!(
                        "{} segments · SHA-256 {}",
                        d.opts.segments,
                        if d.opts.sha256.is_some() {
                            "set"
                        } else {
                            "unset"
                        }
                    ),
                    "Enter Queue  Ctrl+S SHA-256",
                )
            } else {
                (
                    format!(
                        "Discovery {} · Seed {}",
                        if d.selection.is_some() {
                            "per indexer"
                        } else if d.opts.private {
                            "private"
                        } else {
                            "public"
                        },
                        if d.opts.seed { "on" } else { "off" }
                    ),
                    if d.selection.is_none() {
                        "Enter Queue  Ctrl+P Private"
                    } else {
                        "Enter Queue"
                    },
                )
            };
            line(f, 9, note, TEXT);
            footer(f, a, keys, detail);
        }
        mode => {
            let (name, hint, note) = match mode {
                Mode::Query => (
                    "Search",
                    "Title, link, magnet or .torrent",
                    "Only selected indexers receive your search.",
                ),
                Mode::Source => (
                    "Add transfer",
                    "HTTP(S), magnet, hash or .torrent",
                    "Review the destination before queueing.",
                ),
                Mode::MediaUrl => (
                    "Media inspector",
                    "Paste an HTTP(S) URL",
                    "Local classification. No network request.",
                ),
                Mode::Mime => (
                    "Content type",
                    "e.g. video/mp4",
                    "Optional MIME type from Content-Type.",
                ),
                Mode::Digest => (
                    "SHA-256",
                    "64 hexadecimal digits",
                    "Leave blank to remove checksum verification.",
                ),
                Mode::Number(i) => (SETTINGS[i], "Whole number", prefs::NOTES[i]),
                _ => return,
            };
            field(f, a, 5, name, hint);
            footer(f, a, "Enter Continue  Ctrl+U Clear", note);
        }
    }
    if a.batch.is_some() {
        put(
            f,
            2,
            h - 2,
            w - 4,
            &format!("{} added · Esc Stop after current item", a.count),
            CYAN,
        );
    }
}
pub(super) fn fits(width: u16, height: u16) -> bool {
    width >= 46 && height >= 16
}

pub(super) fn draw(f: &mut Frame, a: &App) {
    let area = f.area();
    f.render_widget(Block::new().bg(NIGHT).fg(TEXT), area);
    if !fits(area.width, area.height) {
        line(f, area.height / 2, "Maglev · resize to 46 × 16", AMBER);
        return;
    }
    if a.mode == Mode::Query {
        landing(f, a);
        return;
    }
    header(f, a);
    if a.mode != Mode::List {
        overlay(f, a);
        return;
    }
    match a.tab {
        Tab::Search => results(f, a),
        Tab::Transfers => transfers(f, a),
        Tab::Indexers => indexers(f, a),
        Tab::Settings => settings(f, a),
        Tab::Media => media(f, a),
    }
}
