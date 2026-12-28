//! One state shared by every window of the app.
use carbon_engine::inspect::Inspection;
use crate::library::Library;
use crate::model::{At, Clip, Kind, Pane, Row, Snip, Tab};
use crate::pics::Pics;
use crate::query::{Query, near};
use crate::sheets::{CollectionDraft, SnippetDraft};
use crate::theme::{Look, Theme};
use rune::Tx;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
pub enum Sheet { #[default] None, Snippet(SnippetDraft), Collection(CollectionDraft), Read(crate::reader::ReadDraft), Rename(crate::features::RenameDraft), Remind(crate::remind::RemindDraft), Table(crate::grid::TableDraft) }
impl Sheet {
    pub fn new_snippet() -> Sheet { Sheet::Snippet(SnippetDraft::default()) }
    pub fn new_collection() -> Sheet { Sheet::Collection(CollectionDraft::default()) }
}

pub struct Carbon {
    pub look: Look,
    pub pics: Pics,
    pub clips: Vec<Clip>,
    pub snips: Vec<Snip>,
    pub overlay: Pane,
    pub lib: Library,
    pub sheet: Sheet,
    /// The window the sheet is open in.
    pub sheet_at: At,
    /// The window in front, where a message shows.
    pub at: At,
    pub page: Page,
    pub show_snippets: bool,
    /// The app's own mark.
    pub badge: Option<rune::Image>,
    /// Draws the design's desktop behind the window, for comparing pictures. Never set by users.
    pub stage: bool,
    /// The row under the pointer in a small menu, and which menu.
    pub hot: Option<(&'static str, usize)>,
    pub wall: Option<rune::Image>,
    /// `None` in pictures and tests: the windows then show whatever the lists hold.
    pub engine: Option<crate::live::Engine>,
    pub collections: Vec<carbon_engine::db::Collection>,
    /// The collections each clip is in, for `in:` in a search.
    pub homes: crate::query::Homes,
    /// The page each clip was copied from, where a browser said so.
    pub pages: std::collections::HashMap<String, String>,
    /// How many quick copies in a row were joined into a clip.
    pub merged: std::collections::HashMap<String, usize>,
    /// When clips come back, and whether that was said.
    pub reminders: std::collections::HashMap<String, (chrono::NaiveDateTime, bool)>,
    /// The tables found in pictures. `None`: it has none.
    pub tables: std::collections::HashMap<String, Option<carbon_engine::table::Table>>,
    /// The clip last looked at and where it was pasted.
    pub trail: RefCell<Option<(String, Option<String>)>>,
    /// When somebody last didn't want a session.
    pub no_session: Option<chrono::NaiveDateTime>,
    pub tray_session: bool,
    vocab: RefCell<crate::query::Vocabulary>,
    /// What was deleted lately, latest last. Each can still be brought back.
    pub undo: Vec<carbon_engine::db::Deleted>,
    /// Whether the message on show offers that.
    pub note_undo: bool,
    /// A clip being typed out into another app.
    pub typing: Option<crate::features::Progress>,
    pub prefs: crate::prefs::Prefs,
    /// Wallpapers for the little pictures in the settings, dark then light.
    pub walls: [Option<rune::Image>; 2],
    /// Values a snippet is waiting for.
    pub asking: Option<crate::ask::Asking>,
    /// Whether capture is paused, for the library's reminder.
    pub paused: bool,
    /// Counts openings of the overlay, so each one plays its entrance.
    pub opens: u64,
    pub binds: Vec<rune::ShortcutId>,
    pub tray: Option<rune::Tray>,
    pub queued: Vec<String>,
    /// The queued clips themselves, for the paste stack.
    pub stack: Vec<Clip>,
    /// A secret shown on purpose, until something else is selected.
    pub revealed: Option<(String, String)>,
    /// Clip whose picture is being read.
    pub reading: Option<String>,
    /// A row of the paste stack being dragged: where it was, and how far it has come.
    pub lifted: Option<(usize, f32)>,
    /// What the last clip looked at turned out to be, so a frame never works it out twice.
    insight: std::cell::RefCell<Option<(String, usize, i64, Option<std::rc::Rc<Inspection>>)>>,
    /// Whether the panel that explains a clip is open, in every window.
    pub inspect: Option<String>, pub inspect_copied: bool,
    /// Asking whether Carbon may watch for typed keywords.
    pub consent: bool,
    /// Clip waiting for the collection being made.
    pub collect: Option<String>,
    /// Whether the overlay is on screen.
    pub shown: bool,
    /// How long the overlay and the library have been open.
    pub opened: [crate::live::Opened; 2],
    /// A short message over the pills, with a number so an old timer can't clear a new message.
    pub note: Option<(String, u64)>,
    pub notes: u64,
    pub trim_gen: u64,
    pub eviction_gens: (u64, u64),
    /// The day the lists were read on: "Today" and "Yesterday" are worked out then.
    pub day: chrono::NaiveDate,
    rev: u64,
    found: [RefCell<Option<(FoundKey, Rc<Found>)>>; 2],
}
/// Which window a design picture shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page { #[default] Overlay, Library, Settings }
type FoundKey = (String, Option<Kind>, Option<String>, bool, u64, usize, usize, Tab, chrono::NaiveDate);
const CLOSE: &str = "Close matches";
/// A row of the filter list.
#[derive(Clone, PartialEq)]
pub enum Pick { All, Starred, Kind(Kind), Only(String) }
/// What the search leaves, by index, and the list rows with their group titles.
#[derive(Default)]
pub struct Found { pub clips: Vec<usize>, pub snips: Vec<usize>, pub clip_rows: Vec<Row>, pub snip_rows: Vec<Row>,
    /// The words to mark in them, and where the filters are in what was typed.
    pub marks: String, pub filters: Vec<std::ops::Range<usize>> }
/// With fewer results than this, those with a typo in between count too.
const FEW: usize = 8;

impl Carbon {
    pub fn new() -> Carbon {
        Carbon { hot: None, inspect: None, inspect_copied: false, opened: Default::default(), look: Look::default(), pics: Pics::default(), clips: vec![], snips: vec![], overlay: Pane::new(crate::overlay::SPLIT), lib: Library::default(), sheet: Sheet::None, sheet_at: At::Overlay, at: At::Overlay, page: Page::Overlay, show_snippets: true, badge: None, stage: false, wall: None, engine: None, collections: vec![], homes: Default::default(), pages: Default::default(), merged: Default::default(), reminders: Default::default(), tables: Default::default(), trail: Default::default(), no_session: None, tray_session: false, vocab: Default::default(), undo: vec![], note_undo: false, typing: None, prefs: Default::default(), walls: [None, None], asking: None, paused: false, opens: 0, binds: vec![], tray: None, queued: vec![], stack: vec![], revealed: None, reading: None, lifted: None, insight: Default::default(), consent: false, collect: None, shown: false, note: None, notes: 0, trim_gen: 0, eviction_gens: (0, 0), day: chrono::NaiveDate::default(), rev: 0, found: Default::default() }
    }
    /// The text on show in a window's preview, ready to be changed. A clip that changed elsewhere
    /// starts again from its new text.
    pub fn body(&self, at: At, c: &Clip) -> std::cell::Ref<'_, rune::TextEdit> {
        let slot = &self.pane(at).body;
        if !slot.borrow().as_ref().is_some_and(|b| b.id == c.id && b.was == c.body) {
            let mut text = rune::TextEdit::new(&c.body);
            text.focused = false;
            *slot.borrow_mut() = Some(crate::model::Body { id: c.id.clone(), was: c.body.clone(), text });
        }
        std::cell::Ref::map(slot.borrow(), |b| &b.as_ref().expect("filled above").text)
    }
    /// Saves what was changed in the preview. Runs whenever the text is left, so nothing typed is lost.
    pub fn keep_text(&mut self, at: At) -> bool {
        let p = self.pane_mut(at);
        p.writing = false;
        let Some(b) = p.body.get_mut() else { return false };
        b.text.focused = false;
        if b.text.text == b.was { return false }
        let (id, text) = (b.id.clone(), b.text.text.clone());
        if text.trim().is_empty() {
            b.text = rune::TextEdit::new(&b.was);
            b.text.focused = false;
            self.tell("A clip can’t be empty, so this one stays as it was".into());
            return false;
        }
        b.was = text.clone();
        let now = self.selected_clip(at).map(|c| c.id.clone());
        for c in self.clips.iter_mut().chain(&mut self.lib.clips).chain(self.lib.all.iter_mut().flatten()).filter(|c| c.id == id) { c.body = text.clone() }
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.update_entry_text(&id, &text)) { self.tell(why); return false }
        self.reload();
        if let Some(id) = now { self.select_clip(at, &id) }
        true
    }
    /// Brings the first found word into view in the preview.
    pub fn show_match(&self, at: At, tx: &mut Tx) {
        let p = self.pane(at);
        if p.query.text.trim().is_empty() || p.tab != Tab::Clips { return }
        if let Some(c) = self.selected_clip(at) { tx.scroll_center_unless_visible_in(crate::overlay::body_key(at, &c.id), "hit-0") }
    }
    /// Opens the pictures around the selected one, so moving on never waits.
    pub fn ahead(&self, at: At) {
        let sel = self.pane(at).sel;
        for n in [sel + 1, sel.wrapping_sub(1), sel + 2, sel + 3, sel.wrapping_sub(2)] { if let Some(c) = self.found_clip(at, n) { self.pics.ahead(c) } }
    }
    /// Closes whatever is open over a window's list.
    pub fn shut(&mut self, at: At) {
        let p = self.pane_mut(at);
        (p.menu, p.menu_page, p.picker, p.stack, p.help, p.help_held) = (None, crate::model::Menu::Actions, None, false, false, false);
        self.lifted = None;
    }
    /// Whether what is inside the selected clip is on show.
    pub fn inspecting(&self, at: At) -> bool { self.at == at && self.inspect.is_some() && self.selected_clip(at).is_some_and(|c| self.inspect.as_ref() == Some(&c.id)) }
    /// Turns on typing keywords, after saying what that means.
    pub fn agree(&mut self, tx: &mut Tx) {
        (self.consent, self.prefs.consent) = (false, false);
        self.change(|x| x.snippet_expansion_enabled = true, tx);
        tx.focus("query", false);
    }
    pub fn theme(&self) -> Theme {
        let mut k = crate::prefs::glassy(crate::prefs::theme(self.look, &self.prefs.set.accent_color), self.prefs.set.glass_strength);
        if let Some(a) = self.prefs.melt { k.win = k.win.alpha(a) }
        k
    }
    /// How large everything is drawn. The pictures for the design are always at its own size.
    pub fn size(&self) -> f32 { if self.stage { 1.0 } else { crate::live::scale_of(self.prefs.set.interface_size) } }
    /// Whether a picture's words can be read: the files for it are here and it is switched on.
    pub fn can_read(&self, c: &Clip) -> bool { c.kind == Kind::Image && self.prefs.reads && self.prefs.set.ocr_enabled }

