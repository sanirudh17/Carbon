//! What is typed into a search: plain words, "phrases", !words to leave out, and filters like
//! `type:image` or `from:chrome`. Anything that isn't a filter Carbon knows is searched for as it is.
use crate::model::{Clip, Kind};
use crate::ui::fold;
use chrono::{Datelike, Days, NaiveDate};
use std::collections::HashMap;
use std::ops::Range;

/// The syntax card: what to type, and what it does. Everything here works; a test sees to that.
pub const HELP: &[(&str, &str)] = &[
    ("invoice may", "Both words, in any order"),
    ("\"exact words\"", "Just like this"),
    ("!draft", "Leave out a word"),
    ("type:image", "Only a type, or link,code"),
    ("from:chrome", "Copied from an app"),
    ("in:travel", "In a collection"),
    ("is:starred", "Only favorites"),
    ("today", "Or yesterday, date:week"),
    ("date:<7d", "From the last 7 days"),
    ("size:>1mb", "Larger than, or <"),
    ("re:\\d{4}", "Regular expression"),
    ("-type:link", "Leave out a filter"),
];
pub const HELP_SNIPPETS: &[(&str, &str)] = &[HELP[0], HELP[1], HELP[2]];

#[derive(Clone, Debug)]
enum What {
    Words(String),
    Kind(Vec<Kind>),
    From(Vec<String>),
    In(Vec<String>),
    Starred,
    /// First day and last day.
    Days(NaiveDate, NaiveDate),
    Over(u64),
    Under(u64),
    Pattern(regex::Regex),
}
#[derive(Clone, Debug, Default)]
pub struct Query {
    tests: Vec<(bool, What)>,
    /// Where the filters are in what was typed, to mark them.
    pub filters: Vec<Range<usize>>,
}

/// The parts of a query: where each is, whether it is turned around, its key and what follows.
struct Part<'a> { at: Range<usize>, not: bool, key: Option<&'a str>, value: &'a str, quoted: bool }
fn parts(text: &str) -> Vec<Part<'_>> {
    let (mut out, mut i) = (vec![], 0);
    while let Some(c) = text[i..].chars().next() {
        if c.is_whitespace() { i += c.len_utf8(); continue }
        let from = i;
        // "!=" and a lone "!" are things to look for.
        let next = text[i + c.len_utf8()..].chars().next();
        let bang = c == '!' && next.is_some_and(|n| n.is_alphanumeric() || n == '"');
        let mut start = if bang { i + 1 } else { i };
        let end = |i: usize| text[i..].find(char::is_whitespace).map_or(text.len(), |n| i + n);
        let mut key = None;
        let body = if c == '-' { i + 1 } else { start };
        if let Some(n) = text[body..end(body)].find(':') && n > 0 && known(&text[body..body + n]) { key = Some(&text[body..body + n]); start = body + n + 1 }
        let quoted = text[start..].starts_with('"');
        let (value, stop) = if quoted {
            let inner = start + 1;
            text[inner..].find('"').map_or((&text[inner..], text.len()), |n| (&text[inner..inner + n], inner + n + 1))
        } else { (&text[start..end(start)], end(start)) };
        out.push(Part { at: from..stop, not: bang || (c == '-' && key.is_some()), key, value, quoted });
        i = stop;
    }
    out
}
fn known(key: &str) -> bool { matches!(&*key.to_ascii_lowercase(), "type" | "kind" | "from" | "app" | "in" | "is" | "date" | "size" | "re") }

