//! Work sessions, the error in a log, the pieces of a list, and where a clip came from and went.
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::library::View;
use crate::live::plural;
use crate::model::{Action, At, Clip};
use crate::theme::Theme;
use crate::ui::{self, BODY, LABEL, fit, hrow, ic, t};
use carbon_engine::{queue, work::{self, Lens}};
use chrono::{Duration, NaiveDateTime};
use rune::{El, Tx};

/// What was found by looking into a clip's text, once, when its menu is first asked for.
#[derive(Clone, Debug, Default)]
pub struct Inside { pub error: Option<Lens>, pub pieces: Vec<String> }

impl Clip {
    pub fn inside(&self) -> &Inside {
        self.inside.get_or_init(|| if !self.has_text || self.secret { Inside::default() } else {
            let error = work::error_in(&self.body);
            // A log and code have lines too, but nobody pastes those one by one.
            let pieces = if error.is_some() || self.kind == crate::model::Kind::Code { vec![] } else { work::pieces(&self.body).unwrap_or_default() };
            Inside { error, pieces }
        })
    }
}

/// How many copies close together look like work on one thing, how close, and how long ago the last may be.
const BURST: usize = 8;
const APART: i64 = 5;
/// After so many minutes without a copy, going on with the last session is offered, for so many days.
const BREAK: i64 = 30;
const FRESH: i64 = 3;

/// The latest copies made close together, the newest first, if there are enough of them. `times` are newest first.
pub fn burst(times: &[NaiveDateTime], now: NaiveDateTime) -> usize {
    let mut last = now;
    let n = times.iter().take_while(|t| { let near = last - **t <= Duration::minutes(APART); last = **t; near }).count();
    if n >= BURST { n } else { 0 }
}

/// What the line at the bottom of the sidebar is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Line { Recording(String, String), Keep(Vec<String>), Continue(String, String) }