    pub fn pane(&self, at: At) -> &Pane { match at { At::Overlay => &self.overlay, At::Library => &self.lib.pane } }
    pub fn pane_mut(&mut self, at: At) -> &mut Pane { match at { At::Overlay => &mut self.overlay, At::Library => &mut self.lib.pane } }
    /// The clips a window searches: recent ones, or everything in the library's open section.
    pub fn clips(&self, at: At) -> &[Clip] {
        match at {
            At::Overlay => &self.clips,
            At::Library => if self.lib.view == crate::library::View::History && self.lib.clips.is_empty() { self.lib.all.as_deref().unwrap_or(&[]) } else { &self.lib.clips },
        }
    }

    /// Search results, worked out again only when the search or the lists change.
    pub fn found(&self, at: At) -> Rc<Found> {
        let (p, clips) = (self.pane(at), self.clips(at));
        let today = self.now().date();
        let key = (p.query.text.clone(), p.filter, p.only.clone(), p.starred, self.rev, clips.len(), self.snips.len(), p.tab, today);
        let slot = &self.found[at as usize];
        if let Some((k, f)) = &*slot.borrow() && *k == key { return f.clone() }
        // Every word has to be there, in any order. Snippets have no type or app to filter by.
        let (ask, plain) = (Query::read(&p.query.text, today, true), Query::read(&p.query.text, today, false));
        let on = p.tab == Tab::Clips;
        let mut f = Found { marks: if on { ask.marks() } else { plain.marks() }, filters: if on { ask.filters.clone() } else { vec![] }, ..Default::default() };
        let shown = |c: &Clip| p.filter.is_none_or(|k| k == c.kind) && p.only.as_ref().is_none_or(|a| *a == c.app) && (!p.starred || c.favorite);
        for (n, c) in clips.iter().enumerate() {
            if !shown(c) || !ask.takes(c, &self.homes) { continue }
            if f.clips.last().is_none_or(|p| clips[*p].group != c.group) { f.clip_rows.push(Row::Head(c.group.clone(), f.clips.is_empty())) }
            f.clip_rows.push(Row::Item(f.clips.len()));
            f.clips.push(n);
        }
        if on && f.clips.len() < FEW {
            let left = clips.iter().enumerate().filter(|(_, c)| shown(c) && ask.passes(c, &self.homes)).map(|(n, c)| (n, &*c.id, &*c.hay));
            let (close, meant) = near(&mut self.vocab.borrow_mut(), &ask, left, !f.clips.is_empty());
            if !close.is_empty() { f.clip_rows.push(Row::Head(CLOSE.into(), f.clips.is_empty())) }
            for n in close { f.clip_rows.push(Row::Item(f.clips.len())); f.clips.push(n) }
            f.marks += &meant;
        }
        for (n, x) in self.snips.iter().enumerate() {
            if p.only.as_ref().is_some_and(|t| !x.tags.contains(t)) || !plain.takes_text(&x.hay) { continue }
            match f.snips.len() { 0 => f.snip_rows.push(Row::Head("Most used".into(), true)), 3 => f.snip_rows.push(Row::Head("Others".into(), false)), _ => {} }
            f.snip_rows.push(Row::Item(f.snips.len()));
            f.snips.push(n);
        }
        if !on && f.snips.len() < FEW {
            let left = self.snips.iter().enumerate().filter(|(_, x)| p.only.as_ref().is_none_or(|t| x.tags.contains(t)) && plain.spares(&x.hay)).map(|(n, x)| (n, &*x.id, &*x.hay));
            let (close, meant) = near(&mut self.vocab.borrow_mut(), &plain, left, !f.snips.is_empty());
            if !close.is_empty() { f.snip_rows.push(Row::Head(CLOSE.into(), f.snips.is_empty())) }
            for n in close { f.snip_rows.push(Row::Item(f.snips.len())); f.snips.push(n) }
            f.marks += &meant;
        }
        let f = Rc::new(f);
        *slot.borrow_mut() = Some((key, f.clone()));
        f
    }
    /// Call after changing the lists.
    pub fn refresh(&mut self) {
        self.rev += 1;
        for at in [At::Overlay, At::Library] { let n = self.count(at).saturating_sub(1); let p = self.pane_mut(at); p.sel = p.sel.min(n) }
    }
    pub fn found_clip(&self, at: At, n: usize) -> Option<&Clip> { self.found(at).clips.get(n).map(|n| &self.clips(at)[*n]) }
    pub fn found_snip(&self, at: At, n: usize) -> Option<&Snip> { self.found(at).snips.get(n).map(|n| &self.snips[*n]) }
    pub fn count(&self, at: At) -> usize { let f = self.found(at); match self.pane(at).tab { Tab::Clips => f.clips.len(), Tab::Snippets => f.snips.len() } }
    pub fn selected_clip(&self, at: At) -> Option<&Clip> { self.found_clip(at, self.pane(at).sel) }
    pub fn selected_snip(&self, at: At) -> Option<&Snip> { self.found_snip(at, self.pane(at).sel) }
    pub fn select_clip(&mut self, at: At, id: &str) {
        let f = self.found(at);
        if let Some(n) = f.clips.iter().position(|n| self.clips(at)[*n].id == id) { self.pane_mut(at).sel = n }
    }