fn kinds(value: &str) -> Option<Vec<Kind>> {
    let of = |v: &str| -> Vec<Kind> {
        let v = v.trim_end_matches('s');
        Kind::ALL.into_iter().filter(|k| !v.is_empty() && (k.name().to_lowercase().starts_with(v) || (*k == Kind::Color && "colour".starts_with(v)) || (*k == Kind::Image && ["picture", "photo", "screenshot"].iter().any(|n| n.starts_with(v) && v.len() > 2)) || (*k == Kind::Link && "url" == v))).collect()
    };
    let mut all = vec![];
    for v in value.split(',').filter(|v| !v.is_empty()) { let some = of(v); if some.is_empty() { return None } all.extend(some) }
    Some(all)
}
fn days(value: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let (first, last) = (NaiveDate::MIN, NaiveDate::MAX);
    let back = |n: u64| today.checked_sub_days(Days::new(n));
    Some(match value {
        "today" => (today, last),
        "yesterday" => (back(1)?, back(1)?),
        "week" => (back(6)?, last),
        "month" => (back(29)?, last),
        "year" => (back(364)?, last),
        _ => {
            let (sign, rest) = match value.as_bytes().first()? { b'<' => (-1, &value[1..]), b'>' => (1, &value[1..]), _ => (0, value) };
            if let Some(unit) = rest.chars().last().filter(|c| "dwmy".contains(*c)) && sign != 0 {
                let n: u64 = rest[..rest.len() - 1].parse().ok()?;
                let n = n.checked_mul(match unit { 'd' => 1, 'w' => 7, 'm' => 30, _ => 365 })?;
                // "<7d" is less than seven days ago, today among them.
                return Some(if sign < 0 { (back(n.saturating_sub(1)).unwrap_or(first), last) } else { (first, back(n).unwrap_or(first)) });
            }
            let mut bits = rest.split('-');
            let (y, m, d) = (bits.next()?, bits.next(), bits.next());
            if y.len() != 4 || bits.next().is_some() { return None }
            let y: i32 = y.parse().ok()?;
            let from = NaiveDate::from_ymd_opt(y, m.map_or(Some(1), |m| m.parse().ok())?, d.map_or(Some(1), |d| d.parse().ok())?)?;
            let to = match (m, d) {
                (_, Some(_)) => from,
                (Some(_), None) => if from.month() == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(y, from.month() + 1, 1)? }.pred_opt()?,
                _ => NaiveDate::from_ymd_opt(y, 12, 31)?,
            };
            match sign { 0 => (from, to), 1 => (to.succ_opt()?, last), _ => (first, from.pred_opt()?) }
        }
    })
}
/// `>1mb` or `<200kb`. Without a sign it isn't a filter, as in "size:12px".
fn size(value: &str) -> Option<What> {
    let over = match value.as_bytes().first()? { b'>' => true, b'<' => false, _ => return None };
    let v = value[1..].trim_start_matches('=');
    let split = v.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(v.len());
    let n: f64 = v[..split].parse().ok()?;
    let unit = match &v[split..] { "" | "b" => 1.0, "k" | "kb" => 1024.0, "m" | "mb" => 1048576.0, "g" | "gb" => 1073741824.0, _ => return None };
    let n = (n * unit) as u64;
    Some(if over { What::Over(n) } else { What::Under(n) })
}

