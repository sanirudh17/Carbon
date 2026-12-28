//! The words in a picture: read, corrected, copied and kept, in a sheet over either window.
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::model::{At, Clip};
use crate::overlay::{PILL_S, PILL_T};
use crate::theme::Theme;
use crate::ui::{self, BODY, BODY_S, LABEL, hrow, ic, sans, t};
use rune::{Color, El, Key, KeyEvent, Pixels, SurfaceFit, TextEdit, Tx, col, el, text_input};

pub const SIZE: (f32, f32) = (620.0, 360.0);

pub struct ReadDraft {
    pub id: String,
    pub title: String,
    pub picture: Option<Pixels>,
    pub size: (f32, f32),
    pub text: TextEdit,
    pub was: String,
    pub busy: bool,
    /// Why there is nothing to show.
    pub why: Option<String>,
}
impl ReadDraft {
    pub fn new(c: &Clip, picture: Option<Pixels>) -> Self {
        let was = c.ocr.clone().unwrap_or_default();
        let (w, h) = c.size.unwrap_or((16, 10));
        let mut d = ReadDraft { id: c.id.clone(), title: c.title.clone(), picture, size: (w.max(1) as f32, h.max(1) as f32), text: TextEdit::new(""), was: String::new(), busy: false, why: None };
        d.set(&was);
        d
    }
    fn set(&mut self, text: &str) {
        self.text = TextEdit::new(text);
        self.text.focused = !text.is_empty();
        self.was = text.to_owned();
    }
}

impl Carbon {
    /// Opens the words of the selected picture, reading them first when nobody has.
    pub fn read_text(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        let (id, path, read) = (c.id.clone(), c.file.clone(), c.ocr.as_ref().is_some_and(|x| !x.trim().is_empty()));
        let d = ReadDraft::new(c, self.pics.large(c));
        self.open(at, Sheet::Read(d));
        if read { tx.focus("read-text", false); return }
        if let Some(path) = path { self.start_reading(id, path) }
    }
    /// Finds its words and its table at once. Words that are there already may have been corrected, so they stay.
    pub fn start_reading(&mut self, id: String, path: std::path::PathBuf) {
        // One picture at a time: the recogniser uses several cores as it is.
        let busy = self.reading.as_ref().is_some_and(|other| *other != id);
        let why = busy.then(|| "Another picture is being read. Try again in a moment.".to_owned());
        match &mut self.sheet { Sheet::Read(d) => (d.busy, d.why) = (!busy, why), Sheet::Table(d) => (d.busy, d.why) = (!busy, why), _ => {} }
        if busy { return }
        let Some(e) = &self.engine else { return };
        if self.reading.is_some() { return }
        let (db, window) = (e.db.clone(), e.window.clone());
        self.reading = Some(id.clone());
        let known = self.clips.iter().chain(self.clips(At::Library)).find(|c| c.id == id).and_then(|c| c.ocr.clone()).filter(|x| !x.trim().is_empty());
        std::thread::spawn(move || {
            let done = carbon_engine::ocr::recognize_file(&path).and_then(|x| {
                db.set_table(&id, x.table.as_ref(), false)?;
                if known.is_none() { db.update_ocr_text(&id, &x.text)? }
                Ok((known.unwrap_or(x.text), x.table))
            });
            window.update(move |s: &mut Carbon, tx: &mut Tx| {
                let (text, table) = match done { Ok((a, b)) => (Ok(a), Ok(b)), Err(why) => (Err(why.clone()), Err(why)) };
                s.have_table(&id, table);
                s.have_read(&id, text, tx);
            });
        });
    }
    pub fn have_read(&mut self, id: &str, done: Result<String, String>, tx: &mut Tx) {
        self.reading = None;
        if let Sheet::Read(d) = &mut self.sheet && d.id == id {
            d.busy = false;
            match &done { Ok(x) if x.trim().is_empty() => d.why = Some("There are no words in this picture.".into()), Ok(x) => { d.set(x); tx.focus("read-text", false) } Err(why) => d.why = Some(why.clone()) }
        }
        self.reload();
    }
    /// Keeps corrections. Runs whenever the sheet closes.
    pub fn keep_read(&mut self) -> bool {
        let Sheet::Read(d) = &mut self.sheet else { return false };
        if d.busy || d.text.text == d.was { return false }
        let (id, text) = (d.id.clone(), d.text.text.clone());
        d.was = text.clone();
        for c in self.clips.iter_mut().chain(&mut self.lib.clips).chain(self.lib.all.iter_mut().flatten()).filter(|c| c.id == id) { c.ocr = Some(text.clone()) }
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.update_ocr_text(&id, &text)) { self.tell(why); return false }
        self.reload();
        true
    }
    fn copy_read(&mut self, tx: &mut Tx) {
        let Sheet::Read(d) = &self.sheet else { return };
        let text = d.text.text.clone();
        if text.trim().is_empty() { return }
        self.close_sheet(tx);
        self.copy(&text, tx);
    }
    fn snippet_from_read(&mut self, tx: &mut Tx) {
        let Sheet::Read(d) = &self.sheet else { return };
        let (text, at) = (d.text.text.clone(), self.sheet_at);
        let name: String = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Text from a picture").chars().take(40).collect();
        self.keep_read();
        self.open(at, Sheet::Snippet(crate::sheets::SnippetDraft::from_clip(&name, &text, "")));
        tx.focus("snippet-keyword", false);
    }
}