    /// Structure found in a clip's text: a token, a date, a color, JSON…
    pub fn insight(&self, c: &Clip) -> Option<std::rc::Rc<Inspection>> {
        if c.secret || !(c.has_text || c.ocr.is_some() || c.qr.is_some()) { return None }
        let text = if c.has_text { &c.body } else { c.qr.as_ref().or(c.ocr.as_ref())? };
        // "3m ago" is worked out again every minute.
        let now = chrono::Utc::now().timestamp_millis();
        if let Some((id, len, minute, x)) = &*self.insight.borrow() && *id == c.id && *len == text.len() && *minute == now / 60_000 { return x.clone() }
        let x = carbon_engine::inspect::inspect(text, now).map(std::rc::Rc::new);
        *self.insight.borrow_mut() = Some((c.id.clone(), text.len(), now / 60_000, x.clone()));
        x
    }
    /// Clears a filter by app or tag.
    pub fn drop_only(&mut self, at: At) { let p = self.pane_mut(at); (p.only, p.sel) = (None, 0) }
    /// Shows only what came from one app.
    pub fn only_from(&mut self, at: At, app: &str, tx: &mut Tx) {
        let keep = self.selected_clip(at).filter(|c| c.app == app).map(|c| c.id.clone());
        let p = self.pane_mut(at);
        (p.only, p.sel, p.menu, p.picker) = (Some(app.to_owned()), 0, None, None);
        if let Some(id) = keep { self.select_clip(at, &id) }
        tx.focus("query", false);
    }
    pub fn picked(&self, at: At) -> usize { let n = self.pane(at).picked.len(); if n > 1 { n } else { 0 } }
    pub fn unpick(&mut self, at: At) { let p = self.pane_mut(at); (p.picked, p.confirm) = (vec![], false) }
    /// Adds one clip to the selection, or takes it out.
    pub fn pick_one(&mut self, at: At, n: usize) {
        let (Some(id), Some(now)) = (self.found_clip(at, n).map(|c| c.id.clone()), self.selected_clip(at).map(|c| c.id.clone())) else { return };
        let p = self.pane_mut(at);
        if p.picked.is_empty() { p.picked.push(now) }
        if let Some(i) = p.picked.iter().position(|x| *x == id) { p.picked.remove(i); } else { p.picked.push(id) }
        (p.sel, p.anchor, p.confirm) = (n, n, false);
    }
    pub fn pick_to(&mut self, at: At, n: usize) {
        let from = self.pane(at).anchor.min(self.count(at).saturating_sub(1));
        let ids = (from.min(n)..=from.max(n)).filter_map(|i| self.found_clip(at, i).map(|c| c.id.clone())).collect();
        let p = self.pane_mut(at);
        (p.picked, p.sel, p.confirm) = (ids, n, false);
    }
    pub fn pick_all(&mut self, at: At) {
        let ids = (0..self.count(at)).filter_map(|i| self.found_clip(at, i).map(|c| c.id.clone())).collect();
        self.pane_mut(at).picked = ids;
    }
    pub fn select(&mut self, at: At, n: usize) {
        // Saving can reload the list; the row pressed is the one that stays.
        let to = self.found_clip(at, n).map(|c| c.id.clone());
        let n = if self.pane(at).writing && self.keep_text(at) { to.and_then(|id| self.found(at).clips.iter().position(|i| self.clips(at)[*i].id == id)).unwrap_or(n) } else { n };
        self.unpick(at);
        (self.revealed, self.lib.zoom, self.inspect) = (None, None, None);
        let p = self.pane_mut(at);
        (p.sel, p.anchor, p.raw) = (n, n, false);
    }