impl Query {
    /// `filters` false reads only words, as snippets have no type or app.
    pub fn read(text: &str, today: NaiveDate, filters: bool) -> Query {
        let mut q = Query::default();
        for p in parts(text) {
            let value = fold(p.value);
            let list = || value.split(',').map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned).collect::<Vec<_>>();
            // Some(None): a filter that isn't finished, which leaves nothing out yet.
            let filter: Option<Option<What>> = if !filters { None } else { match p.key.map(|k| k.to_ascii_lowercase()).as_deref() {
                Some(_) if value.is_empty() => Some(None),
                Some("type" | "kind") => kinds(&value).map(|k| Some(What::Kind(k)).filter(|_| value != ",")),
                Some("from" | "app") => Some(Some(What::From(list())).filter(|_| !list().is_empty())),
                Some("in") => Some(Some(What::In(list())).filter(|_| !list().is_empty())),
                Some("is") => if value.len() < 2 { Some(None) } else { ["starred", "favorite", "favourite"].iter().any(|w| w.starts_with(&*value)).then_some(Some(What::Starred)) },
                Some("date") => match days(&value, today) {
                    Some((a, b)) => Some(Some(What::Days(a, b))),
                    // "date:yes" and "date:<7" on their way to something.
                    None => (["today", "yesterday", "week", "month", "year"].iter().any(|w| w.starts_with(&*value)) || value.chars().all(|c| c.is_ascii_digit() || "<>-".contains(c))).then_some(None),
                },
                Some("size") => size(&value).map(Some).or_else(|| (matches!(&*value, "<" | ">")).then_some(None)),
                Some("re") => Some(regex::RegexBuilder::new(p.value).case_insensitive(true).multi_line(true).size_limit(1 << 20).build().ok().map(What::Pattern)),
                None if !p.quoted && matches!(&*value, "today" | "yesterday") => days(&value, today).map(|(a, b)| Some(What::Days(a, b))),
                _ => None,
            } };
            match filter {
                Some(what) => { q.filters.push(p.at); if let Some(w) = what { q.tests.push((p.not, w)) } }
                None => {
                    // The whole of it, with what looked like a key.
                    let raw = if p.key.is_some() { fold(&text[p.at]) } else { value };
                    if !raw.trim().is_empty() { q.tests.push((p.not && p.key.is_none(), What::Words(raw))) }
                }
            }
        }
        q
    }
    pub fn is_empty(&self) -> bool { self.tests.is_empty() }
    fn words(&self) -> impl Iterator<Item = &str> { self.tests.iter().filter_map(|t| match t { (false, What::Words(w)) => Some(&**w), _ => None }) }
    /// The words to mark in what was found, each followed by a stop, so that a phrase stays one.
    pub fn marks(&self) -> String { self.words().map(|w| format!("{w}\u{1}")).collect() }
    /// Everything but the words that are looked for.
    pub fn passes(&self, c: &Clip, homes: &Homes) -> bool {
        self.tests.iter().all(|(not, what)| *not != match what {
            What::Words(_) if !not => return true,
            What::Words(w) => c.hay.contains(&**w),
            What::Kind(k) => k.contains(&c.kind),
            What::From(list) => { let (id, name) = (fold(&c.app), fold(&crate::overlay::app_name(&c.app))); !c.app.is_empty() && list.iter().any(|a| id.contains(&**a) || name.contains(&**a)) }
            What::In(list) => homes.get(&c.id).is_some_and(|h| list.iter().any(|a| h.iter().any(|h| h.contains(&**a)))),
            What::Starred => c.favorite,
            What::Days(a, b) => c.when.is_some_and(|t| t.date() >= *a && t.date() <= *b),
            What::Over(n) => c.bytes > *n,
            What::Under(n) => c.bytes < *n,
            What::Pattern(r) => r.is_match(&c.hay),
        })
    }
    pub fn takes(&self, c: &Clip, homes: &Homes) -> bool { self.words().all(|w| c.hay.contains(w)) && self.passes(c, homes) }
    /// Whether a text has none of the words to leave out.
    pub fn spares(&self, hay: &str) -> bool { self.tests.iter().all(|(not, w)| match w { What::Words(w) if *not => !hay.contains(&**w), _ => true }) }
    /// The same for a text without anything else known about it.
    pub fn takes_text(&self, hay: &str) -> bool { self.tests.iter().all(|(not, w)| match w { What::Words(w) => hay.contains(&**w) != *not, _ => true }) }
}

/// The collections each clip is in, folded.
pub type Homes = HashMap<String, Vec<String>>;

// ---- Close matches ----

/// How far into a clip close words are looked for.
const DEEP: usize = 6000;
/// The different words of everything searched, so each is compared only once however many clips have it.
#[derive(Default)]
pub struct Vocabulary { words: Vec<Box<str>>, ids: HashMap<Box<str>, u32>, seen: HashMap<String, (u64, std::rc::Rc<[u32]>)> }
impl Vocabulary {
    fn of(&mut self, id: &str, hay: &str) -> std::rc::Rc<[u32]> {
        use std::hash::{Hash, Hasher};
        let hay = &hay[..hay.floor_char_boundary(DEEP)];
        let mut h = std::hash::DefaultHasher::new();
        hay.hash(&mut h);
        let print = h.finish();
        if let Some((p, list)) = self.seen.get(id) && *p == print { return list.clone() }
        // What was deleted or changed long ago isn't worth keeping.
        if self.words.len() > 400_000 { *self = Vocabulary::default() }
        let mut list: Vec<u32> = hay.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && w.len() < 40).map(|w| match self.ids.get(w) {
            Some(n) => *n,
            None => { let n = self.words.len() as u32; self.words.push(w.into()); self.ids.insert(w.into(), n); n }
        }).collect();
        list.sort_unstable();
        list.dedup();
        let list: std::rc::Rc<[u32]> = list.into();
        self.seen.insert(id.to_owned(), (print, list.clone()));
        list
    }
}