pub fn key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = e.mods.cmd || e.mods.ctrl;
    match &e.key {
        Key::Escape => s.close_sheet(tx),
        Key::Enter if cmd => s.copy_read(tx),
        Key::Command('s' | 'S') => if s.keep_read() { s.tell("Saved".into()) },
        _ => return false,
    }
    true
}

/// A picture, with a band of light passing down it while it is read.
pub fn looked_at(s: &Carbon, k: &Theme, picture: Option<&Pixels>, (w, h): (f32, f32), busy: bool) -> El {
    let mut art = el().size(w, h).radius(9.0).fill(k.fill).box_shadow(ui::drop(16.0, 34.0, -12.0, k.shadow)).border(1.0, k.edge);
    if let Some(p) = picture { art = art.pixels_fit(p, SurfaceFit::Fill) }
    if !busy { return art }
    let band = el().absolute(0.0, 0.0).size(w, 56.0).linear_gradient(ui::DOWN, [(0.0, Color::WHITE.alpha(0.0)), (0.92, Color::WHITE.alpha(0.34)), (1.0, Color::WHITE.alpha(0.0))])
        .child(el().pin(Some(0.0), None, Some(0.0), Some(4.0)).h(1.5).fill(Color::WHITE.alpha(0.9)));
    art.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_rounded(9.0).child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(Color::BLACK.alpha(0.28)))
        .child(if s.prefs.set.reduce_motion || s.stage { band.absolute(0.0, h * 0.35) } else { band.looping(rune::LoopSpec::slide(1.7, [0.0, -56.0], [0.0, h])) }))
}

