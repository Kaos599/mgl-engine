//! Maglev's social-preview lockup in half blocks (two square pixels per cell).
//! The camera tracks the train. Only the city and the guideway move.
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
};

const NIGHT: Color = Color::Rgb(0x05, 0x07, 0x0a);
const DISTANT: Color = Color::Rgb(0x0d, 0x11, 0x17);
const NEAR: Color = Color::Rgb(0x16, 0x1b, 0x22);
const EDGE: Color = Color::Rgb(0x1f, 0x29, 0x37);
const WINDOW: Color = Color::Rgb(0x6b, 0x72, 0x80);
const WHITE: Color = Color::Rgb(0xf3, 0xf4, 0xf6);
const LIME: Color = Color::Rgb(0xcc, 0xff, 0x00);
const CYAN: Color = Color::Rgb(0x00, 0xe5, 0xff);

const WORDMARK: &[&str] = &[
    "█▄ ▄█ ▄▀▀▀▄ ▄▀▀▀▄ █     █▀▀▀▀ █   █",
    "█ █ █ █▄▄▄█ █ ▄▄▄ █     █▄▄▄  █   █",
    "█   █ █   █ █   █ █     █     ▀▄ ▄▀",
    "▀   ▀ ▀   ▀  ▀▀▀  ▀▀▀▀▀ ▀▀▀▀▀   ▀  ",
];

// The two runs on each scan line are cyan slipstream and lime bodywork.
// Redraw the windscreen at each scale to keep its diagonal open.
const EXPRESS: &[(&str, &str)] = &[
    ("  ▄▄▄▄▄▄▄▄▄ ", "████████████████▄▄"),
    ("", "                 ▀██████      ▀█▄"),
    ("▀▀▀▀▀▀▀▀▀ ", "███████████████▄      ▀█▄"),
    ("", "                    ▀██████       ▀█▄"),
    ("   ▄▄▄▄▄▄ ", "▄▄▄▄▄▄▄▄▄▄▄███████▄▄▄▄▄▄▄▄███▄"),
    (" ▄▄▄▄▄ ", "▄▄▄███████████████████████████████▄"),
    ("", "       ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀"),
    ("    ▀▀▀▀  ▀▀▀▀▀▀▀▀▀▀▀▀▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀", ""),
];

const LOCAL: &[(&str, &str)] = &[
    (" ▄▄▄▄▄ ", "▀▀▀████▀▀▀▄"),
    ("▀▀▀▀▀▀ ", "▀▀▀▀███▄   ▀█▄"),
    ("", "             ▀██▄    ▀█▄"),
    ("  ▀▀ ", "▄███████████████████▄"),
    ("  ▀▀  ▀▀▀▀▀▀▀▀▀ ▀▀▀▀▀▀▀▀▀", ""),
];

const MINI: &[(&str, &str)] = &[
    (" ▄▄▄ ", "▀▀███▀▄"),
    ("▀▀▀ ", "▀▀▀██▄ ▀▄"),
    (" ▀ ", "▄██████████▄"),
    ("  ▀ ▀▀▀▀ ▀▀▀▀▀", ""),
];

pub(super) fn draw(frame: &mut Frame<'_>, area: Rect, tick: u64) {
    paint(frame.buffer_mut(), area, tick);
}

fn paint(buf: &mut Buffer, area: Rect, tick: u64) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let (w, h) = (area.width, area.height);
    let (train, train_width) = match (w, h) {
        (83.., 10..) => (EXPRESS, 42),
        (64.., 5..) | (35.., 10..) => (LOCAL, 26),
        (53.., 4..) | (24..=34, 4..) => (MINI, 15),
        _ => (&[][..], 0),
    };
    let (name, name_width) = if w >= 35 && h >= 4 {
        (WORDMARK, 35)
    } else {
        (&["MAGLEV"][..], 6)
    };
    let train_h = train.len() as u16;
    let name_h = name.len() as u16;
    let gap = if train.is_empty() {
        0
    } else if train_h == 8 {
        5
    } else {
        3
    };
    let stacked = train_width + gap + name_width > w && !train.is_empty();
    let (width, height) = if stacked {
        (name_width, name_h + train_h)
    } else {
        (train_width + gap + name_width, train_h.max(name_h))
    };
    let rail = u16::from(h > height);
    let x = area.left() + w.saturating_sub(width) / 2;
    let y = area.top() + (h - rail - height) / 2;
    let lockup = Rect::new(x, y, width, height);
    scenery(buf, area, lockup, tick, rail);

    let train_x = if stacked {
        x + (width - train_width) / 2
    } else {
        x
    };
    let train_y = if stacked { y + name_h } else { y };
    for (dy, (trail, body)) in train.iter().enumerate() {
        let row = train_y + dy as u16;
        let (next, _) = buf.set_stringn(train_x, row, trail, train_width.into(), CYAN);
        buf.set_string(next, row, body, LIME);
    }
    let (name_x, name_y) = if stacked {
        (x, y)
    } else {
        (x + train_width + gap, y + (height - name_h) / 2)
    };
    for (dy, line) in name.iter().enumerate() {
        buf.set_stringn(name_x, name_y + dy as u16, line, w.into(), WHITE);
    }
}

