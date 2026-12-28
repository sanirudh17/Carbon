//! A clip that comes back at a time: setting it, saying so through Windows, and what is answered there.
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::library::View;
use crate::model::{Action, At, Clip};
use crate::overlay::Item;
use crate::theme::Theme;
use crate::ui::{self, BODY, HEAD, fit, hrow, ic, sans, t};
use carbon_engine::{db::DbState, remind::{self, NAMES, Reminder}, toast::{self, Toast}};
use chrono::NaiveDateTime;
use rune::{AppHandle, El, Key, KeyEvent, TextEdit, Tx, col, el, text_input};

pub const SIZE: (f32, f32) = (380.0, 160.0);
pub struct RemindDraft { pub id: String, pub text: TextEdit }

/// "tomorrow at 10:00 AM" with a capital, for a line of its own.
fn capital(s: &str) -> String { let mut c = s.chars(); c.next().map_or_else(String::new, |x| x.to_uppercase().chain(c).collect()) }

impl Carbon {
    pub fn reminder(&self, c: &Clip) -> Option<(NaiveDateTime, bool)> { self.reminders.get(&c.id).copied().filter(|_| !c.secret) }
    /// Whether its time has come and nobody has dealt with it yet.
    pub fn is_due(&self, c: &Clip) -> bool { self.reminder(c).is_some_and(|r| r.1) }
    /// The line under a clip that says when it comes back.
    pub fn reminder_line(&self, c: &Clip) -> Option<String> {
        let (at, rang) = self.reminder(c)?;
        Some(if rang { remind::due(at, self.now()) } else { capital(&remind::say(at, self.now())) })
    }
    fn set_reminder(&mut self, id: &str, at: Option<NaiveDateTime>, tx: &mut Tx) -> bool {
        let Some(e) = &self.engine else {
            match at { Some(t) => self.reminders.insert(id.to_owned(), (t, false)), None => self.reminders.remove(id) };
            return true;
        };
        let done = e.db.set_reminder(id, at);
        self.reload();
        match done {
            Ok(true) => true,
            Ok(false) => { self.say("Carbon can’t remind you of this clip".into(), tx); false }
            Err(why) => { self.say(why, tx); false }
        }
    }
    /// Sets it and says when, and what could keep it from coming on time.
    fn remind(&mut self, id: &str, at: NaiveDateTime, tx: &mut Tx) {
        if !self.set_reminder(id, Some(at), tx) { return }
        let when = remind::say(at, self.now());
        if self.prefs.set.start_with_windows || self.stage { self.tell_for(format!("Comes back {when}"), 3200, false) }
        else { self.tell_for(format!("Comes back {when}, or when Carbon starts: Start with Windows is off"), 6500, false) }
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || if !toast::allowed() {
            window.update(move |s: &mut Carbon, _: &mut Tx| s.tell_for(format!("Set for {when}. Windows has notifications turned off for Carbon, so it is only marked in here"), 7000, false));
        });
    }
    /// What a row of the menu's "Remind me" page does.
    pub fn remind_by(&mut self, at: At, action: Action, tx: &mut Tx) {
        let Some(id) = self.selected_clip(at).filter(|c| !c.secret).map(|c| c.id.clone()) else { return };
        match action {
            Action::RemindAt(n) => if let Some((_, when)) = remind::choices(self.now()).into_iter().find(|c| c.0 == n as usize) { self.remind(&id, when, tx) },
            Action::RemindPick => {
                let mut text = TextEdit::new("");
                text.focused = true;
                self.open(at, Sheet::Remind(RemindDraft { id, text }));
                tx.focus("remind-when", false);
            }
            _ => { let was = self.selected_clip(at).is_some_and(|c| self.is_due(c)); if self.set_reminder(&id, None, tx) { self.say(if was { "Done" } else { "Reminder removed" }.into(), tx) } }
        }
    }
    fn remind_then(&mut self, tx: &mut Tx) {
        let Sheet::Remind(d) = &self.sheet else { return };
        let Some(when) = remind::read(&d.text.text, self.now()) else { return };
        let id = d.id.clone();
        self.close_sheet(tx);
        self.remind(&id, when, tx);
    }

    // ---- What was pressed on a notification ----

    pub fn answered(&mut self, words: &str, tx: &mut Tx) {
        let (what, id) = words.split_once(':').unwrap_or((words, ""));
        let now = self.now();
        match what {
            "hour" => { self.set_reminder(id, Some(now + chrono::Duration::hours(1)), tx); }
            "tomorrow" => { let at = remind::choices(now).into_iter().find(|c| c.0 == 2).map(|c| c.1); self.set_reminder(id, at, tx); }
            "open" => self.show_reminded(id, tx),
            _ => { self.show_library(tx); self.go(View::Reminders, tx) }
        }
    }
    /// Opens the library at the clip. Seen, it needs no more reminding; behind a passcode it hasn't been seen yet.
    fn show_reminded(&mut self, id: &str, tx: &mut Tx) {
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        self.show_library(tx);
        if let Some(home) = db.locked_home(id) { return self.go(View::Collection(home), tx) }
        db.settle_reminder(id);
        self.reload();
        self.go(View::History, tx);
        self.select_clip(At::Library, id);
        if self.selected_clip(At::Library).is_none_or(|c| c.id != id) { return self.say("This clip was deleted".into(), tx) }
        let sel = self.lib.pane.sel;
        self.lib.pane.anchor = sel;
        tx.scroll_center(format!("row-{sel}"));
    }
    /// Starts waiting for the reminders, those missed while Carbon was off first.
    pub fn await_reminders(&self) {
        let Some(e) = &self.engine else { return };
        let (db, window) = (e.db.clone(), e.window.clone());
        std::thread::spawn(move || {
            toast::clear();
            let from = db.clone();
            remind::start(db, move |came| {
                if let Some(x) = notice(&from, &came, chrono::Local::now().naive_local(), crate::live::HIDDEN.load(std::sync::atomic::Ordering::SeqCst)) {
                    let to = window.clone();
                    if let Err(why) = toast::show(&x, false, move |words| { to.update(move |s: &mut Carbon, tx: &mut Tx| s.answered(&words, tx)); }) { carbon_engine::paste::log_diag(&format!("[REMIND] {why}")) }
                }
                window.update(|s: &mut Carbon, _: &mut Tx| s.reload());
            });
        });
    }
}