    pub fn step(&mut self, at: At, by: isize, tx: &mut Tx) {
        let n = self.count(at);
        if n == 0 { return }
        let p = self.pane_mut(at);
        let to = (p.sel as isize + by).rem_euclid(n as isize) as usize;
        self.select(at, to);
        tx.scroll_into_view(format!("row-{to}"));
        self.show_match(at, tx);
    }
    pub fn search(&mut self, at: At, q: &str) {
        let p = self.pane_mut(at);
        p.query.replace_text(q);
        p.sel = 0;
    }
    pub fn show_tab(&mut self, at: At, tab: Tab) {
        self.keep_text(at);
        let p = self.pane_mut(at);
        if p.tab != tab { (p.only, p.picked) = (None, vec![]) }
        (p.tab, p.sel, p.menu, p.picker) = (tab, 0, None, None);
    }

    /// Rows of the filter list: everything, then each type, app or tag there is.
    pub fn choices(&self, at: At) -> Vec<(String, Pick)> {
        let p = self.pane(at);
        let seen = |all: &mut dyn Iterator<Item = &String>| { let mut v: Vec<String> = Vec::new(); for a in all { if !a.is_empty() && !v.contains(a) { v.push(a.clone()) } } v };
        match (at, p.tab) {
            (_, Tab::Snippets) => std::iter::once(("All tags".into(), Pick::All)).chain(seen(&mut self.snips.iter().flat_map(|x| &x.tags)).into_iter().map(|t| (t.clone(), Pick::Only(t)))).collect(),
            (At::Overlay, _) => [("All types".into(), Pick::All), ("Favorites".into(), Pick::Starred)].into_iter().chain(Kind::ALL.map(|k| (k.name().to_owned(), Pick::Kind(k)))).collect(),
            (At::Library, _) => {
                let mut apps: Vec<(String, Pick)> = seen(&mut self.clips(At::Library).iter().map(|c| &c.app)).into_iter().map(|a| (crate::overlay::app_name(&a), Pick::Only(a))).collect();
                apps.sort_by_key(|a| a.0.to_lowercase());
                std::iter::once(("All apps".into(), Pick::All)).chain(apps).collect()
            }
        }
    }
    pub fn pick(&mut self, at: At, pick: Pick) {
        let p = self.pane_mut(at);
        (p.picker, p.sel) = (None, 0);
        match pick {
            Pick::All => (p.filter, p.starred) = (None, false),
            Pick::Starred => (p.filter, p.starred) = (None, true),
            Pick::Kind(k) => (p.filter, p.starred) = (Some(k), false),
            Pick::Only(x) => p.only = Some(x),
        }
    }