impl Carbon {
    pub fn session(&self) -> Option<&carbon_engine::db::Collection> { self.collections.iter().find(|c| c.recording && !c.is_locked) }
    pub fn session_line(&self) -> Option<Line> {
        if let Some(c) = self.session() { return Some(Line::Recording(c.id.clone(), c.name.clone())) }
        if !self.prefs.set.suggest_sessions { return None }
        let now = self.now();
        let recent: Vec<&Clip> = self.clips.iter().filter(|c| !c.secret && c.when.is_some()).collect();
        let times: Vec<_> = recent.iter().filter_map(|c| c.when).collect();
        let n = burst(&times, now);
        if n > 0 && self.no_session.is_none_or(|t| times[n - 1] > t) {
            // Those already kept somewhere need no other place.
            let loose: Vec<_> = recent[..n].iter().filter(|c| !self.homes.contains_key(&c.id)).map(|c| c.id.clone()).collect();
            if loose.len() >= BURST { return Some(Line::Keep(loose)) }
        }
        let quiet = times.first().is_none_or(|t| now - *t >= Duration::minutes(BREAK));
        let last = self.collections.iter().filter(|c| c.session && !c.is_locked).filter_map(|c| crate::live::when(&c.created_at).map(|t| (t, c))).max_by_key(|x| x.0)?;
        (quiet && now - last.0 <= Duration::days(FRESH) && self.no_session.is_none_or(|t| last.0 > t)).then(|| Line::Continue(last.1.id.clone(), last.1.name.clone()))
    }
    /// Starts a session, asking only for its name, or ends the one that is on.
    pub fn flip_session(&mut self, at: At, tx: &mut Tx) {
        if self.session().is_some() { return self.end_session(tx) }
        let mut d = crate::sheets::CollectionDraft::default();
        d.name = rune::TextEdit::new(&format!("{}", self.now().format("%-d %b, %-I:%M %p")));
        (d.name.anchor, d.name.focus, d.name.focused, d.session) = (0, d.name.text.len(), true, Some(vec![]));
        self.open(at, Sheet::Collection(d));
        tx.focus("collection-name", false);
    }
    pub fn end_session(&mut self, tx: &mut Tx) {
        let Some((name, n)) = self.session().map(|c| (c.name.clone(), c.item_count)) else { return };
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.record_into(None)) { return self.say(why, tx) }
        self.reload();
        self.say(format!("{name} has {}", plural(n, "clip")), tx);
    }
    pub fn record_into(&mut self, id: &str, tx: &mut Tx) {
        let Some(c) = self.collections.iter().find(|c| c.id == id) else { return };
        if c.is_locked { return self.say("Remove its passcode first".into(), tx) }
        let name = c.name.clone();
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.record_into(Some(id))) { return self.say(why, tx) }
        self.reload();
        self.say(format!("Every copy goes into {name}"), tx);
    }
    /// The latest copies become a session, which then goes on.
    fn keep_burst(&mut self, ids: Vec<String>, tx: &mut Tx) {
        self.flip_session(At::Library, tx);
        if let Sheet::Collection(d) = &mut self.sheet { d.session = Some(ids) }
    }
    pub fn split_up(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        let list = c.inside().pieces.clone();
        if list.is_empty() { return }
        queue::add_pieces(&list);
        self.reload();
        self.say(format!("{} wait in the paste stack", plural(list.len(), "piece")), tx);
    }
    /// Everything in a collection as one list in the order it was copied, each with its page.
    pub fn give_list(&mut self, id: &str, paste: bool, tx: &mut Tx) {
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        let mut rows = db.get_all_entries(None, None, false, Some(id)).unwrap_or_default();
        rows.reverse();
        let list = as_list(&rows, &self.pages);
        if list.is_empty() { return self.say("None of these clips has text".into(), tx) }
        if !paste { return self.copy(&list, tx) }
        self.put_away(At::Library, tx);
        if let Err(why) = carbon_engine::paste::paste_text_into_target(&list, None) { self.say(why, tx) }
    }
    pub fn open_page(&mut self, at: At, tx: &mut Tx) {
        let Some(link) = self.selected_clip(at).and_then(|c| Some((c.id.clone(), self.pages.get(&c.id)?.clone()))) else { return };
        // The place on the page, if it is known.
        let link = self.engine.as_ref().and_then(|e| e.db.spot(&link.0)).unwrap_or(link.1);
        if at == At::Overlay { self.hide_overlay(tx) }
        crate::live::open_url(&link);
    }
    /// Where a clip was pasted, in words: the last app and when, and how often in all.
    pub fn trail(&self, c: &Clip) -> Option<String> {
        let mut kept = self.trail.borrow_mut();
        if kept.as_ref().is_none_or(|k| k.0 != c.id) {
            let list = self.engine.as_ref().and_then(|e| e.db.pastes(&c.id).ok()).unwrap_or_default();
            *kept = Some((c.id.clone(), told(&list, self.now())));
        }
        kept.as_ref().and_then(|k| k.1.clone())
    }
}
/// "Slack, 2h ago" or "Slack, Notes and 2 more".
pub fn told(list: &[(String, String)], now: NaiveDateTime) -> Option<String> {
    let mut apps: Vec<String> = vec![];
    for (app, _) in list { let n = crate::overlay::app_name(app); if !apps.contains(&n) { apps.push(n) } }
    match apps.as_slice() {
        [] => None,
        [one] => Some(format!("{one}, {}", crate::live::when(&list[0].1).map_or_else(String::new, |t| crate::live::ago(t, now.date())))),
        [a, b] => Some(format!("{a} and {b}")),
        [a, b, more @ ..] => Some(format!("{a}, {b} and {} more", more.len())),
    }
}
/// A Markdown list, which reads well as plain text too. Secrets are left out.
pub fn as_list(rows: &[carbon_engine::db::ClipItem], pages: &std::collections::HashMap<String, String>) -> String {
    rows.iter().filter(|c| !c.is_sensitive).filter_map(|c| {
        let text = c.text_content.as_deref().filter(|x| !x.trim().is_empty() && c.content_type != "image").or(c.ocr_text.as_deref()).unwrap_or("").trim();
        let page = pages.get(&c.id).filter(|p| !text.contains(p.as_str()));
        let body = match (text, page) { ("", None) => return None, ("", Some(p)) => p.clone(), (x, None) => x.to_owned(), (x, Some(p)) => format!("{x}\n{p}") };
        Some(format!("- {}", body.lines().map(str::trim_end).collect::<Vec<_>>().join("\n  ")))
    }).collect::<Vec<_>>().join("\n")
}
/// "x.com" out of a page's address.
pub fn host(page: &str) -> &str { let x = page.split("://").nth(1).unwrap_or(page); let x = x.split(['/', '?', '#']).next().unwrap_or(x); x.strip_prefix("www.").unwrap_or(x) }

/// The rows of the menu that depend on what is in the clip.
pub fn rows(s: &Carbon, c: &Clip) -> Vec<(&'static rune::Icon, String, Action)> {
    let mut v = vec![];
    let x = c.inside();
    if x.error.is_some() { v.push((&i::SCISSOR, "Only the error".to_owned(), Action::PasteError)) }
    if !x.pieces.is_empty() { v.push((&i::LEFT_TO_RIGHT_LIST_DASH, format!("{} pieces, one by one", x.pieces.len()), Action::Split)) }
    // Until somebody looks, a picture may have one; after that it is known.
    if s.can_read(c) && !matches!(s.tables.get(&c.id), Some(None)) { v.push((&i::TABLE01, "Table".to_owned(), Action::Table)) }
    if c.kind == crate::model::Kind::Image && !c.paths.is_empty() { v.push((&i::COMPUTER_TERMINAL01, "Its path".to_owned(), Action::PastePath)) }
    if !c.secret && s.pages.contains_key(&c.id) && c.has_text { v.push((&i::QUOTE_UP, "With its link".to_owned(), Action::Quote)) }
    v
}

