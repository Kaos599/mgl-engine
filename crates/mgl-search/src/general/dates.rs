//! Maglev search/dates.ts uses fixed 30-day months and 365-day years for ages.
use chrono::NaiveDate;

pub(super) fn relative(s: &str, now: i64) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    let mut elapsed = 0i64;
    match s.as_str() {
        "today" | "just now" | "now" => (),
        "yesterday" => elapsed = 86400,
        "last week" => elapsed = 7 * 86400,
        "last month" => elapsed = 30 * 86400,
        "last year" => elapsed = 365 * 86400,
        _ => {
            let mut found = false;
            for m in re!(r"([0-9]+)\s*(second|sec|minute|min|hour|day|week|month|year)s?\b")
                .captures_iter(&s)
            {
                found = true;
                let unit = match &m[2] {
                    "second" | "sec" => 1,
                    "minute" | "min" => 60,
                    "hour" => 3600,
                    "day" => 86400,
                    "week" => 7 * 86400,
                    "month" => 30 * 86400,
                    "year" => 365 * 86400,
                    _ => return None,
                };
                elapsed = elapsed.checked_add(m[1].parse::<i64>().ok()?.checked_mul(unit)?)?;
            }
            if !found {
                return None;
            }
        }
    }
    now.checked_sub(elapsed.checked_mul(1000)?)
}

pub(super) fn day_month(s: &str) -> Option<i64> {
    let fields=re!(r"([0-9]{1,2})\s+([a-zа-я]{3})[a-zа-я]*\.?,?\s+([0-9]{2,4})(?:\s+([0-9]{1,2}):([0-9]{2})(?::([0-9]{2}))?)?").captures(s)?;
    let month = match fields[2].to_lowercase().as_str() {
        "jan" | "янв" => 1,
        "feb" | "фев" => 2,
        "mar" | "мар" => 3,
        "apr" | "апр" => 4,
        "may" | "май" => 5,
        "jun" | "июн" => 6,
        "jul" | "июл" => 7,
        "aug" | "авг" => 8,
        "sep" | "сен" => 9,
        "oct" | "окт" => 10,
        "nov" | "ноя" => 11,
        "dec" | "дек" => 12,
        _ => return None,
    };
    let year = fields[3].parse::<i32>().ok()? + if fields[3].len() == 2 { 2000 } else { 0 };
    let time = |idx| {
        fields
            .get(idx)
            .map_or("0", |m| m.as_str())
            .parse::<u32>()
            .ok()
    };
    Some(
        NaiveDate::from_ymd_opt(year, month, fields[1].parse().ok()?)?
            .and_hms_opt(time(4)?, time(5)?, time(6)?)?
            .and_utc()
            .timestamp_millis(),
    )
}

pub(super) fn iso(s: &str) -> Option<i64> {
    let value =
        re!(r"[0-9]{4}-[0-9]{2}-[0-9]{2}(?:[ T][0-9]{2}:[0-9]{2}(?::[0-9]{2})?)?").find(s)?;
    super::date(&value.as_str().replace('T', " "))
}
