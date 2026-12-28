//! The table in a picture: read, checked against it, corrected in place, and pasted as cells or as Markdown.
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::live::plural;
use crate::model::{At, Clip};
use crate::overlay::{Maybe, PILL_S, PILL_T};
use crate::theme::Theme;
use crate::ui::{self, BODY, LABEL, hrow, ic, sans, t};
use carbon_engine::{paste, table::{self, Cells, Table}};
use rune::{El, Key, KeyEvent, Pixels, SurfaceFit, TextEdit, Tx, col, el, text_input};

pub const SIZE: (f32, f32) = (700.0, 420.0);
const HEAD: f32 = 46.0;
const ROW: f32 = 30.0;
/// The room the table has.
const ROOM: (f32, f32) = (SIZE.0 - 36.0, SIZE.1 - HEAD - ui::FOOT);

pub struct TableDraft {
    pub id: String,
    pub picture: Option<Pixels>,
    pub size: (f32, f32),
    pub cells: Cells,
    pub was: Cells,
    /// The cell being changed, and its text until it is left.
    pub on: Option<(usize, usize)>,
    pub text: TextEdit,
    pub busy: bool,
    pub why: Option<String>,
    /// Shows the picture instead, to compare.
    pub beside: bool,
}
impl TableDraft {
    pub fn new(c: &Clip, picture: Option<Pixels>, table: Option<&Table>) -> Self {
        let (w, h) = c.size.unwrap_or((16, 10));
        let cells = table.map(|t| t.cells.clone()).unwrap_or_default();
        TableDraft { id: c.id.clone(), picture, size: (w.max(1) as f32, h.max(1) as f32), was: cells.clone(), cells, on: None, text: TextEdit::new(""), busy: false, why: None, beside: false }
    }
    fn columns(&self) -> usize { self.cells.first().map_or(0, Vec::len) }
    fn ready(&self) -> bool { !self.busy && self.why.is_none() && !self.cells.is_empty() }
    /// Keeps what was typed into the open cell.
    fn leave(&mut self) { if let Some((r, c)) = self.on.take() && let Some(x) = self.cells.get_mut(r).and_then(|r| r.get_mut(c)) { *x = self.text.text.trim().to_owned() } }
    fn enter(&mut self, r: usize, c: usize, tx: &mut Tx) {
        self.leave();
        let Some(x) = self.cells.get(r).and_then(|x| x.get(c)) else { return };
        self.text = TextEdit::new(x);
        (self.text.anchor, self.text.focus, self.text.focused) = (0, x.len(), true);
        self.on = Some((r, c));
        tx.focus("cell", false);
        tx.scroll_into_view(format!("cell-{r}-{c}"));
    }
    /// The cell so many further on, row after row.
    fn step(&mut self, by: isize, tx: &mut Tx) {
        let (cols, all) = (self.columns(), self.columns() * self.cells.len());
        if all == 0 { return }
        let to = match self.on { Some((r, c)) => ((r * cols + c) as isize + by).rem_euclid(all as isize) as usize, None => 0 };
        self.enter(to / cols, to % cols, tx);
    }
}
fn draft(s: &mut Carbon) -> Option<&mut TableDraft> { if let Sheet::Table(d) = &mut s.sheet { Some(d) } else { None } }

/// What to do with the table.
#[derive(Clone, Copy, PartialEq)]
enum Give { Paste, Copy, Markdown }

