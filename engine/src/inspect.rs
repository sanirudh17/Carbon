//! Recognises structured text in a clip (tokens, dates, colors, URLs, JSON…) and works out what is
//! useful about it. Everything happens on this computer; ordinary prose gives `None`.
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone { Ok, Warn, Muted }

#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    pub kind: &'static str,
    pub title: String,
    pub badge: Option<(String, Tone)>,
    pub rows: Vec<(String, String)>,
    /// The decoded text, when the clip is an encoding of something readable.
    pub decoded: Option<String>,
    /// What the main copy button is called, and what it copies.
    pub copy: (&'static str, String),
}

const MAX_CHARS: usize = 131_072;
const EPOCH: std::ops::RangeInclusive<i64> = 1_000_000_000_000..=4_102_444_800_000;

macro_rules! re { ($x:literal) => {{ static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($x).unwrap()); &*R }} }

fn row(a: &str, b: impl Into<String>) -> (String, String) { (a.into(), b.into()) }
fn muted(s: impl Into<String>) -> Option<(String, Tone)> { Some((s.into(), Tone::Muted)) }

fn unquote(s: &str) -> &str {
    let t = s.trim();
    for q in ['"', '\'', '`'] {
        if t.len() >= 2 && let Some(x) = t.strip_prefix(q).and_then(|x| x.strip_suffix(q)) { return x.trim() }
    }
    t
}
fn untail(s: &str) -> &str { unquote(s.trim_end_matches([',', ';'])) }

fn base64_text(s: &str) -> Option<String> {
    use base64::{Engine, alphabet, engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig}};
    let e = GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true));
    String::from_utf8(e.decode(s.replace('-', "+").replace('_', "/")).ok()?).ok()
}
/// Like `decodeURIComponent`: `None` when an escape is malformed.
fn unescape(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut b = s.bytes();
    while let Some(c) = b.next() {
        if c != b'%' { out.push(c); continue }
        let hex = [b.next()?, b.next()?];
        out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    String::from_utf8(out).ok()
}
fn pretty(v: &Value) -> String { serde_json::to_string_pretty(v).unwrap_or_default() }

fn relative(delta: i64) -> String {
    let abs = delta.unsigned_abs() as f64;
    let wrap = |x: String| if delta > 0 { format!("in {x}") } else { format!("{x} ago") };
    const DAY: f64 = 86_400_000.0;
    match abs {
        a if a < 60_000.0 => if delta > 0 { "in <1m".into() } else { "just now".into() },
        a if a < 3_600_000.0 => wrap(format!("{:.0}m", (a / 60_000.0).round())),
        a if a < DAY => wrap(format!("{:.0}h", (a / 3_600_000.0).round())),
        a if a < 365.0 * DAY => wrap(format!("{:.0}d", (a / DAY).round())),
        a => wrap(format!("{:.1}y", a / (365.0 * DAY))),
    }
}
fn at(ms: i64) -> Option<DateTime<Utc>> { Utc.timestamp_millis_opt(ms).single() }
fn local(t: DateTime<Utc>) -> String { t.with_timezone(&Local).format("%-d %b %Y, %-I:%M:%S %p").to_string() }
fn iso(t: DateTime<Utc>) -> String { t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }

fn token(s: &str, now: i64) -> Option<Inspection> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.len() < 4 || !re!(r"^[A-Za-z0-9_-]+$").is_match(p)) { return None }
    let object = |s: &str| serde_json::from_str::<Map<String, Value>>(&base64_text(s)?).ok();
    let (header, payload) = (object(parts[0])?, object(parts[1])?);
    let text = |k: &str| header.get(k).and_then(Value::as_str);
    if text("alg").is_none() && text("typ").is_none() { return None }
    let mut rows = vec![];
    match payload.get("sub") { Some(Value::String(x)) => rows.push(row("Subject", x)), Some(Value::Number(n)) => rows.push(row("Subject", n.to_string())), _ => {} }
    for (k, name) in [("iss", "Issuer"), ("aud", "Audience")] { if let Some(x) = payload.get(k).and_then(Value::as_str) { rows.push(row(name, x)) } }
    let time = |k: &str| payload.get(k).and_then(Value::as_f64).and_then(|x| at((x * 1000.0) as i64));
    let mut badge = None;
    if let Some(t) = time("exp") {
        let left = t.timestamp_millis() - now;
        badge = Some(if left <= 0 { (format!("Expired {}", relative(left)), Tone::Warn) } else { (format!("Active, ends {}", relative(left)), Tone::Ok) });
        rows.push(row("Expires", local(t)));
    }
    if let Some(t) = time("iat") { rows.push(row("Issued", local(t))) }
    let body = pretty(&Value::Object(payload.clone()));
    Some(Inspection { kind: "jwt", title: format!("JWT, {}", text("alg").unwrap_or("unsigned")), badge, rows, decoded: Some(body.clone()), copy: ("Copy payload", body) })
}
fn jwt(s: &str, now: i64) -> Option<Inspection> {
    if s.len() > 8192 { return None }
    let bare = re!(r"(?i)^Authorization\s*:\s*").replace(s, "");
    let bare = re!(r"(?i)^Bearer\s+").replace(&bare, "");
    token(untail(&bare), now).or_else(|| {
        if s.len() > 4096 || !s.contains("eyJ") { return None }
        token(re!(r"\b(eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,})\b").captures(s)?.get(1)?.as_str(), now)
    })
}

