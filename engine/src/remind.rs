//! When a clip should come back: reading "tomorrow 9am", keeping the time, and saying so once it has come.
//! Times are the clock on the wall, so 10:00 stays 10:00 in another time zone.
use crate::db::DbState;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

pub const KEPT: &str = "%Y-%m-%d %H:%M:%S";
/// When a day is named without a time.
const MORNING: u32 = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Reminder { pub id: String, pub at: NaiveDateTime, /** It was said that the time has come. */ pub rang: bool }

fn day_of(word: &str) -> Option<Weekday> {
    [("mon", Weekday::Mon), ("tue", Weekday::Tue), ("wed", Weekday::Wed), ("thu", Weekday::Thu), ("fri", Weekday::Fri), ("sat", Weekday::Sat), ("sun", Weekday::Sun)].into_iter()
        .find(|(x, _)| word.starts_with(x) && ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "tues", "thur", "thurs", "weds"].iter().any(|full| full.starts_with(word))).map(|x| x.1)
}
fn month_of(word: &str) -> Option<u32> {
    if word.len() < 3 { return None }
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"].iter().position(|m| m.starts_with(word) || word == "sept" && m.starts_with(word)).map(|n| n as u32 + 1)
}
/// "3pm", "3:30 pm" as one word, "15:00", "noon".
fn time_of(word: &str) -> Option<NaiveTime> {
    let at = |h, m| NaiveTime::from_hms_opt(h, m, 0);
    match word { "noon" | "midday" => return at(12, 0), "midnight" => return at(0, 0), "morning" => return at(9, 0), "afternoon" => return at(14, 0), "evening" => return at(18, 0), "tonight" | "night" => return at(20, 0), _ => {} }
    let half = if word.ends_with("am") || word.ends_with("pm") { Some(word.ends_with("pm")) } else { None };
    let digits = if half.is_some() { word[..word.len() - 2].trim_end_matches('.') } else { word };
    let (h, m) = match digits.split_once([':', '.']) { Some((h, m)) if m.len() == 2 => (h, m.parse().ok()?), Some(_) => return None, None if half.is_some() => (digits, 0), None => return None };
    if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) { return None }
    let h: u32 = h.parse().ok()?;
    match half { Some(_) if !(1..=12).contains(&h) => None, Some(late) => at(h % 12 + if late { 12 } else { 0 }, m), None => at(h, m) }
}
/// The day this month and day come next, this year or a later one.
fn next_date(m: u32, d: u32, today: NaiveDate) -> Option<NaiveDate> { (0..8).filter_map(|n| NaiveDate::from_ymd_opt(today.year() + n, m, d)).find(|x| *x >= today) }