impl Carbon {
    /// Opens the table of the selected picture, reading it first when nobody has.
    pub fn open_table(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        let (id, path, known) = (c.id.clone(), c.file.clone(), self.tables.get(&c.id).cloned());
        let mut d = TableDraft::new(c, self.pics.large(c), known.as_ref().and_then(|t| t.as_ref()));
        if known == Some(None) { d.why = Some(NONE.into()) }
        self.open(at, Sheet::Table(d));
        tx.blur();
        if known.is_none() && let Some(path) = path { self.start_reading(id, path) }
    }
    /// A picture was looked through for a table.
    pub fn have_table(&mut self, id: &str, done: Result<Option<Table>, String>) {
        if let Ok(t) = &done { self.tables.insert(id.to_owned(), t.clone()); }
        let Some(d) = draft(self).filter(|d| d.id == id) else { return };
        d.busy = false;
        match done { Ok(Some(t)) => { (d.was, d.cells) = (t.cells.clone(), t.cells) } Ok(None) => d.why = Some(NONE.into()), Err(why) => d.why = Some(why) }
    }
    /// Keeps corrections. Runs whenever the sheet closes.
    pub fn keep_table(&mut self) {
        let Some(d) = draft(self) else { return };
        d.leave();
        if !d.ready() || d.cells == d.was { return }
        d.was = d.cells.clone();
        let (id, table) = (d.id.clone(), Table { cells: d.cells.clone() });
        self.tables.insert(id.clone(), Some(table.clone()));
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.set_table(&id, Some(&table), true)) { self.tell(why) }
    }
    fn give_table(&mut self, how: Give, tx: &mut Tx) {
        let at = self.sheet_at;
        self.keep_table();
        let Some(d) = draft(self).filter(|d| d.ready()) else { return };
        let (id, cells) = (d.id.clone(), d.cells.clone());
        self.close_sheet(tx);
        let Some((db, set)) = self.engine.as_ref().map(|e| (e.db.clone(), e.settings.get())) else { return };
        let none = Default::default();
        let done = match how {
            Give::Markdown => { self.say("Copied as Markdown".into(), tx); paste::write_text_to_clipboard(&table::markdown(&cells)) }
            Give::Copy => { self.say("Copied the table".into(), tx); paste::write_clip_to_clipboard_only(&paste::table_item(&cells, "", "", false, &none), paste::PasteTransform::Original).map(|_| ()) }
            Give::Paste => {
                let (exe, class) = paste::target_kind().unwrap_or_default();
                let item = paste::table_item(&cells, &exe, &class, set.fit_paste, &set.paste_by_app);
                if let Some(target) = paste::peek_target_hwnd().filter(|t| paste::target_needs_elevation_fallback(*t)) {
                    let name = paste::describe_target(target).unwrap_or_else(|| "This app".into());
                    self.say(format!("{name} runs as administrator. Press Ctrl+V to paste."), tx);
                    paste::write_clip_to_clipboard_only(&item, paste::PasteTransform::Original).map(|_| ())
                } else {
                    self.put_away(at, tx);
                    if set.move_to_top_on_paste { db.bump_entry(&id).ok(); }
                    let sent = paste::paste_item(&item, paste::PasteTransform::Original, set.paste_deselect_after);
                    if sent.is_ok() && !exe.is_empty() { db.pasted_into(&id, &exe).ok(); }
                    sent
                }
            }
        };
        if let Err(why) = done { self.say(why, tx) }
        self.reload();
    }
}
const NONE: &str = "Carbon can’t make out a table in this picture.";

pub fn key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = e.mods.cmd || e.mods.ctrl;
    let Some(d) = draft(s) else { return false };
    let (on, cols) = (d.on, d.columns() as isize);
    match (&e.key, on) {
        (Key::Enter, _) if cmd => s.give_table(Give::Paste, tx),
        (Key::Tab, _) if d.ready() => { let back = e.mods.shift && on.is_some(); d.step(if back { -1 } else { 1 }, tx) }
        // The cell keeps what it said before.
        (Key::Escape, Some(_)) => { d.on = None; tx.blur() }
        (Key::Enter, Some((r, _))) => if r + 1 < d.cells.len() { d.step(cols, tx) } else { d.leave(); tx.blur() },
        (Key::Down, Some((r, _))) if r + 1 < d.cells.len() => d.step(cols, tx),
        (Key::Up, Some((r, _))) if r > 0 => d.step(-cols, tx),
        (_, Some(_)) => return false,
        (Key::Escape, None) => s.close_sheet(tx),
        (Key::Enter, None) => s.give_table(Give::Paste, tx),
        (Key::Command('c' | 'C'), None) => s.give_table(Give::Copy, tx),
        (Key::Up | Key::Down | Key::Left | Key::Right, None) if d.ready() => d.step(0, tx),
        _ => return false,
    }
    true
}