/// The line itself, over Settings in the sidebar.
pub fn line(s: &Carbon, k: &Theme) -> Option<El> {
    let row = |key: &'static str, art, name: String, ink| hrow().key(key).role("button").label(name.clone()).help(name.clone()).h(34.0).w_full().pl(9.0).pr(4.0).gap(10.0).radius(9.0).hover_fill(k.fill)
        .child(ic(art, fit(34.0, 15.0), ink)).child(t(name, BODY, k.text).grow(1.0).shrink().min_w(0.0).truncate());
    let word = |key: &'static str, name: &'static str| hrow().key(key).role("button").label(name).h(24.0).px(6.0).radius(6.0).justify_center().hover_fill(k.select).child(t(name, LABEL, k.accent));
    let shut = |e: El| e.child(hrow().key("session-no").role("button").label("Not now").help("Not now").size(22.0, 22.0).radius(6.0).justify_center().hover_fill(k.select).child(ic(&i::CANCEL01, fit(22.0, 10.0), k.text_3)).on_press(|s: &mut Carbon| s.no_session = Some(s.now())));
    Some(match s.session_line()? {
        Line::Recording(id, name) => row("session", &i::PLAY_LIST_ADD, name, k.accent).on_press(move |s: &mut Carbon, tx: &mut Tx| s.go(View::Collection(id.clone()), tx)).child(word("session-end", "End").on_press(|s: &mut Carbon, tx: &mut Tx| s.end_session(tx))),
        Line::Keep(ids) => shut(row("session-keep", &i::PLAY_LIST_ADD, format!("{} recent copies", ids.len()), k.text_2).child(word("session-yes", "Keep").on_press(move |s: &mut Carbon, tx: &mut Tx| s.keep_burst(ids.clone(), tx)))),
        Line::Continue(id, name) => shut(row("session-on", &i::PLAY_LIST_ADD, name, k.text_2).on_press({ let id = id.clone(); move |s: &mut Carbon, tx: &mut Tx| s.go(View::Collection(id.clone()), tx) }).child(word("session-yes", "Continue").on_press(move |s: &mut Carbon, tx: &mut Tx| { s.record_into(&id, tx); s.go(View::Collection(id.clone()), tx) }))),
    })
}
/// In the overlay: only a mark that copies are being kept, and where.
pub fn mark(s: &Carbon, k: &Theme) -> Option<El> {
    let name = &s.session()?.name;
    Some(hrow().key("session-mark").role("button").label(format!("Copies go into {name}")).help(format!("Copies go into {name}. Press to end")).size(26.0, 26.0).radius(7.0).justify_center().hover_fill(k.fill).child(ic(&i::PLAY_LIST_ADD, fit(26.0, 14.0), k.accent))
        .on_press(|s: &mut Carbon, tx: &mut Tx| s.end_session(tx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(m: i64) -> NaiveDateTime { chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap().and_hms_opt(12, 0, 0).unwrap() - Duration::minutes(m) }
    #[test]
    fn copies_close_together_are_a_burst() {
        let every = |n: i64, gap: i64| (0..n).map(|x| at(x * gap)).collect::<Vec<_>>();
        assert_eq!((burst(&every(10, 2), at(0)), burst(&every(7, 1), at(0)), burst(&every(20, 6), at(0))), (10, 0, 0));
        assert_eq!(burst(&every(10, 2), at(-6)), 0, "that was a while ago");
        let mut two = every(9, 1); two.extend((0..5).map(|x| at(60 + x)));
        assert_eq!(burst(&two, at(0)), 9);
        assert_eq!(burst(&[], at(0)), 0);
    }
    #[test]
    fn says_where_a_clip_went() {
        let p = |a: &[&str]| a.iter().map(|a| ((*a).to_owned(), "2026-12-25 10:00:00.000".to_owned())).collect::<Vec<_>>();
        assert_eq!(told(&[], at(0)), None);
        assert!(told(&p(&["slack.exe", "slack.exe"]), at(0)).unwrap().starts_with("Slack, "));
        assert_eq!(told(&p(&["slack.exe", "notepad.exe", "slack.exe"]), at(0)).unwrap().matches(" and ").count(), 1);
        assert!(told(&p(&["a.exe", "b.exe", "c.exe", "d.exe"]), at(0)).unwrap().ends_with("and 2 more"));
        assert_eq!((host("https://www.x.com/a?b"), host("https://a.b.com#c"), host("http://localhost:80/x")), ("x.com", "a.b.com", "localhost:80"));
    }
}