/// How many typos a word may have: none in short ones and in numbers, where another letter is another word.
fn slack(word: &str, strict: bool) -> usize {
    let n = word.chars().count();
    if !word.chars().all(char::is_alphabetic) { return 0 }
    match n { 0..4 => 0, 4 => usize::from(!strict), 5..8 => 1, _ => 2 }
}
/// Letters missing, extra, wrong or swapped between a typed word and one that is there, or the start of
/// one, as the rest may not be typed yet. None beyond `most`.
fn typos(typed: &[char], there: &str, most: usize, rows: &mut [Vec<usize>; 3]) -> Option<usize> {
    let n = typed.len();
    let len = if there.is_ascii() { there.len() } else { there.chars().count() };
    if len + most < n || (n < 5 && len > n + most) { return None }
    // Short words are too alike to forgive the first letter too, unless the first two are swapped.
    if n < 6 { let mut c = there.chars(); let (a, b) = (c.next(), c.next()); if a != Some(typed[0]) && !(a == Some(typed[1]) && b == Some(typed[0])) { return None } }
    let [before, last, now] = rows;
    // Row by letters that are there, so a prefix is a row.
    last.clear(); last.extend(0..=n);
    let (mut best, mut prev) = (if n <= most { n } else { usize::MAX }, '\0');
    let mut end = n;
    for (j, c) in there.chars().enumerate().take(n + most) {
        now.clear(); now.push(j + 1);
        for i in 1..=n {
            let mut d = (last[i] + 1).min(now[i - 1] + 1).min(last[i - 1] + usize::from(typed[i - 1] != c));
            if i > 1 && j > 0 && typed[i - 1] == prev && typed[i - 2] == c { d = d.min(before[i - 2] + 1) }
            now.push(d);
        }
        best = best.min(now[n]);
        end = now[n];
        if now.iter().min().is_some_and(|m| *m > most) && last.iter().min().is_some_and(|m| *m > most) { return (best <= most && n >= 5).then_some(best) }
        std::mem::swap(before, last);
        std::mem::swap(last, now);
        prev = c;
    }
    let d = if n >= 5 { best } else { end };
    (d <= most && (n >= 5 || len <= n + most)).then_some(d)
}