/// What the notification for the reminders that have come says. A clip behind a passcode is only mentioned, and with
/// Carbon kept out of screen sharing so is every other.
pub fn notice(db: &DbState, came: &[Reminder], now: NaiveDateTime, hide: bool) -> Option<Toast> {
    let title = |id: &str| {
        let item = db.get_entry_by_id(id).ok().flatten().filter(|c| !c.is_sensitive)?;
        if db.is_locked_away(id) { return Some(("A clip in a locked collection".to_owned(), None)) }
        if hide { return Some(("A clip you wanted back".to_owned(), None)) }
        let c = crate::live::clip(&item, now.date());
        let name = c.title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect::<String>();
        Some((name, c.file.filter(|_| c.kind == crate::model::Kind::Image)))
    };
    let all: Vec<_> = came.iter().filter_map(|r| Some((r, title(&r.id)?))).collect();
    match all.as_slice() {
        [] => None,
        [(r, (name, picture))] => {
            let to = |what: &str| format!("{what}:{}", r.id);
            Some(Toast { tag: r.id.clone(), title: name.clone(), body: remind::due(r.at, now), picture: picture.clone(), press: to("open"), buttons: vec![("Open", to("open")), ("In an hour", to("hour")), ("Tomorrow", to("tomorrow"))] })
        }
        many => {
            let late = many.iter().any(|x| now - x.0.at >= chrono::Duration::minutes(2));
            let mut names: Vec<String> = many.iter().take(3).map(|x| x.1.0.chars().take(48).collect()).collect();
            if many.len() > 3 { names.push(format!("and {} more", many.len() - 3)) }
            Some(Toast { tag: "list".into(), title: format!("{} reminders{}", many.len(), if late { " while you were away" } else { "" }), body: names.join("\n"), picture: None, press: "list".into(), buttons: vec![("Open", "list".into())] })
        }
    }
}

