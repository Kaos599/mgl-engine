//! Weekly schedule adapted from Maglev's ScheduleEvaluator.kt.
//! Use local calendar readings. Re-evaluate after a timezone or clock change.

const DAY: u16 = 1440;
const WEEK: u16 = 7 * DAY;

/// A minute of the local week.
#[derive(Debug, Clone, Copy)]
pub struct WallTime(u16);
impl WallTime {
    /// Monday is 0. The minute is relative to midnight (0 through 1439).
    pub fn new(day: u8, minute: u16) -> Option<Self> {
        (day < 7 && minute < DAY).then(|| Self(u16::from(day) * DAY + minute))
    }
}

/// Zero bytes per second leaves that direction unlimited.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    Pause,
    Limit { down_bps: u64, up_bps: u64 },
}

/// A recurring local interval. Pass an empty rule list to disable scheduling.
#[derive(Debug, Clone)]
pub struct Rule {
    id: String,
    days: u8,
    start: u16,
    end: u16,
    action: Action,
}

impl Rule {
    /// Days identify the start of each interval, with Monday = 0. The end
    /// is exclusive. Equal start and end select the whole calendar day.
    pub fn new(
        id: impl Into<String>,
        days: &[u8],
        start: u16,
        end: u16,
        action: Action,
    ) -> Option<Self> {
        if days.is_empty() || days.iter().any(|&d| d >= 7) || start >= DAY || end >= DAY {
            return None;
        }
        let days = days.iter().fold(0, |bits, d| bits | (1 << d));
        Some(Self {
            id: id.into(),
            days,
            start,
            end,
            action,
        })
    }
}

/// Combined limits for this instant and time until the next calendar boundary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schedule<'a> {
    pub paused: bool,
    pub down_bps: u64,
    pub up_bps: u64,
    pub active_rule_ids: Vec<&'a str>,
    pub next_boundary_minutes: Option<u16>,
}

/// Combine two bandwidth limits. Zero means unlimited.
pub fn effective_limit(global: u64, scheduled: u64) -> u64 {
    match (global, scheduled) {
        (0, s) => s,
        (g, 0) => g,
        (g, s) => g.min(s),
    }
}

/// Pause overrides limits. For matching duplicate IDs only the first applies.
pub fn evaluate(rules: &[Rule], now: WallTime) -> Schedule<'_> {
    let mut result = Schedule::default();
    for rule in rules {
        let mut active = false;
        for d in 0..7 {
            if rule.days & (1 << d) == 0 {
                continue;
            }
            let base = d * DAY;
            let (start, end) = match rule.start.cmp(&rule.end) {
                std::cmp::Ordering::Equal => (base, base + DAY),
                std::cmp::Ordering::Less => (base + rule.start, base + rule.end),
                std::cmp::Ordering::Greater => (base + rule.start, base + DAY + rule.end),
            };
            active |= (start..end).contains(&now.0) || (start..end).contains(&(now.0 + WEEK));
            for b in [start, end] {
                let mut delta = (b + WEEK - now.0) % WEEK;
                if delta == 0 {
                    delta = WEEK
                }
                result.next_boundary_minutes =
                    Some(result.next_boundary_minutes.unwrap_or(WEEK).min(delta));
            }
        }
        if !active || result.active_rule_ids.contains(&rule.id.as_str()) {
            continue;
        }
        result.active_rule_ids.push(&rule.id);
        match rule.action {
            Action::Pause => result.paused = true,
            Action::Limit { down_bps, up_bps } => {
                result.down_bps = effective_limit(result.down_bps, down_bps);
                result.up_bps = effective_limit(result.up_bps, up_bps);
            }
        }
    }
    if result.paused {
        result.down_bps = 0;
        result.up_bps = 0;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sunday_to_monday_every_minute() {
        let rules = [Rule::new("quiet", &[6], 1380, 60, Action::Pause).unwrap()];
        for t in 0..WEEK {
            let schedule = evaluate(&rules, WallTime(t));
            assert_eq!(schedule.paused, !(60..WEEK - 60).contains(&t));
            let next = if t < 60 {
                60
            } else if t < WEEK - 60 {
                WEEK - 60
            } else {
                WEEK + 60
            };
            assert_eq!(schedule.next_boundary_minutes, Some(next - t));
        }
    }

    #[test]
    fn overlap_pause_and_limits() {
        let rules = [
            Rule::new(
                "full",
                &[0],
                40,
                40,
                Action::Limit {
                    down_bps: 500,
                    up_bps: 0,
                },
            )
            .unwrap(),
            Rule::new(
                "half",
                &[0],
                720,
                780,
                Action::Limit {
                    down_bps: 800,
                    up_bps: 20,
                },
            )
            .unwrap(),
            Rule::new("stop", &[0], 735, 740, Action::Pause).unwrap(),
        ];
        let schedule = evaluate(&rules, WallTime::new(0, 720).unwrap());
        assert_eq!((schedule.down_bps, schedule.up_bps), (500, 20));
        assert_eq!(schedule.next_boundary_minutes, Some(15));
        let paused = evaluate(&rules, WallTime::new(0, 735).unwrap());
        assert!(paused.paused);
        assert_eq!((paused.down_bps, paused.up_bps), (0, 0));
        assert_eq!(paused.active_rule_ids, ["full", "half", "stop"]);
        assert!(Rule::new("bad", &[7], 0, 0, Action::Pause).is_none());
        assert!(WallTime::new(0, 1440).is_none());
        assert!(WallTime::new(u8::MAX, u16::MAX).is_none());
    }
}