/// Reads a time as people write it. Every word has to mean something, or none of it does.
pub fn read(text: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let low = text.trim().to_lowercase().replace(',', " ");
    let mut words: Vec<String> = low.split_whitespace().map(str::to_owned).collect();
    // "3 pm" is one word, and so is "2h" two.
    let mut n = 1;
    while n < words.len() { if matches!(&*words[n], "am" | "pm" | "a.m." | "p.m.") && words[n - 1].ends_with(|c: char| c.is_ascii_digit()) { let x = words.remove(n).replace('.', ""); words[n - 1].push_str(&x) } else { n += 1 } }
    if words.is_empty() { return None }
    let (today, mut day, mut time, mut span) = (now.date(), None::<NaiveDate>, None::<NaiveTime>, None::<Duration>);
    let mut i = 0;
    let (mut next, mut named) = (false, None::<Weekday>);
    while i < words.len() {
        let w = words[i].clone();
        let after = words.get(i + 1).cloned().unwrap_or_default();
        i += 1;
        // A number and how much of what: "20 min", "2h", "1.5 hours", "an hour".
        let (number, rest) = match w.find(|c: char| !c.is_ascii_digit() && c != '.') { Some(0) if matches!(&*w, "a" | "an") => ("1", ""), Some(0) => ("", &*w), Some(p) => w.split_at(p), None => (&*w, "") };
        if let Ok(many) = number.parse::<f64>() {
            let (unit, own) = if rest.is_empty() { (&*after, false) } else { (rest, true) };
            let minutes = match unit { "m" | "min" | "mins" | "minute" | "minutes" => Some(1.0), "h" | "hr" | "hrs" | "hour" | "hours" => Some(60.0), "d" | "day" | "days" => Some(1440.0), "w" | "week" | "weeks" => Some(10080.0), _ => None };
            if let Some(x) = minutes {
                let total = many * x;
                if !(0.0..=5_256_000.0).contains(&total) { return None }
                span = Some(span.unwrap_or(Duration::zero()) + Duration::seconds((total * 60.0).round() as i64));
                if !own { i += 1 }
                continue;
            }
        }
        if day.is_none() && named.is_none() {
            if let Some(wd) = day_of(&w) { named = Some(wd); continue }
            if w == "today" { day = Some(today); continue }
            if w == "tonight" { day = Some(today); if time.is_none() { time = time_of("tonight") } continue }
            if matches!(&*w, "tomorrow" | "tmr" | "tmrw") { day = today.succ_opt(); continue }
            if w == "week" && next { day = Some(today + Duration::days(i64::from(7 - today.weekday().num_days_from_monday()))); next = false; continue }
            // "28 Dec", "Dec 28", "28th December", with a year or without, and "2026-12-28".
            let num = |x: &str| x.trim_end_matches("st").trim_end_matches("nd").trim_end_matches("rd").trim_end_matches("th").parse::<u32>().ok();
            let pair = num(&w).zip(month_of(&after)).or_else(|| num(&after).zip(month_of(&w)));
            if let Some((d, m)) = pair {
                i += 1;
                let year = words.get(i).filter(|y| y.len() == 4).and_then(|y| y.parse::<i32>().ok());
                day = Some(match year { Some(y) => { i += 1; NaiveDate::from_ymd_opt(y, m, d)? } None => next_date(m, d, today)? });
                continue;
            }
            if let Ok(d) = NaiveDate::parse_from_str(&w, "%Y-%m-%d") { day = Some(d); continue }
        }
        if time.is_none() || matches!(&*w, "morning" | "afternoon" | "evening" | "night") {
            if let Some(x) = time_of(&w) { if time.is_none() { time = Some(x) } continue }
            // "at 3": a bare hour is one of the day's, not of the night's.
            if words.get(i.wrapping_sub(2)).is_some_and(|x| x == "at") && let Ok(h) = w.parse::<u32>() && h < 24 { time = NaiveTime::from_hms_opt(if (1..7).contains(&h) { h + 12 } else { h }, 0, 0); continue }
        }
        match &*w { "next" => next = true, "at" | "on" | "in" | "this" | "the" | "and" | "remind" | "me" => {} _ => return None }
    }
    let when = match (span, day, named, time) {
        (Some(s), None, None, None) => now + s,
        // "in 2 days at 9:00"
        (Some(s), None, None, Some(t)) if s >= Duration::days(1) => (now + s).date().and_time(t),
        (Some(_), ..) => return None,
        (None, d, named, t) => {
            let time = t.unwrap_or(NaiveTime::from_hms_opt(MORNING, 0, 0)?);
            match (d, named) {
                (Some(d), _) => d.and_time(time),
                (None, Some(wd)) => {
                    let mut ahead = (i64::from(wd.num_days_from_monday()) - i64::from(today.weekday().num_days_from_monday())).rem_euclid(7);
                    if ahead == 0 && (next || today.and_time(time) <= now) { ahead = 7 }
                    (today + Duration::days(ahead)).and_time(time)
                }
                // Only a time: today, or tomorrow if that is over.
                (None, None) => { t?; let x = today.and_time(time); if x <= now { x + Duration::days(1) } else { x } }
            }
        }
    };
    (when > now && when.year() < now.year() + 10).then_some(when)
}