/// Whether a column holds numbers, which stand at the right as they do in spreadsheets.
fn numbers(cells: &Cells, c: usize) -> bool {
    let body: Vec<&str> = cells.iter().skip(1).filter_map(|r| r.get(c)).map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
    let number = |x: &&&str| x.chars().any(|c| c.is_ascii_digit()) && x.chars().all(|c| c.is_ascii_digit() || " .,%+-−()$€£¥₹".contains(c));
    !body.is_empty() && body.iter().filter(number).count() * 5 >= body.len() * 4
}
/// How wide the columns are: as wide as what is in them, and together at least as wide as the room.
fn widths(cells: &Cells, room: f32) -> Vec<f32> {
    let cols = cells.first().map_or(0, Vec::len);
    let mut v: Vec<f32> = (0..cols).map(|c| (cells.iter().filter_map(|r| r.get(c)).map(|x| x.chars().count()).max().unwrap_or(0) as f32 * 7.0 + 24.0).clamp(54.0, 260.0)).collect();
    let all: f32 = v.iter().sum();
    if all < room && cols > 0 { let more = (room - all) / cols as f32; v.iter_mut().for_each(|w| *w = (*w + more).floor()) }
    v
}

pub fn view(s: &Carbon, k: &Theme) -> El {
    let Sheet::Table(d) = &s.sheet else { return el() };
    let ready = d.ready();
    let quiet = |id: &'static str, name: &'static str| hrow().key(id).role("button").label(name).h(24.0).px(8.0).gap(6.0).radius(7.0).hover_fill(k.fill).child(ic(&i::COPY01, ui::fit(24.0, 12.0), k.text_2)).child(t(name, LABEL, k.text_2));
    let size = if ready { format!("{}, {}", plural(d.cells.len(), "row"), plural(d.columns(), "column")) } else { String::new() };
    let head = hrow().pin(Some(18.0), Some(10.0), Some(18.0), None).h(28.0).gap(8.0).child(ic(&i::TABLE01, 14.0, k.text_3)).child(t("Table", LABEL, k.text)).child(t(size, LABEL, k.text_3).grow(1.0))
        .maybe(ready.then_some(()), |e, _| e.child(quiet("table-markdown", "Copy as Markdown").on_press(|s: &mut Carbon, tx: &mut Tx| s.give_table(Give::Markdown, tx)))
            .child(ui::segments(k, "table-switch", &[("Table", None, !d.beside), ("Picture", None, d.beside)], |s, n, _| if let Some(d) = draft(s) { d.leave(); d.beside = n == 1 })));
    let place = || col().pin(Some(18.0), Some(HEAD), Some(18.0), Some(ui::FOOT));
    let body = if let Some(why) = &d.why {
        place().key("table-why").items_center().justify_center().gap(6.0).child(ic(&i::TABLE01, 18.0, k.text_3)).child(t(why.clone(), BODY, k.text_2).wrap().align(rune::Align::Center).max_w(320.0))
    } else if d.busy || d.beside {
        let f = (ROOM.0 / d.size.0).min((ROOM.1 - if d.busy { 30.0 } else { 0.0 }) / d.size.1).min(1.5);
        let (w, h) = ((d.size.0 * f).round().max(24.0), (d.size.1 * f).round().max(16.0));
        let art = crate::reader::looked_at(s, k, d.picture.as_ref(), (w, h), d.busy);
        place().key("table-picture").items_center().justify_center().gap(10.0).child(art).maybe(d.busy.then_some(()), |e, _| e.child(t("Looking for the table…", BODY, k.text_2)))
    } else {
        let wide = widths(&d.cells, ROOM.0 - 2.0);
        let right: Vec<bool> = (0..wide.len()).map(|c| numbers(&d.cells, c)).collect();
        let rows = d.cells.iter().enumerate().fold(col().w(wide.iter().sum()).shrink_by(0.0), |e, (r, cells)| {
            let last = r + 1 == d.cells.len();
            e.child(cells.iter().enumerate().fold(hrow().key(format!("table-row-{r}")).role("row").h(ROW), |e, (c, x)| {
                let side = if right[c] { rune::Align::End } else { rune::Align::Start };
                let style = sans(13.0, if r == 0 { 600.0 } else { 400.0 }, 20.0);
                let cell = hrow().key(format!("cell-{r}-{c}")).role("cell").label(if x.is_empty() { "Empty".to_owned() } else { x.clone() }).size(wide[c], ROW).px(10.0);
                let cell = if r == 0 { cell.fill(k.fill) } else { cell };
                let cell = if d.on == Some((r, c)) {
                    cell.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).border(1.5, k.accent).radius(3.0)).child(text_input(&d.text, style).key("cell").label("Cell").single_line().w_full().align(side).color(k.text).caret(k.accent, k.accent_wash)
                        .on_edit(|s: &mut Carbon| match &mut s.sheet { Sheet::Table(d) => &mut d.text, _ => unreachable!("the field is only on screen with its sheet") }).on_input_key(key))
                } else {
                    cell.cursor(rune::Cursor::Text).hover_fill(k.fill).child(t(x.clone(), style, k.text).w_full().align(side).truncate()).on_press(move |s: &mut Carbon, tx: &mut Tx| if let Some(d) = draft(s) { d.enter(r, c, tx) })
                };
                e.child(cell.maybe((c > 0).then_some(()), |e, _| e.child(el().pin(Some(0.0), Some(0.0), None, Some(0.0)).w(1.0).fill(k.line))).maybe((!last).then_some(()), |e, _| e.child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(k.line))))
            }))
        });
        // As tall as the table, up to the room there is.
        let tall = (d.cells.len() as f32 * ROW + 2.0).min(ROOM.1);
        place().key("table-page").child(ui::edged(k, el().w_full().h(tall).radius(10.0).fill(k.panel), false).child(el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0)).clip_rounded(9.0)
            .child(ui::scrolls(k, col().key("table").w_full().h_full(), ui::sideways(k, rune::row().key("table-wide").w_full(), rows)))))
    };
    let half = |id: &'static str, name: String, style, ink, cap: El| hrow().key(id).role("button").label(name.clone()).h_full().gap(6.0).child(t(name, style, ink).max_w(170.0).truncate()).child(cap);
    let mut foot = ui::pill(k).pin(None, None, Some(ui::EDGE), Some(ui::EDGE)).pl(12.0).pr(6.4).gap(6.0).child(half("cancel", "Close".into(), PILL_T, k.text_2, ui::key(k, "Esc", false)).on_press(|s: &mut Carbon, tx: &mut Tx| s.close_sheet(tx)));
    if ready {
        let paste = if s.overlay.target.is_empty() { "Paste".to_owned() } else { format!("Paste to {}", s.overlay.target) };
        foot = foot.child(ui::vline(k)).child(half("table-copy", "Copy".into(), PILL_T, k.text, ui::keys(k, &["Ctrl", "C"], false)).on_press(|s: &mut Carbon, tx: &mut Tx| s.give_table(Give::Copy, tx)))
            .child(ui::vline(k)).child(half("table-paste", paste, PILL_S, k.text, if d.on.is_some() { hrow().gap(3.2).child(ui::key(k, "Ctrl", false)).child(ui::key(k, "↵", true)) } else { ui::key(k, "↵", true) }).on_press(|s: &mut Carbon, tx: &mut Tx| s.give_table(Give::Paste, tx)));
    }
    el().w_full().h_full().child(head).child(body).child(foot)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cells(x: &[&[&str]]) -> Cells { x.iter().map(|r| r.iter().map(|c| (*c).to_owned()).collect()).collect() }
    #[test]
    fn numbers_stand_right_and_columns_fill_the_room() {
        let c = cells(&[&["Name", "Total", "Mixed"], &["Maya", "$1,204.50", "7"], &["Omar", "-3%", "seven"], &["Lena", "", "8"]]);
        assert_eq!([numbers(&c, 0), numbers(&c, 1), numbers(&c, 2)], [false, true, false]);
        let w = widths(&c, 600.0);
        assert!((597.0..=600.0).contains(&w.iter().sum::<f32>()) && w[1] > w[0], "{w:?}");
        let long = cells(&[&["x".repeat(400).as_str(), "b", "c", "d", "e", "f", "g", "h", "i"]]);
        assert!(widths(&long, 300.0).iter().sum::<f32>() > 600.0, "a wide one moves sideways");
        assert!(widths(&vec![], 300.0).is_empty());
    }
}