/// What a text would match with a few typos forgiven, closest first, with the words that were meant.
/// `strict`: something was found already, so only clear cases count.
pub fn near<'a>(v: &mut Vocabulary, q: &Query, texts: impl Iterator<Item = (usize, &'a str, &'a str)>, strict: bool) -> (Vec<usize>, String) {
    let words: Vec<&str> = q.words().collect();
    let slacks: Vec<usize> = words.iter().map(|w| slack(w, strict)).collect();
    if slacks.iter().all(|s| *s == 0) { return Default::default() }
    let texts: Vec<_> = texts.map(|(n, id, hay)| (n, v.of(id, hay), hay)).collect();
    let mut rows = Default::default();
    // For every word typed, how far each known word is from it.
    let far: Vec<Vec<u8>> = words.iter().zip(&slacks).map(|(w, most)| {
        let typed: Vec<char> = w.chars().collect();
        if *most == 0 { return vec![] }
        v.words.iter().map(|x| typos(&typed, x, *most, &mut rows).map_or(u8::MAX, |d| d as u8)).collect()
    }).collect();
    let mut hits = vec![];
    for (n, list, hay) in &texts {
        let (mut sum, mut meant) = (0u32, vec![]);
        let all = words.iter().zip(&far).all(|(w, far)| {
            if hay.contains(w) { return true }
            let Some(id) = list.iter().filter(|_| !far.is_empty()).min_by_key(|id| far[**id as usize]) else { return false };
            let d = far[*id as usize];
            if d == u8::MAX { return false }
            sum += u32::from(d.max(1));
            meant.push(*id);
            true
        });
        if all && sum > 0 { hits.push((sum, *n, meant)) }
    }
    hits.sort_by_key(|h| (h.0, h.1));
    hits.truncate(50);
    let mut meant: Vec<u32> = vec![];
    for id in hits.iter().flat_map(|h| &h.2) { if !meant.contains(id) && meant.len() < 16 { meant.push(*id) } }
    (hits.into_iter().map(|h| h.1).collect(), meant.iter().map(|id| format!("{}\u{1}", v.words[*id as usize])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn day(s: &str) -> NaiveDate { s.parse().unwrap() }
    fn made(id: &str, kind: Kind, body: &str, app: &str, when: &str, bytes: u64) -> Clip {
        Clip { id: id.into(), kind, app: app.into(), when: Some(day(when).and_hms_opt(12, 0, 0).unwrap()), bytes, favorite: id == "a", ..Clip::plain(body) }
    }
    fn all() -> Vec<Clip> {
        vec![
            made("a", Kind::Text, "Invoice for May, a draft", "chrome.exe", "2026-12-25", 24),
            made("b", Kind::Link, "https://example.com/invoice", "msedge.exe", "2026-12-24", 27),
            made("c", Kind::Image, "Screenshot of the café 2024", "Code.exe", "2026-12-10", 3 << 20),
            made("d", Kind::Code, "let size:12px = a != b; type:string", "Code.exe", "2025-03-02", 35),
            made("e", Kind::Rich, "May the invoice wait until today", "slack.exe", "2026-11-30", 900),
        ]
    }
    fn hits(text: &str) -> String {
        let homes = Homes::from([("c".to_owned(), vec!["travel plans".to_owned()]), ("b".to_owned(), vec!["work".to_owned()])]);
        let q = Query::read(text, day("2026-12-25"), true);
        all().iter().filter(|c| q.takes(c, &homes)).map(|c| c.id.clone()).collect()
    }
    #[test]
    fn everything_the_card_promises() {
        for (typed, ids) in [
            ("", "abcde"), ("invoice may", "ae"), ("may invoice", "ae"), ("\"for may\"", "a"), ("\"may invoice\"", ""), ("invoice !draft", "be"), ("!invoice", "cd"), ("!\"for may\" invoice", "be"),
            ("type:image", "c"), ("type:im", "c"), ("type:images", "c"), ("type:link,code", "bd"), ("kind:rich", "e"), ("-type:link", "acde"), ("!type:link", "acde"), ("type:", "abcde"),
            ("from:chrome", "a"), ("from:visual", "cd"), ("from:edge,slack", "be"), ("-from:code invoice", "abe"),
            ("in:travel", "c"), ("in:\"travel plans\"", "c"), ("-in:work", "acde"), ("is:starred", "a"), ("-is:starred", "bcde"), ("is:fav", "a"),
            ("today", "a"), ("yesterday", "b"), ("\"today\"", "e"), ("date:today", "a"), ("date:week", "ab"), ("date:month", "abce"), ("date:<2d", "ab"), ("date:<1d", "a"), ("date:>30d", "d"), ("date:>1w", "cde"),
            ("date:2026-12-10", "c"), ("date:2026-12", "abc"), ("date:2025", "d"), ("date:>2026-12-10", "ab"), ("date:<2026-12", "de"), ("date:yes", "abcde"),
            ("size:>1mb", "c"), ("size:<30", "ab"), ("size:<1kb", "abde"), ("size:>", "abcde"),
            ("re:\\d{4}", "c"), ("re:^may", "e"), ("re:[", "abcde"), ("re:\"for may|café\"", "a"), ("cafe", "c"), ("CAFÉ", "c"),
            // Not filters, only words with a colon in them.
            ("size:12px", "d"), ("type:string", "d"), ("https://example", "b"), ("!=", "d"), ("foo:bar", ""), ("-draft", ""),
        ] { assert_eq!(hits(typed), ids, "{typed}") }
    }
    #[test]
    fn the_card_lists_only_what_works() {
        for (typed, _) in HELP {
            let q = Query::read(typed, day("2026-12-25"), true);
            assert_eq!(q.tests.len(), if *typed == "invoice may" { 2 } else { 1 }, "{typed}");
            assert_eq!(q.filters.is_empty(), !typed.contains(':') && *typed != "today", "{typed}");
        }
    }
    #[test]
    fn filters_are_known_by_their_place() {
        let q = Query::read("né type:image x -in:\"a b\"", day("2026-12-25"), true);
        assert_eq!(q.filters, [4..14, 17..26]);
        assert_eq!(q.marks(), "ne\u{1}x\u{1}");
        assert!(Query::read("type:image", day("2026-12-25"), false).filters.is_empty());
    }
    fn close(typed: &str, there: &str) -> Option<usize> { let t: Vec<char> = typed.chars().collect(); typos(&t, there, slack(typed, false), &mut Default::default()) }
    #[test]
    fn typos_are_forgiven() {
        for (typed, there, n) in [("invioce", "invoice", 1), ("invoce", "invoice", 1), ("invoicee", "invoice", 1), ("recieve", "receive", 1), ("reciev", "receiving", 1), ("clipbord", "clipboard", 1), ("clpiboard", "clipboard", 1), ("clipbaord", "clipboards", 1), ("tets", "test", 1), ("ehllo", "hello", 1), ("definately", "definitely", 1), ("accomodate", "accommodate", 1)] {
            if slack(typed, false) >= n { assert_eq!(close(typed, there), Some(n), "{typed} {there}") } else { assert_eq!(close(typed, there), None, "{typed} {there}") }
        }
        for (typed, there) in [("test", "rest"), ("cat", "car"), ("invoice", "voice"), ("2024", "2025"), ("house", "mouse"), ("table", "stable"), ("settings", "sentence")] { assert_eq!(close(typed, there), None, "{typed} {there}") }
    }
    #[test]
    fn close_ones_come_nearest_first_and_only_when_all_words_are_there() {
        let list = ["the invoice", "invoice for hotel", "a hotel", "invoke the hotel"];
        let mut v = Vocabulary::default();
        let mut go = |typed: &str| near(&mut v, &Query::read(typed, day("2026-12-25"), true), list.iter().enumerate().map(|(n, x)| (n, *x, *x)), false);
        assert_eq!(go("invioce hotel").0, [1]);
        assert_eq!(go("hotle").0, [1, 2, 3]);
        assert_eq!(go("hotle").1, "hotel\u{1}");
        assert!(go("hotel").0.is_empty(), "exact ones are found already");
        assert!(go("\"zebra crossing\"").0.is_empty());
    }
    /// A long history: many clips, many different words. Also a measurement, printed with --nocapture.
    #[test]
    fn close_matches_stay_quick() {
        let mut x = 7u64;
        let mut roll = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        let words: Vec<String> = (0..60_000).map(|_| (0..4 + roll(8)).map(|_| (b'a' + roll(26) as u8) as char).collect()).collect();
        let clips: Vec<(String, String)> = (0..6000).map(|n| (n.to_string(), (0..60).map(|_| words[roll(60_000) as usize].as_str()).collect::<Vec<_>>().join(" "))).collect();
        let mut v = Vocabulary::default();
        let mut go = |typed: &str| { let t = std::time::Instant::now(); let n = near(&mut v, &Query::read(typed, day("2026-12-25"), true), clips.iter().enumerate().map(|(n, c)| (n, &*c.0, &*c.1)), false).0.len(); (t.elapsed(), n) };
        let (first, _) = go("clipbaord");
        let (next, _) = go("clipbaordd settigns");
        println!("first {first:?}, then {next:?}");
        assert!(next.as_millis() < 900, "{next:?}");
    }
}