fn timestamp(s: &str, now: i64) -> Option<Inspection> {
    let s = untail(s);
    if !re!(r"^\d{10}(?:\d{3}|\d{6}|\d{9})?$").is_match(s) { return None }
    let (ms, unit) = match s.len() { 10 => (s.parse::<i64>().ok()? * 1000, "s"), 13 => (s.parse().ok()?, "ms"), 16 => (s[..13].parse().ok()?, "µs"), _ => (s[..13].parse().ok()?, "ns") };
    if !EPOCH.contains(&ms) { return None }
    let t = at(ms)?;
    Some(Inspection { kind: "timestamp", title: format!("Unix timestamp ({unit})"), badge: muted(relative(ms - now)), rows: vec![row("Local", local(t)), row("UTC", iso(t))], decoded: None, copy: ("Copy ISO date", iso(t)) })
}

fn date(s: &str, now: i64) -> Option<Inspection> {
    let s = untail(s);
    if s.len() > 64 { return None }
    let day = re!(r"^\d{4}-\d{2}-\d{2}$").is_match(s);
    let full = re!(r"^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(?::\d{2}(?:\.\d{1,9})?)?(?:Z|[+-]\d{2}:?\d{2})?$").is_match(s);
    let http = re!(r"(?i)^(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun),\s+\d{1,2}\s+(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\s+\d{4}\s+\d{2}:\d{2}(?::\d{2})?\s+(?:GMT|UTC|[+-]\d{4})$").is_match(s);
    let t: DateTime<Utc> = if day { NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0)?.and_utc() }
        else if http { DateTime::parse_from_rfc2822(&s.replace("UTC", "GMT")).ok()?.with_timezone(&Utc) }
        else if full {
            let x = s.replacen(' ', "T", 1);
            ["%Y-%m-%dT%H:%M:%S%.f%#z", "%Y-%m-%dT%H:%M%#z"].iter().find_map(|f| DateTime::parse_from_str(&x.replace('Z', "+0000"), f).ok()).map(|t| t.with_timezone(&Utc))
                // Without an offset the time is this computer's own.
                .or_else(|| ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(&x, f).ok()).and_then(|t| Local.from_local_datetime(&t).earliest()).map(|t| t.with_timezone(&Utc)))?
        } else { return None };
    let ms = t.timestamp_millis();
    let secs = ms.div_euclid(1000).to_string();
    let shown = if day { t.format("%-d %B %Y").to_string() } else { local(t) };
    Some(Inspection { kind: "iso_date", title: if http { "HTTP date" } else if day { "Date" } else { "ISO date" }.into(), badge: muted(relative(ms - now)),
        rows: vec![row("Local", shown), row("Unix (s)", &*secs), row("Unix (ms)", ms.to_string())], decoded: None, copy: ("Copy Unix time", secs) })
}