pub fn view(s: &Carbon, k: &Theme) -> El {
    let Sheet::Read(d) = &s.sheet else { return el() };
    const SIDE: f32 = 220.0;
    let (room_w, room_h) = (SIDE - 32.0, 236.0);
    let fit = (room_w / d.size.0).min(room_h / d.size.1);
    let (w, h) = ((d.size.0 * fit).round().max(24.0), (d.size.1 * fit).round().max(16.0));
    let art = looked_at(s, k, d.picture.as_ref(), (w, h), d.busy);
    let count = d.text.text.split_whitespace().count();
    let under = if d.busy { "Reading the words…".to_owned() } else { crate::live::plural(count, "word") };
    let side = col().pin(Some(7.0), Some(7.0), None, Some(7.0)).w(SIDE).radius(10.0).fill(k.panel).border(1.0, k.edge).items_center().justify_center().gap(18.0)
        .child(art).child(col().items_center().px(16.0).max_w(SIDE).child(t(d.title.clone(), BODY_S, k.text).truncate().max_w(SIDE - 32.0)).child(t(under, sans(12.0, 400.0, 20.0), k.text_2)));

    let body = match (&d.why, d.busy) {
        (Some(why), _) => col().key("read-why").w_full().grow(1.0).items_center().justify_center().gap(6.0).pb(40.0).child(ic(&i::SCAN_TEXT, 18.0, k.text_3)).child(t(why.clone(), BODY, k.text_2).wrap().align(rune::Align::Center).max_w(280.0)),
        (_, true) => {
            // Lines where the words will be.
            let line = |w: f32, n: usize| { let e = el().h(10.0).w_frac(w).radius(5.0).fill(k.select); if s.prefs.set.reduce_motion || s.stage { e } else { e.looping(rune::LoopSpec::opacity(1.5, n as f64 * 0.12, 0.35, 1.0)) } };
            col().key("read-wait").w_full().grow(1.0).pt(10.0).gap(16.0).children([0.92, 0.78, 0.86, 0.60, 0.88, 0.42].into_iter().enumerate().map(|(n, w)| line(w, n)))
        }
        _ => ui::scrolls(k, col().key("read-scroll").w_full().grow(1.0).min_h(0.0), text_input(&d.text, sans(13.0, 400.0, 22.0)).key("read-text").label("Text in the picture").w_full().color(k.text).caret(k.accent, k.accent_wash).return_inserts_newline(true)
                .text_highlights(ui::marks(k, &d.text.text, &s.found(s.sheet_at).marks))
                .on_edit(|s: &mut Carbon| match &mut s.sheet { Sheet::Read(d) => &mut d.text, _ => unreachable!("the field is only on screen with its sheet") }).on_input_key(|s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| key(s, e, tx))),
    };
    let ready = !d.busy && d.why.is_none();
    let head = hrow().h(28.0).w_full().mb(8.0).justify_between().child(t("Text", LABEL, k.text_3)).children(ready.then(|| hrow().key("read-snippet").role("button").label("Save as snippet").h(24.0).px(8.0).mr(-8.0).gap(6.0).radius(7.0).hover_fill(k.fill).child(ic(&i::FLASH, ui::fit(24.0, 12.0), k.text_2)).child(t("Save as snippet", LABEL, k.text_2)).on_press(|s: &mut Carbon, tx: &mut Tx| s.snippet_from_read(tx))));
    let right = col().pin(Some(SIDE + 25.0), Some(12.0), Some(18.0), Some(ui::FOOT)).child(head).child(body);
    let half = |id: &'static str, name: &'static str, style, ink, cap: El| hrow().key(id).role("button").label(name).h_full().gap(6.0).child(t(name, style, ink)).child(cap);
    let mut foot = ui::pill(k).pin(None, None, Some(ui::EDGE), Some(ui::EDGE)).pl(12.0).pr(6.4).gap(6.0).child(half("cancel", "Close", PILL_T, k.text_2, ui::key(k, "Esc", false)).on_press(|s: &mut Carbon, tx: &mut Tx| s.close_sheet(tx)));
    if ready {
        let changed = d.text.text != d.was;
        foot = foot.child(ui::vline(k)).child(half("read-save", "Save", PILL_T, if changed { k.text } else { k.text_3 }, ui::keys(k, &["Ctrl", "S"], false)).on_press(|s: &mut Carbon, _: &mut Tx| if s.keep_read() { s.tell("Saved".into()) }))
            .child(ui::vline(k)).child(half("read-copy", "Copy text", PILL_S, k.text, hrow().gap(3.2).child(ui::key(k, "Ctrl", false)).child(ui::key(k, "↵", true))).on_press(|s: &mut Carbon, tx: &mut Tx| s.copy_read(tx)));
    }
    el().w_full().h_full().child(side).child(right).child(foot)
}