/// "today at 6:00 PM", "tomorrow at 10:00 AM", "Monday at 9:00 AM", "28 Dec at 9:00 AM", and the same for what is over.
pub fn say(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = t.format("%-I:%M %p");
    let day = match (t.date() - now.date()).num_days() {
        0 => "today".into(), 1 => "tomorrow".into(), -1 => "yesterday".into(),
        2..=6 => t.format("%A").to_string(),
        _ if t.year() == now.year() => t.format("%-d %b").to_string(),
        _ => t.format("%-d %b %Y").to_string(),
    };
    format!("{day} at {time}")
}

/// The time of day alone, and how long until then as the lists say it: "20m", "3h", "2d".
pub fn clock(t: NaiveDateTime) -> String { t.format("%-I:%M %p").to_string() }
pub fn until(t: NaiveDateTime, now: NaiveDateTime) -> String {
    match (t - now).num_minutes() { m if m < 1 => "now".into(), m if m < 60 => format!("{m}m"), m if m < 1440 => format!("{}h", m / 60), m => format!("{}d", m / 1440) }
}
/// "Due now", or when it was if Carbon says so late.
pub fn due(t: NaiveDateTime, now: NaiveDateTime) -> String {
    if now - t < Duration::minutes(2) { "Due now".into() } else if t.date() == now.date() { format!("Was due at {}", clock(t)) } else { format!("Was due {}", say(t, now)) }
}

/// The times the menu offers.
pub const NAMES: [&str; 4] = ["In an hour", "This evening", "Tomorrow", "Next Monday"];
/// Those that make sense now, by their place among the names.
pub fn choices(now: NaiveDateTime) -> Vec<(usize, NaiveDateTime)> {
    let at = |d: NaiveDate, h| d.and_hms_opt(h, 0, 0).unwrap_or(now);
    let today = now.date();
    let minute = now.date().and_hms_opt(chrono::Timelike::hour(&now), chrono::Timelike::minute(&now), 0).unwrap_or(now);
    let mut v = vec![(0, minute + Duration::hours(1))];
    if now + Duration::hours(1) < at(today, 18) { v.push((1, at(today, 18))) }
    v.push((2, at(today + Duration::days(1), MORNING)));
    let monday = today + Duration::days(i64::from(7 - today.weekday().num_days_from_monday()));
    if (monday - today).num_days() > 1 { v.push((3, at(monday, MORNING))) }
    v
}

// ---- Waiting for the time ----