/// The page of times in the menu.
pub fn items(s: &Carbon, c: &Clip) -> Vec<Item> {
    let now = s.now();
    let row = |icon, name: &str, hint: String, action| Item { icon, name: name.into(), keys: &[], action, first: false, hint };
    let mut v: Vec<Item> = remind::choices(now).into_iter().map(|(n, at)| row(&i::CLOCK01, NAMES[n], remind::clock(at), Action::RemindAt(n as u8))).collect();
    v.push(row(&i::PENCIL_EDIT02, "Another time", String::new(), Action::RemindPick));
    if let Some((_, rang)) = s.reminder(c) { v.push(Item { first: true, ..if rang { row(&i::TICK02, "Done", String::new(), Action::RemindNone) } else { row(&i::CANCEL01, "Remove the reminder", s.reminder_line(c).unwrap_or_default(), Action::RemindNone) } }) }
    v
}
/// The bell in a clip's row: quiet until its time has come.
pub fn bell(s: &Carbon, k: &Theme, c: &Clip, row: f32) -> Option<El> {
    let (_, rang) = s.reminder(c)?;
    Some(ic(&i::NOTIFICATION01, fit(row, 13.0), if rang { k.accent } else { k.text_3 }).key("bell").role("image").label(s.reminder_line(c).unwrap_or_default()).transition_motion(ui::enter(), ui::leave()))
}
/// The clips that come back, in the order they do, under what that is.
pub fn sorted(all: &[Clip], when: &std::collections::HashMap<String, (NaiveDateTime, bool)>, now: NaiveDateTime) -> Vec<Clip> {
    let mut v: Vec<(NaiveDateTime, bool, &Clip)> = all.iter().filter_map(|c| when.get(&c.id).map(|r| (r.0, r.1, c))).collect();
    v.sort_by_key(|x| (!x.1, x.0));
    v.into_iter().map(|(at, rang, c)| {
        let group = if rang { "Due" } else { match (at.date() - now.date()).num_days() { ..=0 => "Today", 1 => "Tomorrow", 2..=6 => "In the next days", _ => "Later" } };
        Clip { group: group.into(), ..c.clone() }
    }).collect()
}

pub fn key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    match e.key { Key::Escape => s.close_sheet(tx), Key::Enter => s.remind_then(tx), _ => return false }
    true
}
pub fn view(s: &Carbon, k: &Theme, d: &RemindDraft) -> El {
    let field = hrow().h(32.0).w_full().px(10.0).radius(8.0).fill(k.fill).border(1.0, k.edge)
        .child(text_input(&d.text, sans(13.0, 400.0, 20.0)).key("remind-when").label("When").single_line().w_full().color(k.text).placeholder("tomorrow 3pm", k.text_3).caret(k.accent, k.accent_wash)
            .on_edit(|s: &mut Carbon| match &mut s.sheet { Sheet::Remind(d) => &mut d.text, _ => unreachable!("the field is only on screen with its sheet") }).on_input_key(key));
    // What it was taken for, as it is typed.
    let (words, ink) = match (d.text.text.trim().is_empty(), remind::read(&d.text.text, s.now())) {
        (true, _) => ("Also in 20 min, friday 9am or 3 jan".to_owned(), k.text_3),
        (_, Some(at)) => (capital(&remind::say(at, s.now())), k.text),
        _ => ("Not a time Carbon knows yet".to_owned(), k.text_3),
    };
    el().w_full().h_full().child(col().pin(Some(16.0), Some(12.0), Some(16.0), None).gap(8.0).child(t("Remind me", HEAD, k.text)).child(field).child(t(words, BODY, ink).ml(2.0)))
        .child(crate::sheets::footer(k, "Remind me", &["↵"], |s, tx| s.remind_then(tx), |s, tx| s.close_sheet(tx)))
}