    /// Typing goes to the sheet until it closes, then back to the search.
    pub fn open(&mut self, at: At, sheet: Sheet) {
        self.keep_text(at);
        let p = self.pane_mut(at);
        (p.menu, p.picker, p.stack, p.help, p.help_held, p.query.focused) = (None, None, false, false, false, false);
        (self.sheet, self.sheet_at) = (sheet, at);
    }
    pub fn close_sheet(&mut self, tx: &mut Tx) {
        self.keep_read();
        self.keep_table();
        self.sheet = Sheet::None;
        self.collect = None;
        tx.focus("query", false);
    }
    pub fn sheet_in(&self, at: At) -> Option<&Sheet> { (self.sheet_at == at && !matches!(self.sheet, Sheet::None)).then_some(&self.sheet) }
    /// Puts a window away so the app behind it gets the keyboard back.
    pub fn put_away(&mut self, at: At, tx: &mut Tx) { match at { At::Overlay => self.hide_overlay(tx), At::Library => self.hide_library(tx) } }
    /// Puts the overlay away. A half-written snippet stays open for next time.
    pub fn hide_overlay(&mut self, tx: &mut Tx) {
        self.shown = false;
        crate::live::set_shown(false);
        carbon_engine::paste::keep_watch(self.lib.shown);
        // Off the screen first; everything else can wait until it is gone.
        crate::live::hide_now();
        self.let_go();
        self.schedule_trim();
        self.keep_text(At::Overlay);
        let p = &mut self.overlay;
        (p.menu, p.picker, p.menu_page, p.stack, p.help, p.help_held, p.only, p.starred) = (None, None, crate::model::Menu::Actions, false, false, false, None, false);
        (self.revealed, self.note, self.lifted, self.note_undo) = (None, None, None, false);
        match &self.engine { Some(e) => e.window.hide(), None => tx.close_window() }
    }
    /// Cancels any pending idle picture trim when a window opens.
    pub fn cancel_trim(&mut self) { self.trim_gen = self.trim_gen.wrapping_add(1); }
    /// Previews let go while Carbon was idle come back once the window that opened is on the screen.
    pub fn bring_back(&self) {
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            window.update(|s: &mut Carbon, _: &mut Tx| if s.shown || s.lib.shown { s.pics.bring_back() });
        });
    }
    /// Drops decoded large previews (keeping the ones that can appear on frame 1 of the next open)
    /// once every window has stayed closed for 8 seconds.
    pub fn schedule_trim(&mut self) {
        if self.shown || self.lib.shown || self.prefs.shown { return }
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        self.trim_gen = self.trim_gen.wrapping_add(1);
        let mine = self.trim_gen;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(8));
            window.update(move |s: &mut Carbon, _: &mut Tx| {
                if s.trim_gen != mine || s.shown || s.lib.shown || s.prefs.shown { return }
                let mut keep: Vec<std::path::PathBuf> = s.clips.iter().filter(|c| c.kind == Kind::Image).filter_map(|c| c.file.clone()).take(2).collect();
                if let Some(f) = s.clips.iter().find(|c| c.kind == Kind::Image && c.favorite).and_then(|c| c.file.clone()) && !keep.contains(&f) { keep.push(f); }
                if s.sheet_in(At::Overlay).is_some() && let Some(f) = s.selected_clip(At::Overlay).and_then(|c| c.file.clone()) && !keep.contains(&f) { keep.push(f); }
                s.pics.trim_large(&keep);
            });
        });
    }
    /// Shows a short message for a moment.
    pub fn say(&mut self, words: String, _tx: &mut Tx) { self.tell(words) }
    pub fn tell(&mut self, words: String) { self.tell_for(words, 2600, false) }
    /// `undo`: the message has a way to take back what it says.
    pub fn tell_for(&mut self, words: String, ms: u64, undo: bool) {
        carbon_engine::paths::noted("note", &words);
        self.note_undo = undo;
        self.notes += 1;
        let n = self.notes;
        self.note = Some((words, n));
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            window.update(move |s, _| if s.note.as_ref().is_some_and(|x| x.1 == n) { (s.note, s.note_undo) = (None, false) });
        });
    }
    /// Keeps the widths of the lists and whether the sidebar shows, for next time.
    pub fn save_layout(&mut self) {
        if self.engine.is_none() { return }
        let v = serde_json::json!({ "overlay": self.overlay.split, "library": self.lib.pane.split, "sidebar": self.lib.side });
        if let Err(e) = std::fs::write(carbon_engine::paths::data().join("layout.json"), v.to_string()) { carbon_engine::paste::log_diag(&format!("[LAYOUT] {e}")) }
    }
    pub fn load_layout(&mut self) {
        let Some(v) = std::fs::read(carbon_engine::paths::data().join("layout.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return };
        if let Some(x) = v["overlay"].as_f64() { self.overlay.split = (x as f32).clamp(crate::overlay::SPLIT_MIN, crate::overlay::SPLIT_MAX) }
        if let Some(x) = v["library"].as_f64() { self.lib.pane.split = (x as f32).clamp(crate::library::LIST_MIN, crate::library::LIST_MAX) }
        if let Some(x) = v["sidebar"].as_bool() { self.lib.side = x }
    }
    pub fn now(&self) -> chrono::NaiveDateTime {
        if self.stage { return chrono::NaiveDate::from_ymd_opt(2026, 12, 23).and_then(|d| d.and_hms_opt(18, 52, 0)).unwrap_or_default() }
        chrono::Local::now().naive_local()
    }
    /// Text clips, latest first, for `{clipboard}`.
    pub fn recents(&self) -> Vec<String> {
        use crate::model::Kind::{Color, File, Image};
        self.clips.iter().filter(|c| !matches!(c.kind, Image | File | Color)).take(20).map(|c| c.body.clone()).collect()
    }
    /// The eyedropper: the sheet follows the color under the pointer until a click or Esc.
    pub fn pick_color(&mut self, tx: &mut Tx) {
        let Sheet::Collection(d) = &self.sheet else { return };
        let old = d.rgb();
        self.say("Click any color on screen, or press Esc".into(), tx);
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            let show = |c| { window.update(move |s: &mut Carbon, _: &mut Tx| if let Sheet::Collection(d) = &mut s.sheet { d.set(c) }); };
            crate::live::set_hold(true);
            let c = carbon_engine::system::pick_pixel(show);
            crate::live::set_hold(false);
            show(c.unwrap_or(old));
        });
    }
}