static NEXT: LazyLock<(Mutex<Option<NaiveDateTime>>, Condvar)> = LazyLock::new(Default::default);
/// Tells the waiting thread what comes next. Nothing does while there are no reminders, and then nothing runs.
pub fn wait_for(next: Option<NaiveDateTime>) {
    let mut n = NEXT.0.lock().unwrap_or_else(|e| e.into_inner());
    if *n != next { *n = next; NEXT.1.notify_all() }
}
/// Calls `due` whenever a time has come. It is the clock that is looked at, at least every 15 seconds, so a computer that
/// slept or whose clock was changed is right again at once.
pub fn start(db: Arc<DbState>, due: impl Fn(Vec<Reminder>) + Send + 'static) {
    std::thread::spawn(move || {
        wait_for(db.next_reminder());
        let mut n = NEXT.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let Some(at) = *n else { n = NEXT.1.wait(n).unwrap_or_else(|e| e.into_inner()); continue };
            let left = at - Local::now().naive_local();
            if left > Duration::zero() {
                let nap = left.to_std().unwrap_or_default().min(std::time::Duration::from_secs(15)) + std::time::Duration::from_millis(20);
                n = NEXT.1.wait_timeout(n, nap).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            *n = None;
            drop(n);
            // Should the history be busy, a little later.
            let came = db.ring(Local::now().naive_local()).unwrap_or_else(|_| { std::thread::sleep(std::time::Duration::from_secs(5)); vec![] });
            if !came.is_empty() { due(came) }
            wait_for(db.next_reminder());
            n = NEXT.0.lock().unwrap_or_else(|e| e.into_inner());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // A Friday.
    fn now() -> NaiveDateTime { NaiveDateTime::parse_from_str("2026-12-25 14:20:30", KEPT).unwrap() }
    #[test]
    fn reads_times_as_people_write_them() {
        for (text, want) in [
            ("tomorrow", "2026-12-26 10:00:00"), ("tomorrow at 10", "2026-12-26 10:00:00"), ("tomorrow 9am", "2026-12-26 09:00:00"), ("Tomorrow at 3 PM", "2026-12-26 15:00:00"), ("3pm", "2026-12-25 15:00:00"), ("9am", "2026-12-26 09:00:00"),
            ("15:30", "2026-12-25 15:30:00"), ("at 4", "2026-12-25 16:00:00"), ("noon", "2026-12-26 12:00:00"), ("in 20 min", "2026-12-25 14:40:30"), ("20m", "2026-12-25 14:40:30"), ("2h", "2026-12-25 16:20:30"), ("in an hour", "2026-12-25 15:20:30"),
            ("1h 30m", "2026-12-25 15:50:30"), ("1.5 hours", "2026-12-25 15:50:30"), ("in 2 days", "2026-12-27 14:20:30"), ("in 2 days at 9:00", "2026-12-27 09:00:00"), ("monday", "2026-12-28 10:00:00"), ("mon 8:15", "2026-12-28 08:15:00"), ("friday", "2027-01-01 10:00:00"),
            ("friday 5pm", "2026-12-25 17:00:00"), ("next friday 5pm", "2027-01-01 17:00:00"), ("next week", "2026-12-28 10:00:00"), ("28 dec 9am", "2026-12-28 09:00:00"), ("Dec 28, 9:30 am", "2026-12-28 09:30:00"), ("3rd January", "2027-01-03 10:00:00"),
            ("5 may 2027 at 12:00", "2027-05-05 12:00:00"), ("2027-02-01 8am", "2027-02-01 08:00:00"), ("tonight", "2026-12-25 20:00:00"), ("this evening", "2026-12-25 18:00:00"), ("tomorrow morning", "2026-12-26 09:00:00"), ("monday afternoon", "2026-12-28 14:00:00"), ("29 feb", "2028-02-29 10:00:00"),
            ("12am", "2026-12-26 00:00:00"), ("12pm", "2026-12-26 12:00:00"), ("remind me on sunday at 11", "2026-12-27 11:00:00"),
        ] { assert_eq!(read(text, now()).map(|t| t.format(KEPT).to_string()).as_deref(), Some(want), "{text}") }
    }
    #[test]
    fn takes_nothing_it_does_not_understand() {
        for text in ["", "soon", "tomorrow maybe", "25:00", "13pm", "0 min", "in", "at", "next", "today 9am", "31 feb", "5", "-1h", "in 99999999 days", "1 jan 2020", "3pm in 2h", "9:5", "dec", "é", "10:75", "in 2 days monday"] { assert_eq!(read(text, now()), None, "{text}") }
    }
    #[test]
    fn says_and_offers_times() {
        let at = |t: &str| NaiveDateTime::parse_from_str(t, KEPT).unwrap();
        for (t, want) in [("2026-12-25 18:00:00", "today at 6:00 PM"), ("2026-12-26 10:00:00", "tomorrow at 10:00 AM"), ("2026-12-28 09:00:00", "Monday at 9:00 AM"), ("2026-12-24 10:00:00", "yesterday at 10:00 AM"), ("2026-12-20 10:00:00", "20 Dec at 10:00 AM"), ("2027-01-03 10:00:00", "3 Jan 2027 at 10:00 AM")] { assert_eq!(say(at(t), now()), want) }
        let names = |t: &str| choices(at(t)).into_iter().map(|c| NAMES[c.0]).collect::<Vec<_>>();
        assert_eq!(names("2026-12-25 14:20:30"), ["In an hour", "This evening", "Tomorrow", "Next Monday"]);
        assert_eq!(names("2026-12-27 20:00:00"), ["In an hour", "Tomorrow"], "on a Sunday tomorrow is Monday");
        for h in 0..24 { let t = now().date().and_hms_opt(h, 59, 59).unwrap(); assert!(choices(t).iter().all(|c| c.1 > t) && choices(t).windows(2).all(|p| p[0].1 < p[1].1), "{h}") }
    }
}
