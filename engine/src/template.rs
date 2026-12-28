//! Snippet placeholders: `{clipboard}`, `{date +3d}`, `{argument name="Today"}`, `{snippet:Name}`, `{cursor}`…
//!
//! Same syntax as Carbon 0.1. Nothing here touches the system, so the editor's live preview and a
//! real expansion are the same code.
use chrono::{Datelike, Duration, Months, NaiveDateTime, Timelike};
use std::collections::HashMap;

pub struct Context<'a> {
    pub now: NaiveDateTime,
    /// Latest clip first.
    pub recents: &'a [String],
    pub selection: Option<&'a str>,
    pub args: &'a HashMap<String, String>,
    /// Body of the snippet with this name, ignoring case.
    pub snippet: &'a dyn Fn(&str) -> Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece { pub text: String, pub filled: bool }

#[derive(Clone, Debug, PartialEq)]
pub struct Ask { pub name: String, pub default: Option<String>, pub options: Vec<String> }

#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub pieces: Vec<Piece>,
    /// Characters before `{cursor}`.
    pub cursor: Option<usize>,
}
impl Output {
    pub fn text(&self) -> String { self.pieces.iter().map(|p| p.text.as_str()).collect() }
    fn chars(&self) -> usize { self.pieces.iter().map(|p| p.text.chars().count()).sum() }
    fn push(&mut self, s: &str, filled: bool) {
        if s.is_empty() { return }
        match self.pieces.last_mut() { Some(p) if p.filled == filled => p.text.push_str(s), _ => self.pieces.push(Piece { text: s.into(), filled }) }
    }
}

/// Splits a body into plain text and `{…}` tokens, with the byte range of each. A brace inside
/// quotes does not close a token.
pub fn tokens(body: &str) -> Vec<(std::ops::Range<usize>, bool)> {
    let (mut out, mut plain, mut i) = (Vec::new(), 0, 0);
    while let Some(open) = body[i..].find('{').map(|n| n + i) {
        let mut quoted = false;
        let close = body[open + 1..].char_indices().find(|(_, c)| { if *c == '"' { quoted = !quoted } *c == '}' && !quoted });
        let Some((n, _)) = close else { break };
        let end = open + 1 + n + 1;
        if open > plain { out.push((plain..open, false)) }
        out.push((open..end, true));
        (plain, i) = (end, end);
    }
    if plain < body.len() { out.push((plain..body.len(), false)) }
    out
}

fn word(head: &str) -> String { head.split_whitespace().next().unwrap_or("").to_lowercase() }

fn option(head: &str, key: &str) -> Option<String> {
    let at = head.to_ascii_lowercase().find(&format!("{key}="))? + key.len() + 1;
    let rest = head[at..].trim_start();
    if let Some(q) = rest.strip_prefix('"') { return Some(q[..q.find('"')?].into()) }
    let v = rest.split_whitespace().next()?;
    Some(v.into())
}

/// True when this app fills `token` in, so the editor can draw it as a live chip.
pub fn known(token: &str) -> bool {
    let inner = token.trim_start_matches('{').trim_end_matches('}').trim();
    let head = inner.split('|').next().unwrap_or("").trim();
    inner.to_lowercase().starts_with("snippet:")
        || ["cursor", "clipboard", "selection", "selectedtext", "date", "time", "datetime", "day", "uuid", "argument"].contains(&word(head).trim_end_matches(':'))
}

fn argument(head: &str) -> Ask {
    let named = option(head, "name").or_else(|| head.split_once(':').map(|(_, n)| n.trim().to_owned())).filter(|n| !n.is_empty());
    let options = option(head, "options").map(|s| s.split(',').map(|o| o.trim().to_owned()).filter(|o| !o.is_empty()).collect()).unwrap_or_default();
    Ask { name: named.unwrap_or_else(|| "Argument".into()), default: option(head, "default"), options }
}