fn to_hsl(rgb: [u8; 3]) -> [i32; 3] {
    let [r, g, b] = rgb.map(|x| x as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    let h = if d == 0.0 { 0.0 } else if max == r { ((g - b) / d) % 6.0 } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
    [if h < 0.0 { h + 360.0 } else { h }, s * 100.0, l * 100.0].map(|x| x.round() as i32)
}
fn from_hsl(h: f64, s: f64, l: f64) -> [u8; 3] {
    let (s, l) = (s / 100.0, l / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let rgb = match h as i32 { ..60 => [c, x, 0.0], 60..120 => [x, c, 0.0], 120..180 => [0.0, c, x], 180..240 => [0.0, x, c], 240..300 => [x, 0.0, c], _ => [c, 0.0, x] };
    rgb.map(|v| ((v + l - c / 2.0) * 255.0).round() as u8)
}
fn color(s: &str) -> Option<Inspection> {
    if s.len() > 96 || s.contains('\n') { return None }
    // A whole declaration works too: `color: #5B7CFA;`
    let s = re!(r"(?i)^(?:--[a-z0-9-]+|[a-z-]+)\s*:\s*").replace(s, "");
    let s = unquote(s.trim_end().trim_end_matches(';'));
    let alpha = |x: Option<regex::Match>| x.map_or(1.0, |m| { let m = m.as_str(); match m.strip_suffix('%') { Some(p) => p.parse::<f64>().map(|x| x / 100.0), None => m.parse() }.unwrap_or(1.0).clamp(0.0, 1.0) });
    let is_hex = s.starts_with('#');
    let (rgb, a) = if let Some(m) = re!(r"^#([0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$").captures(s) {
        let full: String = if m[1].len() < 5 { m[1].chars().flat_map(|c| [c, c]).collect() } else { m[1].into() };
        let byte = |n: usize| full.get(n..n + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
        ([byte(0)?, byte(2)?, byte(4)?], byte(6).map_or(1.0, |a| a as f64 / 255.0))
    } else if let Some(m) = re!(r"(?i)^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*([\d.]+%?))?\s*\)$").captures(s).or_else(|| re!(r"(?i)^rgba?\(\s*(\d{1,3})\s+(\d{1,3})\s+(\d{1,3})(?:\s*/\s*([\d.]+%?))?\s*\)$").captures(s)) {
        ([m[1].parse().ok()?, m[2].parse().ok()?, m[3].parse().ok()?], alpha(m.get(4)))
    } else {
        let m = re!(r"(?i)^hsla?\(\s*(\d{1,3})(?:deg)?\s*,\s*(\d{1,3})%\s*,\s*(\d{1,3})%(?:\s*,\s*([\d.]+%?))?\s*\)$").captures(s).or_else(|| re!(r"(?i)^hsla?\(\s*(\d{1,3})(?:deg)?\s+(\d{1,3})%\s+(\d{1,3})%(?:\s*/\s*([\d.]+%?))?\s*\)$").captures(s))?;
        let n = |i: usize| m[i].parse::<f64>().ok();
        let (sat, l) = (n(2)?, n(3)?);
        if sat > 100.0 || l > 100.0 { return None }
        (from_hsl(n(1)? % 360.0, sat, l), alpha(m.get(4)))
    };
    let ([r, g, b], [h, sat, l]) = (rgb, to_hsl(rgb));
    let see = a < 0.999;
    let short = (a * 100.0).round() / 100.0;
    let hex = if see { format!("#{r:02X}{g:02X}{b:02X}{:02X}", (a * 255.0).round() as u8) } else { format!("#{r:02X}{g:02X}{b:02X}") };
    let rgb = if see { format!("rgba({r}, {g}, {b}, {short})") } else { format!("rgb({r}, {g}, {b})") };
    let hsl = if see { format!("hsla({h}, {sat}%, {l}%, {short})") } else { format!("hsl({h}, {sat}%, {l}%)") };
    let copy = if is_hex { ("Copy RGB", rgb.clone()) } else { ("Copy HEX", hex.clone()) };
    Some(Inspection { kind: "color", title: "Color".into(), badge: muted(&*hex), rows: vec![row("HEX", hex), row("RGB", rgb), row("HSL", hsl)], decoded: None, copy })
}

fn uuid(s: &str, now: i64) -> Option<Inspection> {
    if s.len() > 64 || s.contains('\n') { return None }
    let s = untail(s);
    let s = if s.get(..9).is_some_and(|x| x.eq_ignore_ascii_case("urn:uuid:")) { &s[9..] } else { s };
    let s = s.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(s);
    if let Some(m) = re!(r"^([0-9a-fA-F]{8})-([0-9a-fA-F]{4})-([1-8])[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}$").captures(s) {
        let compact = s.replace('-', "").to_lowercase();
        let mut rows = vec![row("Version", format!("UUID v{}", &m[3])), row("Compact", &*compact)];
        if &m[3] == "7" && let Ok(ms) = i64::from_str_radix(&format!("{}{}", &m[1], &m[2]), 16) && EPOCH.contains(&ms) { rows.push(row("Created", format!("{} ({})", local(at(ms)?), relative(ms - now)))) }
        return Some(Inspection { kind: "uuid", title: "UUID".into(), badge: muted(format!("v{}", &m[3])), rows, decoded: None, copy: ("Copy without dashes", compact) });
    }
    // The first ten characters of a ULID are its time in milliseconds.
    if !re!(r"^[0-7][0-9A-HJKMNP-TV-Z]{25}$").is_match(s) || !s.bytes().any(|b| b.is_ascii_digit()) || !s.bytes().any(|b| b.is_ascii_uppercase()) { return None }
    let ms = s.bytes().take(10).try_fold(0i64, |n, b| Some(n * 32 + b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".iter().position(|x| *x == b)? as i64))?;
    if !EPOCH.contains(&ms) { return None }
    let t = at(ms)?;
    Some(Inspection { kind: "uuid", title: "ULID".into(), badge: muted(relative(ms - now)), rows: vec![row("Created", local(t)), row("UTC", iso(t)), row("Unix (ms)", ms.to_string())], decoded: None, copy: ("Copy ISO date", iso(t)) })
}

fn email(s: &str) -> Option<Inspection> {
    if s.len() > 254 || s.contains('\n') { return None }
    let mut x = unquote(s);
    let mailto = x.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:"));
    if mailto { x = x[7..].split('?').next()?.trim() }
    let mut name = None;
    if let Some(m) = re!(r"^([^<>]{1,80})\s*<([^<>\s@]+@[^<>\s@]+\.[^<>\s@]+)>$").captures(x) { (name, x) = (Some(unquote(m.get(1)?.as_str())), m.get(2)?.as_str().trim()) }
    if !re!(r"^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+$").is_match(x) { return None }
    let (user, domain) = x.rsplit_once('@')?;
    let domain = domain.to_lowercase();
    let (mailbox, tag) = match user.find('+') { Some(n) if n > 0 => (&user[..n], Some(&user[n + 1..]).filter(|t| !t.is_empty())), _ => (user, None) };
    let mut rows = vec![];
    if let Some(n) = name { rows.push(row("Name", n)) }
    rows.push(row("Mailbox", mailbox));
    if let Some(t) = tag { rows.push(row("Label", format!("+{t}"))) }
    rows.push(row("Domain", &*domain));
    let copy = if tag.is_some() { ("Copy clean address", format!("{mailbox}@{domain}")) } else if name.is_some() || mailto { ("Copy clean address", x.into()) } else { ("Copy domain", domain.clone()) };
    Some(Inspection { kind: "email", title: "Email".into(), badge: muted(domain), rows, decoded: None, copy })
}

fn pairs(list: &[(String, String)]) -> Vec<(String, String)> { list.iter().take(10).map(|(k, v)| row(k, if v.is_empty() { "(empty)" } else { v })).collect() }
fn as_json(list: &[(String, String)]) -> String { pretty(&Value::Object(list.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect())) }
fn link(s: &str) -> Option<Inspection> {
    if s.contains('\n') { return None }
    let mut x = unquote(s);
    if let Some(m) = re!(r"(?i)^\[[^\]]{1,120}\]\((https?://[^\s)]+)\)$").captures(x) { x = m.get(1)?.as_str() }
    else if let Some(y) = x.strip_prefix('<').and_then(|y| y.strip_suffix('>')) { x = y.trim() }
    if x.contains(' ') { return None }
    let known = re!(r"(?i)^(?:https?|wss?|ftps?|postgres(?:ql)?|mysql|rediss?|mongodb(?:\+srv)?)://").is_match(x);
    let www = re!(r"(?i)^www\.[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:[/:?#].*)?$").is_match(x);
    if known || www {
        let full = if www { format!("https://{x}") } else { x.to_owned() };
        if let Ok(u) = Url::parse(&full) {
            let list: Vec<(String, String)> = u.query_pairs().into_owned().collect();
            if !list.is_empty() {
                let title = format!("URL with {} parameter{}", list.len(), if list.len() == 1 { "" } else { "s" });
                let spy = |k: &str| re!(r"(?i)^(?:utm_.*|fbclid|gclid|dclid|msclkid|igshid|mc_cid|mc_eid|_hsenc|_hsmi|yclid|si)$").is_match(k);
                let kept: Vec<_> = list.iter().filter(|(k, _)| !spy(k)).collect();
                let spies = list.len() - kept.len();
                let (badge, copy) = if spies > 0 {
                    let mut clean = u.clone();
                    if kept.is_empty() { clean.set_query(None) } else { clean.query_pairs_mut().clear().extend_pairs(kept); }
                    (Some((format!("{spies} tracking"), Tone::Warn)), ("Copy clean URL", clean.to_string()))
                } else { (None, ("Copy decoded URL", unescape(&full).unwrap_or(full))) };
                return Some(Inspection { kind: "url_params", title, badge, rows: pairs(&list), decoded: None, copy });
            }
            let host = u.host_str().unwrap_or_default().to_owned();
            let mut rows = vec![row("Host", &*host)];
            if let Some(p) = u.port() { rows.push(row("Port", p.to_string())) }
            if !u.username().is_empty() { rows.push(row("User", unescape(u.username()).unwrap_or_else(|| u.username().into()))) }
            if !matches!(u.path(), "" | "/") { rows.push(row("Path", unescape(u.path()).unwrap_or_else(|| u.path().into()))) }
            if let Some(f) = u.fragment().filter(|f| !f.is_empty()) { rows.push(row("Fragment", format!("#{f}"))) }
            let copied = u.port().map_or(host.clone(), |p| format!("{host}:{p}"));
            return Some(Inspection { kind: "url_info", title: "URL".into(), badge: muted(u.scheme().to_uppercase()), rows, decoded: None, copy: ("Copy host", copied) });
        }
    }
    if re!(r"^\??[A-Za-z0-9_.~%-]+=[^&\s]*(?:&[A-Za-z0-9_.~%-]+=[^&\s]*)+$").is_match(x) {
        let list: Vec<(String, String)> = url::form_urlencoded::parse(x.trim_start_matches('?').as_bytes()).into_owned().collect();
        return Some(Inspection { kind: "url_params", title: format!("Query with {} parameters", list.len()), badge: None, rows: pairs(&list), decoded: None, copy: ("Copy as JSON", as_json(&list)) });
    }
    if re!(r"%[0-9a-fA-F]{2}").find_iter(x).count() < 2 { return None }
    let y = unescape(x).filter(|y| y != x && !y.trim().is_empty())?;
    Some(Inspection { kind: "url_encoded", title: "URL encoded".into(), badge: None, rows: vec![], decoded: Some(y.clone()), copy: ("Copy decoded", y) })
}

fn cron(s: &str) -> Option<Inspection> {
    if s.contains('\n') || s.len() > 80 { return None }
    let s = unquote(s);
    let make = |what: String, rest: (String, String), badge: &str| Inspection { kind: "cron", title: "Cron schedule".into(), badge: muted(badge), rows: vec![row("Runs", &*what), rest], decoded: None, copy: ("Copy description", what) };
    let low = s.to_lowercase();
    let preset = match &*low { "@yearly" | "@annually" => "Once a year (Jan 1 at 00:00)", "@monthly" => "Once a month (1st at 00:00)", "@weekly" => "Once a week (Sunday at 00:00)", "@daily" | "@midnight" => "Daily at 00:00", "@hourly" => "Hourly at :00", _ => "" };
    if !preset.is_empty() { return Some(make(preset.into(), row("Expression", low.clone()), "preset")) }
    let all: Vec<&str> = s.split_whitespace().collect();
    // Plain numbers alone are not a schedule.
    if !matches!(all.len(), 5 | 6) || !s.contains(['*', '/', ',', '-']) { return None }
    let number = |f: &str| re!(r"^(\*|\d+(-\d+)?(,\d+(-\d+)?)*)(/\d+)?$").is_match(f);
    let named = |f: &str| re!(r"(?i)^(\*|([0-9]{1,2}|[A-Z]{3})(-([0-9]{1,2}|[A-Z]{3}))?(,([0-9]{1,2}|[A-Z]{3})(-([0-9]{1,2}|[A-Z]{3}))?)*)(/\d+)?$").is_match(f);
    let (sec, five) = if all.len() == 6 { (Some(all[0]), &all[1..]) } else { (None, &all[..]) };
    let [min, hr, dom, mon, dow] = five else { return None };
    if !sec.is_none_or(number) || ![min, hr, dom].into_iter().all(|f| number(f)) || !named(mon) || !named(dow) { return None }
    let note = sec.filter(|x| *x != "0").map_or(String::new(), |x| format!(" (sec {x})"));
    let digits = |f: &str| f.bytes().all(|b| b.is_ascii_digit());
    let rest = [hr, dom, mon, dow].into_iter().all(|f| *f == "*");
    let fields = format!("{}min {min}, hour {hr}, day {dom}, month {mon}, weekday {dow}", sec.map_or(String::new(), |x| format!("sec {x}, ")));
    let what = if rest && *min == "*" { match sec.and_then(|x| x.strip_prefix("*/")) { Some(n) => format!("Every {n} seconds"), None => format!("Every minute{note}") } }
        else if rest && let Some(n) = min.strip_prefix("*/") { format!("Every {n} minutes{note}") }
        else if rest && digits(min) { format!("Hourly at :{min:0>2}{note}") }
        else if digits(min) && digits(hr) && *dom == "*" && *mon == "*" {
            let time = format!("{hr:0>2}:{min:0>2}{note}");
            match &*dow.to_uppercase() { "*" => format!("Daily at {time}"), "1-5" | "MON-FRI" => format!("Weekdays (Mon–Fri) at {time}"), "0,6" | "6,0" | "SAT,SUN" | "SUN,SAT" => format!("Weekends at {time}"), _ => format!("At {time} on weekday {dow}") }
        } else { fields.clone() };
    Some(make(what, row("Fields", fields), if sec.is_some() { "6-field" } else { "5-field" }))
}

fn cidr(s: &str) -> Option<Inspection> {
    let (ip, prefix) = unquote(s).split_once('/')?;
    if !re!(r"^(\d{1,3}\.){3}\d{1,3}$").is_match(ip) || !re!(r"^\d{1,2}$").is_match(prefix) { return None }
    let o: Vec<u32> = ip.split('.').filter_map(|x| x.parse().ok()).filter(|x| *x < 256).collect();
    let prefix: u32 = prefix.parse().ok().filter(|p| *p <= 32)?;
    if o.len() != 4 { return None }
    let show = |n: u32| std::net::Ipv4Addr::from(n).to_string();
    let mask = u32::MAX.checked_shl(32 - prefix).unwrap_or(0);
    let net = (o[0] << 24 | o[1] << 16 | o[2] << 8 | o[3]) & mask;
    let (last, total) = (net | !mask, 1u64 << (32 - prefix));
    let (count, a, b) = if prefix >= 31 { (total, net, last) } else { (total - 2, net + 1, last - 1) };
    let range = format!("{} – {}", show(a), show(b));
    Some(Inspection { kind: "cidr", title: "IPv4 subnet".into(), badge: muted(format!("{count} usable")), rows: vec![row("Network", format!("{}/{prefix}", show(net))), row("Netmask", show(mask)), row("Range", &*range), row("Broadcast", show(last))], decoded: None, copy: ("Copy range", range) })
}

fn curl(s: &str) -> Option<Inspection> {
    if s.len() > 16_000 || !re!(r"(?i)^curl(?:\.exe)?\s+").is_match(s) { return None }
    let s = re!(r"\\\r?\n\s*").replace_all(s, " ");
    let url = re!(r#"(?i)(?:^|\s)['"]?(https?://[^\s'"]+)['"]?"#).captures(&s)?[1].to_owned();
    let data = re!(r"(?:^|\s)(?:-d|--data(?:-raw|-binary|-urlencode)?|--json)\s+").is_match(&s);
    let method = re!(r#"(?i)(?:^|\s)(?:-X|--request)\s+['"]?([A-Z]+)['"]?"#).captures(&s).map(|m| m[1].to_uppercase()).unwrap_or(if data { "POST" } else { "GET" }.into());
    let headers = re!(r#"(?:^|\s)(?:-H|--header)\s+(?:'[^']*'|"[^"]*")"#).find_iter(&s).count();
    let mut rows = vec![row("Method", &*method), row("URL", &*url)];
    if headers > 0 { rows.push(row("Headers", headers.to_string())) }
    let body = re!(r#"(?:^|\s)(?:-d|--data(?:-raw|-binary)?|--json)\s+(?:'([^']*)'|"((?:\\.|[^"])*)")"#).captures(&s).and_then(|m| m.get(1).or(m.get(2))).map(|m| m.as_str().replace("\\\"", "\"").trim().to_owned()).filter(|x| !x.is_empty());
    let body = body.map(|x| serde_json::from_str::<Value>(&x).map(|v| pretty(&v)).unwrap_or_else(|_| x.chars().take(1200).collect()));
    if let Some(b) = &body { rows.push(row("Body", b.split_whitespace().collect::<Vec<_>>().join(" "))) }
    Some(Inspection { kind: "curl", title: "cURL command".into(), badge: Some((method, Tone::Ok)), rows, decoded: None, copy: ("Copy URL", url) })
}

fn json(s: &str) -> Option<Inspection> {
    let fence = re!(r"(?is)^```(?:jsonc?|javascript|js)?[ \t]*\r?\n(.+?)\r?\n```$").captures(s);
    let x = fence.as_ref().and_then(|m| m.get(1)).map_or(s, |m| m.as_str().trim());
    let wrapped = |x: &str| (x.starts_with('{') && x.ends_with('}')) || (x.starts_with('[') && x.ends_with(']'));
    let (v, escaped): (Value, bool) = if wrapped(x) { (serde_json::from_str(x).ok()?, false) }
        else if x.starts_with('"') && x.contains("\\\"") { let inner: String = serde_json::from_str(x).ok()?; if !wrapped(inner.trim()) { return None } (serde_json::from_str(inner.trim()).ok()?, true) }
        else { return None };
    let small = v.to_string();
    let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut rows = vec![];
    match &v {
        Value::Array(a) => rows.push(row("Structure", format!("Array, {}", count(a.len(), "item")))),
        Value::Object(o) => {
            rows.push(row("Structure", format!("Object, {}", count(o.len(), "key"))));
            if !o.is_empty() { rows.push(row("Keys", some(o.keys(), o.len()))) }
        }
        _ => return None,
    }
    rows.push(row("Minified", count(small.len(), "byte")));
    let copy = if escaped || fence.is_some() || !x.contains('\n') { ("Copy formatted", pretty(&v)) } else { ("Copy minified", small) };
    // One long line reads better laid out, so the formatted text counts as its decoded form.
    let decoded = (escaped || !x.contains('\n')).then(|| pretty(&v));
    Some(Inspection { kind: "json", title: if escaped { "Escaped JSON" } else { "JSON" }.into(), badge: Some(("Valid".into(), Tone::Ok)), rows, decoded, copy })
}
fn some<'a>(names: impl Iterator<Item = &'a String>, count: usize) -> String {
    let list = names.take(6).cloned().collect::<Vec<_>>().join(", ");
    if count > 6 { format!("{list} +{}", count - 6) } else { list }
}

fn env(s: &str) -> Option<Inspection> {
    if !s.contains('\n') || s.len() > 32_000 { return None }
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let list: Vec<(String, String)> = lines.iter().filter_map(|l| re!(r"^(?:export\s+)?([A-Z][A-Z0-9_]{1,63})\s*=\s*(.*)$").captures(l)).map(|m| (m[1].to_owned(), unquote(&m[2]).to_owned())).collect();
    if list.len() < 2 || (list.len() as f32) < lines.len() as f32 * 0.75 { return None }
    Some(Inspection { kind: "env", title: "Environment variables".into(), badge: muted(format!("{} variables", list.len())), rows: vec![row("Names", some(list.iter().map(|x| &x.0), list.len()))], decoded: None, copy: ("Copy as JSON", as_json(&list)) })
}

fn base64(s: &str) -> Option<Inspection> {
    if s.len() > 16_384 { return None }
    let (x, title) = if let Some(m) = re!(r"(?i)^(?:Authorization\s*:\s*)?Basic\s+([A-Za-z0-9+/_-]+=*)$").captures(s) { (m[1].to_owned(), "HTTP Basic sign-in") }
        else if let Some(m) = re!(r"(?i)^data:(?:text/[a-z0-9.+-]+|application/(?:json|xml|javascript))[^,]*;base64,([A-Za-z0-9+/=\r\n]+)$").captures(s) { (m[1].split_whitespace().collect(), "Data URI") }
        else if s.contains('\n') {
            let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            if lines.len() < 2 || lines.iter().any(|l| !re!(r"^[A-Za-z0-9+/]+={0,2}$").is_match(l)) { return None }
            (lines.concat(), "Base64")
        } else { (s.to_owned(), "Base64") };
    let least = if x.contains('=') || title != "Base64" { 12 } else { 16 };
    if !(least..=12_288).contains(&x.len()) || !re!(r"^[A-Za-z0-9+/_-]+={0,2}$").is_match(&x) { return None }
    // Hashes, UUIDs and lengths that no encoder produces.
    if re!(r"^[0-9a-fA-F]+$").is_match(&x) || re!(r"^[0-9a-fA-F-]{36}$").is_match(&x) || (x.len() % 4 != 0 && !x.contains(['=', '-', '_'])) { return None }
    let text = base64_text(&x).filter(|t| t.len() >= 5)?;
    // It has to read like text, or a random identifier would count.
    let count = text.chars().count();
    let good = text.chars().filter(|c| matches!(c, '\t' | '\n' | '\r') || (*c >= ' ' && *c != '\x7f')).count();
    if (good as f32) < count as f32 * 0.94 || !re!(r"[\s:={},\[\]<>/]").is_match(&text) || !re!(r"[A-Za-z0-9]{2,}").is_match(&text) { return None }
    let shown = match serde_json::from_str::<Value>(&text) { Ok(v @ (Value::Object(_) | Value::Array(_))) => pretty(&v), _ => text };
    Some(Inspection { kind: "base64", title: title.into(), badge: muted(format!("{count} characters")), rows: vec![], decoded: Some(shown.clone()), copy: ("Copy decoded", shown) })
}

fn escaped(s: &str) -> Option<Inspection> {
    if s.len() > 8192 { return None }
    let make = |title: &str, n: usize, text: String| Some(Inspection { kind: "escaped", title: title.into(), badge: muted(format!("{n} escapes")), rows: vec![], decoded: Some(text.clone()), copy: ("Copy decoded", text) });
    let unicode = re!(r"(?:\\u[0-9a-fA-F]{4})+");
    let n = re!(r"\\u[0-9a-fA-F]{4}").find_iter(s).count();
    if n >= 2 {
        // Whole runs at a time, so an emoji written as two halves comes out right.
        let text = unicode.replace_all(s, |m: &regex::Captures| { let units: Vec<u16> = m[0].split("\\u").skip(1).filter_map(|x| u16::from_str_radix(x, 16).ok()).collect(); String::from_utf16_lossy(&units) });
        return make("Unicode escapes", n, text.into_owned());
    }
    let entity = re!(r"(?i)&(?:#x([0-9a-f]{2,6})|#(\d{2,6})|(amp|lt|gt|quot|apos|nbsp));");
    let n = entity.find_iter(s).count();
    if n < 2 { return None }
    let text = entity.replace_all(s, |m: &regex::Captures| {
        let code = m.get(1).and_then(|x| u32::from_str_radix(x.as_str(), 16).ok()).or_else(|| m.get(2).and_then(|x| x.as_str().parse().ok()));
        match (code, m.get(3).map(|x| x.as_str().to_lowercase()).as_deref()) { (Some(c), _) => char::from_u32(c).map_or(m[0].to_owned(), String::from), (_, Some("amp")) => "&".into(), (_, Some("lt")) => "<".into(), (_, Some("gt")) => ">".into(), (_, Some("quot")) => "\"".into(), (_, Some("apos")) => "'".into(), _ => " ".into() }
    });
    make("HTML entities", n, text.into_owned())
}

pub fn inspect(text: &str, now: i64) -> Option<Inspection> {
    let s = text.trim();
    if s.is_empty() || s.len() > MAX_CHARS { return None }
    jwt(s, now).or_else(|| timestamp(s, now)).or_else(|| date(s, now)).or_else(|| color(s)).or_else(|| uuid(s, now)).or_else(|| email(s)).or_else(|| link(s))
        .or_else(|| cron(s)).or_else(|| cidr(s)).or_else(|| curl(s)).or_else(|| json(s)).or_else(|| env(s)).or_else(|| base64(s)).or_else(|| escaped(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The cases the original app's own tests check, at the same moment in time.
    fn now() -> i64 { Utc.with_ymd_and_hms(2026, 11, 21, 18, 0, 0).unwrap().timestamp_millis() }
    fn see(s: &str) -> Inspection { inspect(s, now()).unwrap_or_else(|| panic!("nothing found in {s}")) }
    fn b64(s: &str) -> String { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(s) }
    fn part(v: Value) -> String { b64(&v.to_string()).replace('+', "-").replace('/', "_").trim_end_matches('=').to_owned() }
    fn jwt(alg: &str, payload: Value) -> String { format!("{}.{}.sig1234567890", part(serde_json::json!({ "alg": alg, "typ": "JWT" })), part(payload)) }

    #[test]
    fn tokens() {
        let active = format!("Bearer {}", jwt("HS256", serde_json::json!({ "sub": "user_42", "iss": "carbon.local", "exp": now() / 1000 + 3600 })));
        let old = jwt("RS256", serde_json::json!({ "sub": "user_99", "exp": now() / 1000 - 600 }));
        let x = see(&active);
        assert_eq!((x.kind, x.badge.clone().unwrap().1), ("jwt", Tone::Ok));
        assert!(x.badge.unwrap().0.starts_with("Active") && x.decoded.unwrap().contains("\"sub\": \"user_42\""));
        let (text, tone) = see(&old).badge.unwrap();
        assert!(text.starts_with("Expired") && tone == Tone::Warn);
        assert_eq!(see(&format!("Authorization: {active}")).kind, "jwt");
        assert_eq!(see(&format!("user=alice\ntoken={old}")).kind, "jwt");
    }
    #[test]
    fn times() {
        let x = see("1700000000");
        assert_eq!((x.kind, &*x.title), ("timestamp", "Unix timestamp (s)"));
        assert!(x.badge.unwrap().0.ends_with("ago") && x.copy.1.starts_with("2023-11-14T22:13:20"));
        assert_eq!(see("1700000000123").copy.1, "2023-11-14T22:13:20.123Z");
        assert_eq!(see("1700000000123456").title, "Unix timestamp (µs)");
        assert_eq!(see("1700000000123456789").title, "Unix timestamp (ns)");
        for s in ["2026-11-21T18:00:00Z", "2026-11-21 18:00Z", "2026-11-21T19:30:00.5+01:30", "Sat, 21 Nov 2026 18:00:00 GMT"] { let x = see(s); assert_eq!((x.kind, x.copy.1), ("iso_date", (now() / 1000).to_string()), "{s}") }
        assert_eq!(see("2026-11-22").kind, "iso_date");
        assert_eq!(see("2026-11-22T10:00").kind, "iso_date");
    }
    #[test]
    fn links() {
        let x = see("https://api.example.com/v1/search?q=hello%20world&page=2&sort=desc");
        assert_eq!((x.kind, x.rows.len(), &*x.rows[0].1), ("url_params", 3, "hello world"));
        assert_eq!(see("hello%20world%2Fpath%3Fok%3D1").copy.1, "hello world/path?ok=1");
        let x = see("https://github.com/berkaygkc/yabbistir");
        assert_eq!((x.kind, &*x.copy.1), ("url_info", "github.com"));
        assert_eq!(see("https://www.youtube.com/watch?v=abc123&utm_source=chatgpt.com").copy, ("Copy clean URL", "https://www.youtube.com/watch?v=abc123".into()));
        assert_eq!(see("https://example.com/a?utm_source=x").copy.1, "https://example.com/a");
        assert_eq!(see("[Carbon](https://github.com/sanirudh17/Carbon)").kind, "url_info");
        assert_eq!(see("foo=1&bar=hello%20world").kind, "url_params");
        assert_eq!(see("postgres://me@db.example.com:5432/app").copy.1, "db.example.com:5432");
        assert!(inspect("100%zz and %q", now()).is_none());
    }
    #[test]
    fn colors_ids_and_addresses() {
        assert_eq!(see("#5B7CFA").copy.1, "rgb(91, 124, 250)");
        assert_eq!(see("rgb(91 124 250 / 80%)").badge.unwrap().0, "#5B7CFACC");
        assert_eq!(see("color: #5B7CFA;").kind, "color");
        assert_eq!(see("hsl(0, 100%, 50%)").copy.1, "#FF0000");
        assert_eq!(see("#fff").rows[2].1, "hsl(0, 0%, 100%)");
        assert_eq!(see("01934f5e-8a10-7abc-9123-456789abcdef").badge.unwrap().0, "v7");
        assert_eq!(see("{01934f5e-8a10-7abc-9123-456789abcdef}").kind, "uuid");
        assert_eq!(see("01ARZ3NDEKTSV4RRFFQ69G5FAV").title, "ULID");
        let x = see("Alice <alice+news@example.com>");
        assert_eq!((x.kind, &*x.copy.1), ("email", "alice@example.com"));
    }
    #[test]
    fn schedules_networks_and_commands() {
        assert_eq!(see("*/5 * * * *").copy.1, "Every 5 minutes");
        assert_eq!(see("0 */15 * * * MON-FRI").badge.unwrap().0, "6-field");
        assert_eq!(see("30 9 * * 1-5").copy.1, "Weekdays (Mon–Fri) at 09:30");
        assert_eq!(see("@daily").copy.1, "Daily at 00:00");
        assert_eq!(see("192.168.1.0/24").copy.1, "192.168.1.1 – 192.168.1.254");
        assert_eq!(see("0.0.0.0/0").rows[1].1, "0.0.0.0");
        assert_eq!(see("10.0.0.7/32").badge.unwrap().0, "1 usable");
        let x = see("curl -X POST https://api.example.com/v1/items -H \"Accept: application/json\" -d '{\"a\":1}'");
        assert_eq!((x.kind, &*x.badge.unwrap().0), ("curl", "POST"));
    }
    #[test]
    fn data_and_encodings() {
        let x = see("{\"name\":\"carbon\",\"items\":[1,2,3]}");
        assert_eq!((x.kind, x.copy.0), ("json", "Copy formatted"));
        assert_eq!(x.rows[1].1, "name, items", "keys keep their order");
        assert_eq!(see("```json\n{\"ok\":true}\n```").kind, "json");
        assert_eq!(see("\"{\\\"nested\\\":1}\"").title, "Escaped JSON");
        let x = see("PORT=3000\nNODE_ENV=production\nAPI_HOST=localhost");
        assert_eq!((x.kind, serde_json::from_str::<Value>(&x.copy.1).unwrap()["PORT"].as_str()), ("env", Some("3000")));
        let x = see(&b64("{\"hello\":\"carbon\",\"ok\":true}"));
        assert_eq!((x.kind, serde_json::from_str::<Value>(&x.copy.1).unwrap()), ("base64", serde_json::json!({ "hello": "carbon", "ok": true })));
        let x = see(&format!("Basic {}", b64("admin:s3cr3t")));
        assert_eq!((&*x.title, &*x.copy.1), ("HTTP Basic sign-in", "admin:s3cr3t"));
        assert_eq!(see("\\u0048\\u0065\\u006c\\u006c\\u006f").copy.1, "Hello");
        assert_eq!(see("\\ud83d\\ude00").copy.1, "😀");
        assert_eq!(see("&lt;div&gt;Hi &amp; bye&lt;/div&gt;").copy.1, "<div>Hi & bye</div>");
    }
    #[test]
    fn ordinary_text_is_left_alone() {
        for s in ["Please do so", "deadbeefcafe0123456789abcdef0123", "42", "Meet at 10, or 12?", "é", "naïve café, 50% off", "a.b.c"] { assert_eq!(inspect(s, now()), None, "{s}") }
    }
}