// Building profiles sampled in terminal columns. Different periods and speeds
// keep the two ridgelines independent. Leave the logo and its margins clear.
fn scenery(buf: &mut Buffer, area: Rect, logo: Rect, tick: u64, rail: u16) {
    const FAR: [u16; 16] = [3, 6, 4, 8, 6, 3, 2, 4, 6, 5, 9, 3, 2, 4, 7, 5];
    const FRONT: [u16; 11] = [2, 4, 3, 1, 2, 5, 2, 3, 1, 3, 4];
    let floor = area.bottom() - rail;
    for x in area.left()..area.right() {
        let col = u64::from(x - area.left());
        let far = col + tick / 7;
        let near = col + tick / 3;
        let tower = FAR[(far / 4 % FAR.len() as u64) as usize];
        let block = FRONT[(near / 6 % FRONT.len() as u64) as usize];
        let behind = (logo.left().saturating_sub(2)..logo.right().saturating_add(2)).contains(&x);
        for y in area.top()..floor {
            let z = floor - y;
            let (ch, fg, bg) = if behind && y <= logo.bottom() {
                (' ', NIGHT, NIGHT)
            } else if z <= block {
                let lit = z < block && near % 6 == 2 && (near / 6 + u64::from(z)) % 3 == 1;
                if lit {
                    ('▪', WINDOW, NEAR)
                } else {
                    (' ', NEAR, NEAR)
                }
            } else if z <= tower {
                if z < tower && far % 4 == 1 {
                    ('▪', EDGE, DISTANT)
                } else {
                    (' ', DISTANT, DISTANT)
                }
            } else if tower >= 7 && z == tower + 1 && far % 4 == 2 {
                ('╷', EDGE, NIGHT)
            } else if col % 4 == 1 && z % 2 == 0 {
                ('·', NEAR, NIGHT)
            } else {
                (' ', NIGHT, NIGHT)
            };
            buf[(x, y)].set_char(ch).set_fg(fg).set_bg(bg);
        }
        if rail == 1 {
            let phase = (col + tick % 37) % 37;
            let dash = matches!(phase, 1..=7 | 11..=14 | 17..=25 | 29..=34);
            let (ch, fg) = if dash { ('━', CYAN) } else { ('─', EDGE) };
            buf[(x, floor)].set_char(ch).set_fg(fg).set_bg(NIGHT);
        }
    }
}

/// Keep the locomotive entirely on the track at both ends.
pub(super) fn train_progress(width: usize, percentage: u16) -> Line<'static> {
    let engine = match width {
        0 => "",
        1 => "▸",
        2..=4 => "█▄",
        _ => "▀▀██▄",
    };
    let track = width - engine.chars().count();
    let traveled = track * usize::from(percentage.min(100)) / 100;
    Line::from(vec![
        Span::styled("━".repeat(traveled), CYAN),
        Span::styled(engine, LIME),
        Span::styled("─".repeat(track - traveled), WINDOW),
    ])
    .style(Style::default().bg(NIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_stays_fixed_while_the_landscape_moves() {
        let area = Rect::new(0, 0, 110, 13);
        let mut first = Buffer::empty(area);
        paint(&mut first, area, 0);
        let mut moving = first.clone();
        paint(&mut moving, area, 19);
        assert_ne!(first, moving);
        for y in 2..10 {
            for x in 14..96 {
                assert_eq!(first[(x, y)], moving[(x, y)]);
            }
        }
        let name: String = (61..96).map(|x| first[(x, 4)].symbol()).collect();
        assert_eq!(name, WORDMARK[0]);
        assert_eq!(first[(26, 2)].fg, LIME);
        assert_eq!(first[(16, 2)].fg, CYAN);
        assert_eq!(first[(61, 4)].fg, WHITE);
    }

    #[test]
    fn logo_respects_its_slot_on_resize() {
        for w in [1, 6, 23, 24, 35, 52, 53, 64, 80, 83, 110] {
            for h in [1, 4, 5, 8, 10, 13] {
                let mut buf = Buffer::empty(Rect::new(0, 0, w + 2, h + 2));
                paint(&mut buf, Rect::new(1, 1, w, h), u64::MAX);
                for (pos, cell) in buf.content.iter().enumerate() {
                    let (x, y) = buf.pos_of(pos);
                    if x == 0 || y == 0 || x > w || y > h {
                        assert_eq!(cell, &Default::default());
                    }
                }
            }
        }
    }

    #[test]
    fn progress_fits_even_at_the_terminus() {
        for width in 0..80 {
            for pct in [0, 1, 50, 99, 100, 101] {
                assert_eq!(train_progress(width, pct).width(), width);
            }
        }
        assert_eq!(train_progress(8, 0).to_string(), "▀▀██▄───");
        assert_eq!(train_progress(8, 100).to_string(), "━━━▀▀██▄");
    }
}