/// Every value to ask for before pasting, each name once, nested snippets included.
pub fn asks(body: &str, snippet: &dyn Fn(&str) -> Option<String>) -> Vec<Ask> {
    fn walk(body: &str, snippet: &dyn Fn(&str) -> Option<String>, path: &mut Vec<String>, out: &mut Vec<Ask>) {
        for (r, _) in tokens(body).into_iter().filter(|t| t.1) {
            let inner = body[r.start + 1..r.end - 1].trim();
            if let Some(name) = nested(inner) {
                if path.len() < 5 && !path.contains(&name.to_lowercase()) && let Some(b) = snippet(name) {
                    path.push(name.to_lowercase());
                    walk(&b, snippet, path, out);
                    path.pop();
                }
            } else {
                let head = inner.split('|').next().unwrap_or("").trim();
                if word(head).trim_end_matches(':') == "argument" { let a = argument(head); if out.iter().all(|x| x.name != a.name) { out.push(a) } }
            }
        }
    }
    let mut out = Vec::new();
    walk(body, snippet, &mut Vec::new(), &mut out);
    out
}
fn nested(inner: &str) -> Option<&str> {
    let head = inner.get(..8)?;
    head.eq_ignore_ascii_case("snippet:").then(|| inner[8..].trim()).filter(|n| !n.is_empty())
}

pub fn expand(body: &str, cx: &Context) -> Output {
    let mut out = Output::default();
    run(body, cx, &mut Vec::new(), false, &mut out);
    out
}
fn run(body: &str, cx: &Context, path: &mut Vec<String>, inside: bool, out: &mut Output) {
    for (r, token) in tokens(body) {
        let raw = &body[r];
        if !token { out.push(raw, inside); continue }
        let inner = raw[1..raw.len() - 1].trim();
        if inner.eq_ignore_ascii_case("cursor") { let at = out.chars(); out.cursor.get_or_insert(at); continue }
        if let Some(name) = nested(inner) {
            let key = name.to_lowercase();
            match (cx.snippet)(name) {
                Some(b) if path.len() < 5 && !path.contains(&key) => { path.push(key); run(&b, cx, path, true, out); path.pop(); }
                _ => out.push(raw, inside),
            }
            continue;
        }
        match value(inner, cx) { Some(v) => out.push(&v, true), None => out.push(raw, inside) }
    }
}

fn value(inner: &str, cx: &Context) -> Option<String> {
    let mut parts = inner.split('|').map(str::trim);
    let head = parts.next()?;
    let first = || cx.recents.first().cloned().unwrap_or_default();
    let mut v = match word(head).trim_end_matches(':') {
        "clipboard" => match option(head, "offset") { Some(n) => cx.recents.get(n.parse::<usize>().ok()?).cloned().unwrap_or_default(), None => first() },
        "selection" | "selectedtext" => cx.selection.filter(|s| !s.trim().is_empty()).map_or_else(first, str::to_owned),
        "date" => moment(head, cx.now, "d MMMM yyyy", |t, l| local_date(t, l, false))?,
        "time" => moment(head, cx.now, "h:mm A", local_time)?,
        "datetime" => moment(head, cx.now, "d MMMM yyyy, h:mm A", |t, l| Some(format!("{}, {}", local_date(t, l, false)?, local_time(t, l)?)))?,
        "day" => moment(head, cx.now, "EEEE", |t, l| local_date(t, l, true))?,
        "uuid" => uuid(),
        "argument" => { let a = argument(head); cx.args.get(&a.name).cloned().or(a.default).unwrap_or(a.name) }
        _ => return None,
    };
    for m in parts {
        v = match m.to_lowercase().as_str() {
            "uppercase" => v.to_uppercase(), "lowercase" => v.to_lowercase(), "trim" => v.trim().to_owned(),
            "percent-encode" => percent(&v), "json-stringify" => serde_json::to_string(&v).ok()?, "raw" => v,
            _ => return None,
        };
    }
    Some(v)
}

fn moment(head: &str, now: NaiveDateTime, usual: &str, local: impl Fn(NaiveDateTime, &str) -> Option<String>) -> Option<String> {
    let shift = option(head, "offset").or_else(|| head.split_whitespace().skip(1).find(|w| w.starts_with(['+', '-'])).map(str::to_owned));
    let at = match shift { Some(s) if !s.trim().is_empty() => offset(now, &s)?, _ => now };
    match (option(head, "format"), option(head, "locale").filter(|l| !l.is_empty())) {
        // A pattern already says how to write it, so the two together mean nothing.
        (Some(_), Some(_)) => None,
        (None, Some(l)) => local(at, &l),
        (f, None) => Some(format(at, f.as_deref().unwrap_or(usual))),
    }
}

// Dates as another language writes them, `locale="de-DE"`. Windows knows the names and the order.
#[repr(C)]
struct SystemTime([u16; 8]);
#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsValidLocaleName(name: *const u16) -> i32;
    fn GetLocaleInfoEx(name: *const u16, kind: u32, out: *mut u16, len: i32) -> i32;
    fn GetDateFormatEx(name: *const u16, flags: u32, date: *const SystemTime, format: *const u16, out: *mut u16, len: i32, calendar: *const u16) -> i32;
    fn GetTimeFormatEx(name: *const u16, flags: u32, time: *const SystemTime, format: *const u16, out: *mut u16, len: i32) -> i32;
}
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn system(t: NaiveDateTime) -> SystemTime { SystemTime([t.year() as u16, t.month() as u16, t.weekday().num_days_from_sunday() as u16, t.day() as u16, t.hour() as u16, t.minute() as u16, t.second() as u16, 0]) }
fn filled(f: impl Fn(*mut u16, i32) -> i32) -> Option<String> {
    let mut b = [0u16; 160];
    let n = f(b.as_mut_ptr(), b.len() as i32);
    (n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
}
fn known_locale(l: &str) -> Option<Vec<u16>> {
    let name = wide(l);
    // SAFETY: `name` ends in a zero and outlives the call.
    (unsafe { IsValidLocaleName(name.as_ptr()) } != 0).then_some(name)
}
/// "Dec 23, 2026" in en-US, "23. Dez 2026" in de-DE; or only the weekday.
fn local_date(t: NaiveDateTime, l: &str, weekday: bool) -> Option<String> {
    let (name, at) = (known_locale(l)?, system(t));
    let pattern = if weekday { "dddd".to_owned() } else {
        // The long date without its weekday, and with short months.
        // SAFETY: the buffer's length is passed with it.
        let long = filled(|b, n| unsafe { GetLocaleInfoEx(name.as_ptr(), 0x20, b, n) })?;
        long.replace("dddd", "").replace("MMMM", "MMM").trim_matches(|c: char| c.is_whitespace() || c == ',' || c == '،').to_owned()
    };
    let pattern = wide(&pattern);
    // SAFETY: every string ends in a zero and outlives the call; the buffer's length is passed with it.
    filled(|b, n| unsafe { GetDateFormatEx(name.as_ptr(), 0, &raw const at, pattern.as_ptr(), b, n, std::ptr::null()) })
}
fn local_time(t: NaiveDateTime, l: &str) -> Option<String> {
    let (name, at) = (known_locale(l)?, system(t));
    // SAFETY: as in `local_date`.
    filled(|b, n| unsafe { GetTimeFormatEx(name.as_ptr(), 0, &raw const at, std::ptr::null(), b, n) })
}

/// `+3d`, `-1M`, `+1d12h`: minutes, hours, days, weeks, months, years.
fn offset(now: NaiveDateTime, s: &str) -> Option<NaiveDateTime> {
    let (mut out, mut sign, mut digits, mut any) = (now, 1, String::new(), false);
    for c in s.chars().filter(|c| !c.is_whitespace()) {
        match c {
            '+' => sign = 1, '-' => sign = -1, '0'..='9' => digits.push(c),
            _ => {
                let n = sign * std::mem::take(&mut digits).parse::<i64>().ok()?;
                let months = |n: i64| { let m = Months::new(u32::try_from(n.unsigned_abs()).ok()?); if n < 0 { out.checked_sub_months(m) } else { out.checked_add_months(m) } };
                out = match c {
                    'm' => out.checked_add_signed(Duration::try_minutes(n)?)?, 'h' => out.checked_add_signed(Duration::try_hours(n)?)?,
                    'd' => out.checked_add_signed(Duration::try_days(n)?)?, 'w' => out.checked_add_signed(Duration::try_weeks(n)?)?,
                    'M' => months(n)?, 'y' => months(n.checked_mul(12)?)?, _ => return None,
                };
                any = true;
            }
        }
    }
    (any && digits.is_empty()).then_some(out)
}

pub fn format(t: NaiveDateTime, f: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let (month, day) = (MONTHS[t.month0() as usize], DAYS[t.weekday().num_days_from_sunday() as usize]);
    let (pm, h12) = t.hour12();
    let mut out = String::new();
    let mut rest = f;
    'next: while let Some(c) = rest.chars().next() {
        for tok in ["yyyy", "yy", "MMMM", "MMM", "MM", "M", "EEEE", "EEE", "dd", "d", "HH", "H", "hh", "h", "mm", "m", "ss", "s", "A", "a"] {
            let Some(after) = rest.strip_prefix(tok) else { continue };
            out.push_str(&match tok {
                "yyyy" => t.year().to_string(), "yy" => format!("{:02}", t.year().rem_euclid(100)),
                "MMMM" => month.into(), "MMM" => month[..3].into(), "MM" => format!("{:02}", t.month()), "M" => t.month().to_string(),
                "EEEE" => day.into(), "EEE" => day[..3].into(), "dd" => format!("{:02}", t.day()), "d" => t.day().to_string(),
                "HH" => format!("{:02}", t.hour()), "H" => t.hour().to_string(), "hh" => format!("{h12:02}"), "h" => h12.to_string(),
                "mm" => format!("{:02}", t.minute()), "m" => t.minute().to_string(), "ss" => format!("{:02}", t.second()), "s" => t.second().to_string(),
                "A" => if pm { "PM" } else { "AM" }.into(), _ => if pm { "pm" } else { "am" }.into(),
            });
            rest = after;
            continue 'next;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let r = || RandomState::new().build_hasher().finish();
    let (a, b) = (r(), r());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, (b >> 48) & 0x3fff | 0x8000, b & 0xffff_ffff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn go(body: &str) -> Output {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap().and_hms_opt(18, 52, 7).unwrap();
        let recents = ["first".to_owned(), " Second one ".to_owned()];
        let args = HashMap::from([("Today".to_owned(), "Editor".to_owned())]);
        expand(body, &Context { now, recents: &recents, selection: None, args: &args, snippet: &|n| match n.to_lowercase().as_str() { "sig" => Some("Thanks, {cursor}S".into()), "loop" => Some("a{snippet:loop}".into()), _ => None } })
    }
    fn text(body: &str) -> String { go(body).text() }

    #[test] fn dates() {
        assert_eq!(text("{date} {time} {day}"), "23 December 2026 6:52 PM Wednesday");
        assert_eq!(text("{date +3d}|{date -1M}|{date offset=\"+1y\"}"), "26 December 2026|23 November 2026|23 December 2027");
        assert_eq!(text("{date format=\"yyyy-MM-dd\"} {time format=\"HH:mm:ss\"}"), "2026-12-23 18:52:07");
        assert_eq!(text("{date format=\"d MMM à yyyy\"}"), "23 Dec à 2026");
        assert_eq!(text("{date +zz}"), "{date +zz}");
        assert_eq!(text("{date +99999999999999d}"), "{date +99999999999999d}");
    }
    #[test] fn dates_in_other_languages() {
        assert_eq!(text("{date locale=\"en-US\"}"), "Dec 23, 2026");
        assert_eq!(text("{day locale=\"de-DE\"} {day locale=fr-FR | uppercase}"), "Mittwoch MERCREDI");
        assert!(text("{date locale=\"de-DE\"}").contains("Dez"));
        assert_eq!(text("{time locale=\"de-DE\"}"), "18:52:07");
        for s in ["{date locale=\"not a place\"}", "{date format=\"yyyy\" locale=\"en-US\"}"] { assert_eq!(text(s), s) }
    }
    #[test] fn clipboard_and_changes() {
        assert_eq!(text("{clipboard} {clipboard offset=1 | trim | uppercase}"), "first SECOND ONE");
        assert_eq!(text("{selection}"), "first");
        assert_eq!(text("{clipboard offset=1 | percent-encode}"), "%20Second%20one%20");
        assert_eq!(text("{clipboard | shout}"), "{clipboard | shout}");
    }
    #[test] fn leaves_other_braces_alone() {
        for s in ["fn a() { b }", "{", "}", "{}", "{ {", "é{x}é"] { assert_eq!(text(s), s) }
    }
    #[test] fn arguments() {
        assert_eq!(text("{argument name=\"Today\"} {argument: Today} {argument name=\"X\" default=\"y\"}"), "Editor Editor y");
        let a = asks("{argument name=\"A\" options=\"x, y\"}{argument name=\"A\"}{argument}", &|_| None);
        assert_eq!(a, vec![Ask { name: "A".into(), default: None, options: vec!["x".into(), "y".into()] }, Ask { name: "Argument".into(), default: None, options: vec![] }]);
    }
    #[test] fn nested_and_cursor() {
        let o = go("Hi é {snippet:Sig}");
        assert_eq!((o.text().as_str(), o.cursor), ("Hi é Thanks, S", Some(13)));
        assert_eq!(text("{snippet:loop}"), "a{snippet:loop}");
        assert_eq!(text("{snippet:none}"), "{snippet:none}");
    }
    #[test] fn marks_what_was_filled() {
        assert_eq!(go("On {day}.").pieces, vec![Piece { text: "On ".into(), filled: false }, Piece { text: "Wednesday".into(), filled: true }, Piece { text: ".".into(), filled: false }]);
    }
}
