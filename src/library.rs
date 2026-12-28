//! The library: every clip and snippet, 1240 by 740 to start, with the overlay's own layout at window size.
use crate::ui::Lifted;
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::model::{Action, At, Clip, Kind, Menu, Pane, Row, Snip, Tab};
use crate::overlay::{self, Maybe};
use crate::theme::Theme;
use crate::ui::{self, BODY, BODY_M, BODY_S, Behind, EDGE, FOOT, HEAD, LABEL, fit, hrow, ic, mono, sans, t};
use rune::{Color, Cx, El, Icon, Key, KeyEvent, ResizeEdge, SurfaceFit, TextEdit, Tx, WindowHandle, col, el, icon, text_input};
use std::collections::HashSet;

pub const W: f32 = 1240.0;
pub const H: f32 = 740.0;
pub const MIN: (f32, f32) = (1020.0, 560.0);
pub const SPLIT: f32 = 382.0;
const LEFT: f32 = 240.0;
const TOP: f32 = overlay::TOP;
const ROW: f32 = 36.0;
const NAV: f32 = 34.0;
pub const LIST_MIN: f32 = 300.0;
pub const LIST_MAX: f32 = 548.0;
const PREVIEW_MIN: f32 = 460.0;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum View { #[default] History, Favorites, Snippets, Reminders, Kind(Kind), Collection(String) }

/// What the locked page asks for.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Gate {
    #[default] Unlock,
    Recover,
    /// Asks for the passcode in use before it is changed, or removed.
    Prove { remove: bool },
    /// First passcode, a changed one, or a new one after the recovery code. `first` is what was typed
    /// before it is asked for again.
    Choose { recovery: Option<String>, change: bool, first: Option<String> },
    /// Shows the recovery code once.
    Code(String),
}

pub struct Library {
    pub pane: Pane,
    pub view: View,
    pub clips: Vec<Clip>,
    /// The whole history, which the sections are parts of. `None` until it is read again.
    pub all: Option<Vec<Clip>>,
    pub stats: Option<carbon_engine::db::DbStats>,
    pub window: Option<WindowHandle>,
    pub wake: std::sync::Arc<crate::live::Gate>,
    pub shown: bool,
    /// Size of the space the list and preview share, from the last frame's window.
    pub gate: Gate,
    pub pin: TextEdit,
    pub wrong: bool,
    /// Collections opened with their passcode since the library was last put away.
    pub unlocked: HashSet<String>,
    /// Whether the sidebar shows.
    pub side: bool,
    /// How a picture is enlarged. `None` shows it whole.
    pub zoom: Option<Zoom>,
    /// The middle of the view when a drag began.
    pub zoom_from: Option<[f32; 2]>,
    /// The picture and its frame as last drawn.
    pub shot: std::cell::Cell<Shot>,
    /// Collection a clip is being dragged over.
    pub over: Option<String>,
    /// The collection menu asks again before it deletes: with the clips, or without them.
    pub sure: bool,
    /// Collection whose menu is open, and where.
    pub col_menu: Option<(String, f32)>,
}
impl Default for Library {
    fn default() -> Self {
        let mut pin = TextEdit::new("");
        pin.focused = false;
        Library { pane: Pane::new(SPLIT), view: View::History, clips: vec![], all: None, stats: None, window: None, wake: std::sync::Arc::new(crate::live::Gate::new(false)), shown: false, gate: Gate::Unlock, pin, wrong: false, unlocked: HashSet::new(), side: true, zoom: None, zoom_from: None, shot: Default::default(), over: None, sure: false, col_menu: None }
    }
}

const A: At = At::Library;

/// A picture larger or smaller than its frame: points for each of its pixels, and which part of it
/// (0 to 1 both ways) is in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom { pub scale: f32, pub at: [f32; 2] }
/// The frame a picture is in, its own size, and the scale that shows all of it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Shot { pub room: [f32; 2], pub size: [f32; 2], pub fit: f32 }
impl Shot {
    /// The scales that can be reached.
    fn range(&self) -> (f32, f32) { (self.fit.min(1.0), (self.fit * 4.0).max(4.0)) }
    /// Left, top, width and height of the picture in its frame. An edge never comes away from the
    /// frame's edge while there is picture left to show.
    pub fn place(&self, zoom: Option<Zoom>) -> [f32; 4] {
        let z = zoom.unwrap_or(Zoom { scale: self.fit, at: [0.5; 2] });
        let one = |n: usize| {
            let (room, len) = (self.room[n], (self.size[n] * z.scale).round().max(1.0));
            (if len <= room { (room - len) / 2.0 } else { (room / 2.0 - z.at[n] * len).clamp(room - len, 0.0) }.round(), len)
        };
        let ((x, w), (y, h)) = (one(0), one(1));
        [x, y, w, h]
    }
    /// The part of the picture that is really in the middle.
    fn middle(&self, zoom: Option<Zoom>) -> [f32; 2] {
        let [x, y, w, h] = self.place(zoom);
        [(self.room[0] / 2.0 - x) / w, (self.room[1] / 2.0 - y) / h]
    }
    /// The picture at another scale, with the point under `p` staying where it is.
    pub fn zoomed(&self, from: Option<Zoom>, scale: f32, p: [f32; 2]) -> Option<Zoom> {
        let (low, high) = self.range();
        let scale = scale.clamp(low, high);
        if (scale / self.fit - 1.0).abs() < 0.01 { return None }
        let [x, y, w, h] = self.place(from);
        let on = [((p[0] - x) / w).clamp(0.0, 1.0), ((p[1] - y) / h).clamp(0.0, 1.0)];
        let mid = |n: usize| on[n] + (self.room[n] / 2.0 - p[n]) / (self.size[n] * scale).max(1.0);
        let z = Zoom { scale, at: [mid(0), mid(1)] };
        Some(Zoom { at: self.middle(Some(z)), ..z })
    }
}
/// Where the buttons stop on the way.
const STEPS: [f32; 11] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

impl Carbon {
    pub fn flip_side(&mut self) { self.lib.side = !self.lib.side; self.save_layout() }
    /// Shows a picture at full size from its middle, or whole again.
    pub fn flip_zoom(&mut self) { self.lib.zoom = if self.lib.zoom.is_some() { None } else { Some(Zoom { scale: 1.0, at: [0.5; 2] }) } }
    /// One step closer or further, about the middle of what is on show.
    pub fn zoom_step(&mut self, closer: bool) {
        let shot = self.lib.shot.get();
        if shot.fit <= 0.0 { return }
        let now = self.lib.zoom.map_or(shot.fit, |z| z.scale);
        // Showing all of it is a stop too.
        let mut stops = STEPS.to_vec();
        stops.push(shot.fit);
        stops.sort_by(f32::total_cmp);
        let next = if closer { stops.into_iter().find(|x| *x > now * 1.01) } else { stops.into_iter().rev().find(|x| *x < now * 0.99) };
        if let Some(to) = next { self.zoom_to(to, shot.room.map(|x| x / 2.0)) }
    }
    pub fn zoom_to(&mut self, scale: f32, p: [f32; 2]) { self.lib.zoom = self.lib.shot.get().zoomed(self.lib.zoom, scale, p) }
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (shot, Some(z)) = (self.lib.shot.get(), self.lib.zoom) else { return };
        let (at, [_, _, w, h]) = (shot.middle(Some(z)), shot.place(Some(z)));
        self.lib.zoom = Some(Zoom { at: shot.middle(Some(Zoom { at: [at[0] + dx / w, at[1] + dy / h], ..z })), ..z });
    }
    /// Deletes a collection, with its clips or without them. A locked one has to be opened first.
    fn drop_collection(&mut self, id: String, clips: bool, tx: &mut Tx) {
        if self.collections.iter().any(|c| c.id == id && c.is_locked) && !self.lib.unlocked.contains(&id) { return self.say("Unlock it first".into(), tx) }
        let r = self.engine.as_ref().map(|e| e.db.delete_collection(&id, clips));
        if let Some(Err(why)) = r { return self.say(why, tx) }
        if self.lib.view == View::Collection(id) { self.go(View::History, tx) }
        self.reload();
    }
    /// Clips that move when row `n` is dragged: the selection when it holds that row.
    pub fn dragged(&self, at: At, n: usize) -> Vec<&Clip> {
        let Some(c) = self.found_clip(at, n) else { return vec![] };
        let p = &self.pane(at).picked;
        if p.len() > 1 && p.contains(&c.id) { self.clips(at).iter().filter(|c| p.contains(&c.id)).collect() } else { vec![c] }
    }
    /// What other apps get when a row is dropped on them. Secrets never leave this way.
    pub fn drag_item(&self, at: At, n: usize) -> Option<rune::DragItem> {
        let clips = self.dragged(at, n);
        if clips.is_empty() || clips.iter().any(|c| c.secret) { return None }
        let mut item = clips.iter().flat_map(|c| &c.paths).filter(|p| std::path::Path::new(p).exists()).fold(rune::DragItem::new(), |i, p| i.file(p));
        let text: Vec<&str> = clips.iter().filter(|c| c.has_text).map(|c| &*c.body).collect();
        if !text.is_empty() { item = item.text(text.join("\n")) }
        if let [c] = &*clips && c.kind == Kind::Rich && let Some(html) = self.engine.as_ref().and_then(|e| e.db.get_entry_by_id(&c.id).ok().flatten()).and_then(|c| c.html_content) { item = item.data("text/html", html.into_bytes()) }
        Some(item)
    }
    /// Dragging a row begins here. The engine takes the clip out of the window; without it (in
    /// tests and pictures) Rune does. `inside`: the library itself also takes the drop, on a collection.
    pub fn carry(&self, at: At, n: usize, inside: bool) -> Option<rune::DragItem> {
        let Some(e) = &self.engine else { return self.drag_item(at, n) };
        let clips = self.dragged(at, n);
        if clips.is_empty() || clips.iter().any(|c| c.secret) { return None }
        let label = if let [c] = &*clips { c.title.clone() } else { format!("{} clips", clips.len()) };
        let clips = clips.iter().filter_map(|c| e.db.get_entry_by_id(&c.id).ok().flatten()).collect();
        let window = e.window.clone();
        carbon_engine::drag::begin(carbon_engine::drag::Drag { clips, label, dark: !self.look.light, deselect: self.prefs.set.paste_deselect_after, inside, margin: overlay::MARGIN.map(|m| m * self.size()), settled: Box::new(move |x| if x.taken && crate::live::SHOWN.load(std::sync::atomic::Ordering::SeqCst) {
            // Out of the way before the other app comes forward.
            crate::live::hide_now();
            window.update(|s: &mut Carbon, tx: &mut Tx| if s.shown { s.hide_overlay(tx) });
        }) });
        None
    }
    fn drop_on(&mut self, ids: &[String], id: &str, tx: &mut Tx) {
        self.lib.over = None;
        let name = self.collections.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone());
        let r = self.engine.as_ref().map(|e| e.db.add_clips_to_collection(ids, id));
        let what = if ids.len() == 1 { "Added".to_owned() } else { format!("Added {} clips", ids.len()) };
        self.say(match r { Some(Err(why)) => why, _ => format!("{what} to {name}") }, tx);
        self.reload();
        tx.focus("query", false);
    }
    pub fn go(&mut self, view: View, tx: &mut Tx) {
        self.keep_text(A);
        self.lifted = None;
        let l = &mut self.lib;
        (l.pane.tab, l.pane.sel, l.pane.menu, l.pane.picker, l.pane.only, l.pane.filter, l.col_menu) = (if view == View::Snippets { Tab::Snippets } else { Tab::Clips }, 0, None, None, None, None, None);
        l.pane.query.replace_text("");
        (l.pane.starred, l.pane.stack, l.pane.raw, l.pane.picked, l.pane.confirm, l.pane.help, l.pane.help_held) = (false, false, false, vec![], false, false, false);
        (l.view, l.gate, l.wrong, l.zoom) = (view, Gate::Unlock, false, None);
        l.pin.replace_text("");
        self.load_library();
        tx.focus(if self.gated().is_some() { "pin" } else { "query" }, false);
    }
    /// The collection on screen, if it still needs its passcode or is getting one.
    pub fn gated(&self) -> Option<&carbon_engine::db::Collection> {
        let View::Collection(id) = &self.lib.view else { return None };
        let c = self.collections.iter().find(|c| c.id == *id)?;
        ((c.is_locked && !self.lib.unlocked.contains(id)) || self.lib.gate != Gate::Unlock).then_some(c)
    }
    pub fn gate_go(&mut self, tx: &mut Tx) {
        let Some((id, name)) = self.gated().map(|c| (c.id.clone(), c.name.clone())) else { return };
        let typed = self.lib.pin.text.trim().to_owned();
        let gate = self.lib.gate.clone();
        self.lib.wrong = false;
        if typed.is_empty() && !matches!(gate, Gate::Code(_)) {
            tx.focus("pin", false);
            return self.say(if gate == Gate::Recover { "Type the recovery code first" } else { "Type a passcode first" }.into(), tx);
        }
        if let Gate::Choose { recovery, change, first } = &gate {
            if first.is_none() && typed.chars().count() < 4 { tx.focus("pin", false); return self.say("Use at least 4 characters".into(), tx) }
            let ok = first.as_ref().is_none_or(|f| *f == typed);
            if first.is_none() || !ok {
                self.lib.pin.replace_text("");
                self.lib.gate = Gate::Choose { recovery: recovery.clone(), change: *change, first: ok.then_some(typed) };
                self.lib.wrong = !ok;
                return tx.focus("pin", false);
            }
        }
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        let next = match gate {
            Gate::Unlock => match db.verify_collection_pin(&id, &typed) { Ok(true) => { self.lib.unlocked.insert(id); None } _ => { self.lib.wrong = true; Some(Gate::Unlock) } },
            Gate::Recover => match db.verify_collection_recovery_code(&id, &typed) { Ok(true) => Some(Gate::Choose { recovery: Some(typed), change: false, first: None }), _ => { self.lib.wrong = true; Some(Gate::Recover) } },
            Gate::Prove { remove } => match db.verify_collection_pin(&id, &typed) {
                Ok(true) if remove => { match db.remove_collection_pin(&id) { Ok(()) => self.say(format!("{name} no longer has a passcode"), tx), Err(why) => self.say(why, tx) } None }
                Ok(true) => Some(Gate::Choose { recovery: None, change: true, first: None }),
                _ => { self.lib.wrong = true; Some(Gate::Prove { remove }) }
            },
            Gate::Choose { recovery, change, .. } => {
                let done = match (recovery, change) {
                    (Some(code), _) => db.reset_collection_passcode(&id, &code, &typed).map(Some),
                    (None, true) => db.change_collection_pin(&id, &typed).map(|()| None),
                    (None, false) => db.set_collection_pin(&id, &typed).map(Some),
                };
                match done {
                    Ok(code) => { self.lib.unlocked.insert(id); if code.is_none() { self.say(format!("New passcode set for {name}"), tx) } code.map(Gate::Code) }
                    Err(why) => return self.say(why, tx),
                }
            }
            Gate::Code(_) => None,
        };
        self.lib.pin.replace_text("");
        let stay = next.is_some();
        self.lib.gate = next.unwrap_or_default();
        self.reload();
        tx.focus(if stay { "pin" } else { "query" }, false);
    }
    /// Escape and Cancel on the locked page: what was typed goes first, then the page.
    pub fn gate_back(&mut self, tx: &mut Tx) {
        if self.lib.col_menu.take().is_some() { return }
        let typed = !self.lib.pin.text.is_empty();
        self.lib.pin.replace_text("");
        self.lib.wrong = false;
        match self.lib.gate {
            Gate::Code(_) => return self.say("Save this code first. It is shown only once.".into(), tx),
            _ if typed => return tx.focus("pin", false),
            Gate::Unlock => return self.go(View::History, tx),
            _ => self.lib.gate = Gate::Unlock,
        }
        self.load_library();
        tx.focus(if self.gated().is_some() { "pin" } else { "query" }, false);
    }
}

// ---- Window ----

/// Dragging a side or corner resizes the window. The shadow's margin around it stays clear.
fn grips() -> [El; 8] {
    use ResizeEdge::*;
    let g = |l, t, r, b, e: ResizeEdge| el().pin(l, t, r, b).window_resize(e);
    let (z, c) = (Some(0.0), Some(12.0));
    [
        g(c, z, c, None, North).h(5.0), g(c, None, c, z, South).h(5.0), g(z, c, None, c, West).w(5.0), g(None, c, z, c, East).w(5.0),
        g(z, z, None, None, NorthWest).size(12.0, 12.0), g(None, z, z, None, NorthEast).size(12.0, 12.0), g(z, None, None, z, SouthWest).size(12.0, 12.0), g(None, None, z, z, SouthEast).size(12.0, 12.0),
    ]
}
/// A framed window of the app: material, edge, shadow and resize grips. Fills the screen edge to edge when maximised.
pub fn frame(s: &Carbon, k: &Theme, (w, h): (f32, f32), full: bool, fixed: bool, body: El) -> El {
    let r = if full { 0.0 } else { 20.0 };
    let e = el().size(w, h).radius(r).shadow_outside().box_shadow(ui::drop(28.0, 70.0, -12.0, k.shadow))
        .child(ui::surface(k, r, k.win, if s.stage { Behind::Flat(30.0) } else { Behind::Desktop }))
        .child(el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0)).clip_rounded((r - 1.0).max(0.0)).child(body));
    if full || fixed || s.stage { e } else { e.children(grips()) }
}
/// The window's size without the margin its shadow needs.
pub fn inner(s: &Carbon, cx: &Cx<Carbon>, stage: (f32, f32)) -> ((f32, f32), bool) {
    if s.stage { return (stage, false) }
    let [x, top, bottom] = overlay::MARGIN;
    let (w, h) = cx.window_size();
    if cx.is_maximized() { ((w, h), true) } else { ((w - x * 2.0, h - top - bottom), false) }
}
pub fn view(s: &Carbon, cx: &mut Cx<Carbon>) -> El {
    ui::begin(s, cx);
    ui::find_glass(cx, "under-library");
    let (size, full) = inner(s, cx, (W, H));
    let [x, top, _] = if full { [0.0; 3] } else { overlay::MARGIN };
    el().w_full().h_full().child(window(s, size, full).absolute(x, top))
}

fn cap(k: &Theme, id: &'static str, label: &'static str, path: &str) -> El {
    let art = rune::OwnedIcon::svg(id, format!(r#"<svg viewBox="0 0 11 11" fill="none" stroke-width="1"><path d="{path}" stroke="currentColor"/></svg>"#));
    hrow().key(id).role("button").label(label).size(30.0, 26.0).radius(7.0).justify_center().hover_fill(k.fill).child(icon(art, fit(26.0, 10.0)).color(k.text_2))
}
/// Minimise, maximise and close, for windows that draw their own frame.
pub fn caps(k: &Theme, close: fn(&mut Carbon, &mut Tx)) -> El {
    hrow().gap(1.6).mr(-4.0)
        .child(cap(k, "minimise", "Minimise", "M1 5.5h9").on_press(|_: &mut Carbon, tx: &mut Tx| tx.minimize()))
        .child(cap(k, "maximise", "Maximise", "M1.5 1.5h8v8h-8z").on_press(|_: &mut Carbon, tx: &mut Tx| tx.toggle_maximized()))
        .child(cap(k, "close", "Close", "M1.5 1.5l8 8M9.5 1.5l-8 8").on_press(close))
}

/// Only the cross, for a window that is always the same size.
pub fn cross(k: &Theme, close: fn(&mut Carbon, &mut Tx)) -> El { cap(k, "close", "Close", "M1.5 1.5l8 8M9.5 1.5l-8 8").mr(-4.0).on_press(close) }

pub fn window(s: &Carbon, (w, h): (f32, f32), full: bool) -> El {
    let k = &s.theme();
    // The design measures from inside the 1pt edge.
    let (w, h) = (w, h);
    let mut body = el().w_full().h_full();
    body = match s.gated() {
        Some(c) => body.child(locked(s, k, c)),
        None => body.child(main(s, k, w - 2.0 - left(s), h - 2.0).pin(Some(left(s)), Some(0.0), Some(0.0), Some(0.0))),
    };
    if s.lib.side { body = body.child(sidebar(s, k)) }
    body = body.maybe(s.lib.col_menu.as_ref(), |e, (id, y)| e.child(col_menu(s, k, id, *y, h)))
;
    if let Some(x) = crate::sheets::over(s, k, A, (w - 2.0, h - 2.0)) { body = body.child(x) }
    body = body.maybe(s.note.as_ref().filter(|_| s.at == A), |e, (words, _)| e.child(overlay::note(s, k, words, ui::OVER + 4.0)));
    frame(s, k, (w, h), full, false, body)
}

// ---- Sidebar ----

fn left(s: &Carbon) -> f32 { if s.lib.side { LEFT } else { 0.0 } }
fn side_button(k: &Theme) -> El {
    hrow().key("side").role("button").label("Show or hide the sidebar").help("Sidebar, Ctrl B").size(26.0, 26.0).radius(7.0).justify_center().hover_fill(k.fill).child(ic(&i::SIDEBAR_LEFT01, fit(26.0, 14.0), k.text_2))
        .on_press(|s: &mut Carbon| s.flip_side())
}

const TNUM: rune::TextStyle = rune::TextStyle { features: "'tnum' 1", ..sans(11.0, 400.0, 20.0) };

fn nav(k: &Theme, key: String, i: &'static Icon, name: &str, count: Option<u64>, on: bool, tint: Option<Color>) -> El {
    let e = hrow().key(key).role("tab").label(name.to_owned()).h(NAV).w_full().pl(9.0).pr(9.0).gap(10.0).radius(9.0).press_on_down();
    let e = { let e = e.child(ui::glide_up(k, on, "nav-row", 9.0)); if on { e } else { e.hover_fill(k.fill) } };
    e.child(ic(i, fit(NAV, 15.0), tint.unwrap_or(if on { k.text } else { k.text_2 })))
        .child(t(name.to_owned(), if on { BODY_S } else { BODY }, if on { k.text } else { k.text_2 }).grow(1.0).shrink().min_w(0.0).truncate())
        // A zero is only noise.
        .maybe(count.filter(|n| *n > 0), |e, n| e.child(t(crate::live::grouped(n), sans(11.0, 400.0, 20.0), if on { k.text_2 } else { k.text_3 })))
}
pub fn tint(k: &Theme, c: &carbon_engine::db::Collection) -> Color {
    let Some(rgb) = c.color.as_deref().and_then(crate::sheets::parse) else { return k.text_2 };
    // Light windows need the same hue darker to stay readable.
    let [h, s, v] = crate::sheets::hsv(rgb);
    let [r, g, b] = if k.look.light { crate::sheets::rgb([h, (s * 1.5).min(0.85), v.min(0.72)]) } else { crate::rich::readable(rgb, [32; 3]) };
    Color::srgb_u8(r, g, b)
}

fn sidebar(s: &Carbon, k: &Theme) -> El {
    let k = &ui::on_side(k);
    let v = &s.lib.view;
    let n = |f: fn(&carbon_engine::db::DbStats) -> u64| s.lib.stats.as_ref().map(f);
    let to = |e: El, view: View| e.on_press(move |s: &mut Carbon, tx: &mut Tx| s.go(view.clone(), tx));
    let kinds: [(Kind, &'static str, fn(&carbon_engine::db::DbStats) -> u64); 8] = [
        (Kind::Text, "Text", |x| x.text_count), (Kind::Code, "Code", |x| x.code_count), (Kind::Rich, "Rich text", |x| x.rich_text_count), (Kind::Image, "Images", |x| x.image_count),
        (Kind::File, "Files", |x| x.file_count), (Kind::Link, "Links", |x| x.link_count), (Kind::Email, "Email", |x| x.email_count), (Kind::Color, "Colors", |x| x.color_count),
    ];
    let head = |name: &'static str| hrow().h(28.0).w_full().mt(14.0).mb(2.0).pl(8.0).pr(4.0).justify_between().child(t(name, LABEL, k.text_3));
    let badge = s.badge.as_ref().map_or_else(|| el().size(20.0, 20.0), |b| el().size(20.0, 20.0).pixels_fit(b.pixels(), SurfaceFit::Fit));
    let mut list = col().key("nav").role("tablist").w_full().gap(2.0).pb(12.0)
        .child(to(nav(k, "nav-history".into(), &i::CLOCK01, "History", n(|x| x.total_items), *v == View::History, None), View::History))
        .child(to(nav(k, "nav-favorites".into(), &i::STAR, "Favorites", n(|x| x.pinned_count), *v == View::Favorites, None), View::Favorites));
    if s.show_snippets { list = list.child(to(nav(k, "nav-snippets".into(), &i::FLASH, "Snippets", Some(s.snips.len() as u64), *v == View::Snippets, None), View::Snippets)) }
    // Only while there are any.
    let back: Vec<&Clip> = s.lib.all.as_ref().unwrap_or(&s.lib.clips).iter().filter(|c| s.reminder(c).is_some()).collect();
    if !back.is_empty() || *v == View::Reminders {
        let due = back.iter().any(|c| s.is_due(c));
        list = list.child(to(nav(k, "nav-reminders".into(), &i::NOTIFICATION01, "Reminders", Some(back.len() as u64), *v == View::Reminders, due.then_some(k.accent)), View::Reminders))
    }
    list = list.child(head("Types"))
        .children(kinds.into_iter().map(|(kind, name, f)| to(nav(k, format!("nav-{}", kind.id()), kind.icon(), name, n(f), *v == View::Kind(kind), None), View::Kind(kind))))
        .child(head("Collections").child(hrow().gap(2.0).child(hrow().key("start-session").role("button").label(if s.session().is_some() { "End the work session" } else { "Start a work session" }).help(if s.session().is_some() { "End the work session" } else { "Work session: every copy goes into one place" }).size(22.0, 22.0).radius(6.0).hover_fill(k.fill).justify_center().child(ic(&i::PLAY_LIST_ADD, fit(22.0, 13.0), if s.session().is_some() { k.accent } else { k.text_2 }))
            .on_press(|s: &mut Carbon, tx: &mut Tx| s.flip_session(A, tx))).child(hrow().key("add-collection").role("button").label("New collection").size(22.0, 22.0).radius(6.0).hover_fill(k.fill).justify_center().child(ic(&i::PLUS_SIGN_BOLD, fit(22.0, 12.0), k.text_2))
            .on_press(|s: &mut Carbon, tx: &mut Tx| { s.open(A, Sheet::new_collection()); tx.focus("collection-name", false) }))))
        .children(s.collections.iter().map(|c| {
            let (id, over, drop) = (c.id.clone(), c.id.clone(), c.id.clone());
            let hot = s.lib.over.as_ref() == Some(&c.id);
            let e = to(nav(k, format!("nav-{}", c.id), if c.is_locked { &i::SQUARE_LOCK01 } else { &i::FOLDER01 }, &c.name, Some(c.item_count as u64), *v == View::Collection(c.id.clone()), Some(tint(k, c))), View::Collection(c.id.clone()))
                .on_secondary_press(move |s: &mut Carbon, p, _| { s.shut(A); (s.lib.col_menu, s.lib.sure) = (Some((id.clone(), p.y)), false) })
                .on_payload_hover(move |s: &mut Carbon, h: &rune::PayloadHover, _: &mut Tx| if h.left() { if s.lib.over.as_ref() == Some(&over) { s.lib.over = None } } else { s.lib.over = Some(over.clone()) })
                .on_payload_drop_as(move |s: &mut Carbon, ids: &Vec<String>, _, tx: &mut Tx| s.drop_on(ids, &drop, tx));
            if hot { e.fill(k.select).border(1.0, k.edge) } else { e }
        }));
    // A sheet of its own, inset by the same 8 all round; the space beside it is what divides it from the list.
    let side = ui::slab(k, col().key("sidebar").pin(Some(8.0), Some(8.0), None, Some(8.0)).w(LEFT - 16.0).px(8.0).pt(5.0).pb(8.0), 11.0);
    side
        .child(hrow().h(32.0).mb(14.0).px(7.0).gap(9.0).window_drag().child(badge).child(t("Carbon", sans(13.0, 600.0, 20.0), k.text).grow(1.0)).child(side_button(k).mr(-4.0)))
        .child(ui::scrolls(k, col().key("nav-scroll").w_full().grow(1.0).min_h(0.0), list))
        .maybe(crate::work::line(s, k), |e, x| e.child(x))
        .maybe(s.paused.then_some(()), |e, _| e.child(nav(k, "nav-paused".into(), &i::PAUSE_CIRCLE, "Capture paused", None, false, None).child(t("Resume", LABEL, k.text)).on_press(|s: &mut Carbon| s.resume())))
        .child({
            // A new version is mentioned here, once, rather than in a banner.
            let new = matches!(s.prefs.update, crate::prefs::Update::Found(_));
            nav(k, "nav-settings".into(), &i::SETTINGS02, "Settings", None, false, None).maybe(new.then_some(()), |e, _| e.child(t("Update", LABEL, k.accent)))
                .on_press(move |s: &mut Carbon, tx: &mut Tx| { if new { s.prefs.page = crate::prefs::Page::About } s.open_settings(tx) })
        })
}

/// Edit, lock and delete, at the collection that was right-clicked.
fn col_menu(s: &Carbon, k: &Theme, id: &str, y: f32, h: f32) -> El {
    let Some(c) = s.collections.iter().find(|c| c.id == id) else { return el() };
    let open = !c.is_locked || s.lib.unlocked.contains(id);
    type Go = fn(&mut Carbon, String, &mut Tx);
    let mut rows: Vec<(&'static Icon, String, bool, Go)> = vec![];
    let title = s.lib.sure.then(|| format!("Delete {}?", c.name));
    if s.lib.sure {
        rows.push((&i::DELETE02, if c.item_count > 0 { "Keep its clips" } else { "Yes, delete it" }.into(), true, |s, id, tx| s.drop_collection(id, false, tx)));
        if c.item_count > 0 { rows.push((&i::DELETE02, format!("Delete its {} too", crate::live::plural(c.item_count as usize, "clip")), true, |s, id, tx| s.drop_collection(id, true, tx))) }
        rows.push((&i::CANCEL01, "Cancel".into(), false, |_, _, _| {}));
    } else if open {
        rows.push((&i::PENCIL_EDIT02, "Name and color".into(), false, |s, id, tx| if let Some(c) = s.collections.iter().find(|c| c.id == id) { let d = crate::sheets::CollectionDraft::change(c); s.open(A, Sheet::Collection(d)); tx.focus("collection-name", false) }));
        if c.is_locked {
            rows.push((&i::SQUARE_LOCK01, "Lock now".into(), false, |s, id, tx| { s.lib.unlocked.remove(&id); if s.lib.view == View::Collection(id) { s.go(View::History, tx) } s.say("Locked".into(), tx) }));
            rows.push((&i::KEY01, "Change passcode".into(), false, |s, id, tx| { s.go(View::Collection(id), tx); s.lib.gate = Gate::Prove { remove: false }; tx.focus("pin", false) }));
            rows.push((&i::LOCK, "Remove passcode".into(), false, |s, id, tx| { s.go(View::Collection(id), tx); s.lib.gate = Gate::Prove { remove: true }; tx.focus("pin", false) }));
        } else {
            rows.push((&i::SQUARE_LOCK01, "Lock with a passcode".into(), false, |s, id, tx| { s.go(View::Collection(id), tx); s.lib.gate = Gate::Choose { recovery: None, change: false, first: None }; tx.focus("pin", false) }));
        }
        if !c.is_locked { rows.push(if c.recording { (&i::PLAY_LIST_ADD, "End the session".into(), false, |s, _, tx| s.end_session(tx)) } else { (&i::PLAY_LIST_ADD, "Put every copy in here".into(), false, |s, id, tx| s.record_into(&id, tx)) }) }
        if c.item_count > 0 {
            rows.push((&i::CLIPBOARD_PASTE, "Paste as a list".into(), false, |s, id, tx| s.give_list(&id, true, tx)));
            rows.push((&i::COPY01, "Copy as a list".into(), false, |s, id, tx| s.give_list(&id, false, tx)));
        }
        // It asks what is to become of the clips, in the same place.
        rows.push((&i::DELETE02, "Delete".into(), true, |s, _, _| s.lib.sure = true));
    } else {
        rows.push((&i::SQUARE_LOCK01, "Unlock".into(), false, |s, id, tx| s.go(View::Collection(id), tx)));
        rows.push((&i::KEY01, "Use recovery code".into(), false, |s, id, tx| { s.go(View::Collection(id), tx); s.lib.gate = Gate::Recover; tx.focus("pin", false) }));
    }
    let height = (rows.len() + title.is_some() as usize) as f32 * overlay::MENU_ROW + 12.0;
    let list = rows.into_iter().enumerate().fold(col().w_full().maybe(title, |e, x| e.child(hrow().h(overlay::MENU_ROW).px(8.0).child(t(x, BODY_S, k.text).truncate()))), |e, (n, (art, name, bad, go))| {
        let id = id.to_owned();
        let ink = if bad { k.danger } else { k.text };
        e.child(ui::hot(s, k, "col-mark", n, hrow().key(format!("col-{n}")).role("menuitem").h(overlay::MENU_ROW).px(8.0).gap(9.0).radius(7.0)).child(ic(art, fit(overlay::MENU_ROW, 14.0), if bad { k.danger } else { k.text_2 })).child(t(name, BODY, ink))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| { let was = s.lib.col_menu.take(); s.lib.sure = false; go(s, id.clone(), tx); if s.lib.sure { s.lib.col_menu = was } }))
    });
    // The press is where the pointer was in the window; the menu opens just under it.
    let top = (y - overlay::MARGIN[1] + 6.0).min(h - height - 20.0).max(8.0);
    el().key("col-menu").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition_motion(rune::Anim::INSTANT, ui::leave()).child(ui::backdrop(|s, _| (s.lib.col_menu, s.lib.sure) = (None, false)))
        .child(ui::popping(el().key("col-list"), (0.0, 0.0)).absolute(40.0, top).size(210.0, height).radius(12.0).hit().shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
            .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0)))
            .child(el().pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)).child(list)))
}

// ---- List and preview ----

fn main(s: &Carbon, k: &Theme, w: f32, h: f32) -> El {
    let p = &s.lib.pane;
    let split = p.split.min(w - PREVIEW_MIN).max(LIST_MIN);
    let snips = p.tab == Tab::Snippets;
    let mut head = overlay::header(s, k, A).pr(14.0).window_drag();
    if !s.lib.side { head = head.pl(48.0).child(side_button(k).pin(Some(12.0), Some((TOP - 26.0) / 2.0), None, None)) }
    if snips {
        head = head.child(hrow().key("new-snippet").role("button").label("New snippet").ml(3.0).h(ui::tall(26.0)).paint_contained_self().pl(8.0).pr(11.0).gap(6.0).radius(7.0).lifted(k)
            .child(ic(&i::PLUS_SIGN_BOLD, fit(26.0, 11.0), k.text)).child(t("New", sans(12.0, 450.0, 20.0), k.text))
            .on_press(|s: &mut Carbon, tx: &mut Tx| { s.open(A, Sheet::new_snippet()); tx.focus("snippet-name", false) }));
    }
    head = head.child(el().size(1.0, 16.0).ml(3.0).fill(k.line)).child(caps(k, |s, tx| s.hide_library(tx)));
    let bar = overlay::stack_room(s);
    let list_h = h - TOP - bar;
    let under = el().key("under-library").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(head)
        .maybe((bar > 0.0).then(|| overlay::stack_bar(s, k, A)), |e, x| e.child(x.pin(Some(8.0), Some(TOP), None, None).w(split - 16.0)))
        .child(list(s, k, list_h).pin(Some(8.0), Some(TOP + bar), None, Some(0.0)).w(split - 11.0))
        .child(el().pin(Some(split + 1.0), Some(TOP), Some(0.0), Some(FOOT)).child(preview(s, k, w - split - 1.0 - 40.0, h - TOP - FOOT)))
        .child(divider(s, k, split, w));
    el().key("library").child(ui::liquid(k, under))
        .child(overlay::foot(el(), overlay::actions(s, k, A)).pin(Some(split + EDGE), None, Some(EDGE), Some(EDGE)))
        .maybe((p.menu.is_some() || p.picker.is_some() || p.help_held || (p.stack && bar > 0.0)).then_some(()), |e, _| e.child(ui::backdrop(|s, _| s.shut(A))))
        .maybe((p.stack && bar > 0.0).then_some(()), |e, _| e.child(overlay::stack(s, k, A, split - 16.0).pin(Some(8.0), Some(TOP), None, None)))
        .maybe(p.help.then_some(()), |e, _| e.child(overlay::syntax(s, k, A)))
        .maybe(p.menu, |e, sel| e.child(overlay::menu(s, k, A, sel)))
        .maybe(p.picker, |e, sel| e.child(overlay::picker(s, k, A, sel)))
}

fn divider(s: &Carbon, k: &Theme, at: f32, w: f32) -> El {
    let p = &s.lib.pane;
    let max = LIST_MAX.min(w - PREVIEW_MIN);
    ui::divider(k, p.split_hover, p.split_drag.is_some()).key("lib-split").pin(Some(at - 5.0), Some(TOP + 4.0), None, Some(14.0))
        .on_hover_change(|s: &mut Carbon, on, _| s.lib.pane.split_hover = on)
        .on_drag(move |s: &mut Carbon, d, _| {
            let p = &mut s.lib.pane;
            let from = *p.split_drag.get_or_insert(at);
            p.split = (from + d.dx).round().clamp(LIST_MIN, max.max(LIST_MIN));
            if d.phase == rune::Phase::Up { p.split_drag = None; s.save_layout() }
        })
        .on_double_press(|s: &mut Carbon| { s.lib.pane.split = SPLIT; s.save_layout() })
}

fn line(k: &Theme, n: usize, on: bool, many: bool) -> El {
    let e = hrow().key(format!("row-{n}")).role("option").h(ROW).pl(7.0).pr(10.0).gap(10.0).radius(9.0)
        .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.select(A, n); s.show_match(A, tx) })
        .on_press_with(rune::Mods { ctrl: true, ..Default::default() }, move |s: &mut Carbon| s.pick_one(A, n))
        .on_press_with(rune::Mods { shift: true, ..Default::default() }, move |s: &mut Carbon| s.pick_to(A, n))
        .on_double_press(move |s: &mut Carbon, tx: &mut Tx| { s.select(A, n); s.act(A, Action::Paste, tx) })
        .on_secondary_press(move |s: &mut Carbon, _, _| { if s.picked(A) == 0 { s.select(A, n); (s.lib.pane.menu, s.lib.pane.menu_page) = (Some(0), Menu::Actions) } });
    // The row is chosen as the button goes down. One of several picked rows waits, as they may be dragged.
    let e = if on && many { e } else { e.press_on_down() };
    // One highlight slides between rows; several picked rows each have their own.
    ui::row_motion({ let e = e.child(ui::glide(on && !many, "library-row", 9.0, k.select)); if !on { e.hover_fill(k.fill) } else if many { e.fill(k.select) } else { e } })
}
/// "now", "4m", "2h", "1d", "3w": how long ago, in 32 points.
pub fn short(then: chrono::NaiveDateTime, now: chrono::NaiveDateTime) -> String {
    match (now - then).num_minutes() {
        ..=0 => "now".into(),
        m @ 1..60 => format!("{m}m"),
        m if m < 60 * 24 => format!("{}h", m / 60),
        m if m < 60 * 24 * 7 => format!("{}d", m / 1440),
        m if m < 60 * 24 * 365 => format!("{}w", m / 10080),
        m => format!("{}y", m / 525_600),
    }
}
fn clip_row(s: &Carbon, k: &Theme, n: usize, c: &Clip) -> El {
    let on = if s.picked(A) > 0 { s.lib.pane.picked.contains(&c.id) } else { n == s.lib.pane.sel };
    let style = if c.mono { rune::TextStyle { weight: if on { 500.0 } else { 400.0 }, ..mono(12.0, 20.0) } } else if on { BODY_M } else { BODY };
    let ids: Vec<String> = s.dragged(A, n).iter().map(|c| c.id.clone()).collect();
    let word: String = if ids.len() > 1 { format!("{} clips", ids.len()) } else { c.title.chars().take(40).collect() };
    line(k, n, on, s.picked(A) > 0).drag_payload(ids.clone()).drag_out(move |s: &Carbon| s.carry(A, n, true)).drag_preview_label(word.clone()).child(overlay::thumb(&s.pics, k, c, fit(ROW, 24.0))).child(overlay::name(k, &c.title, &s.found(A).marks, style)).maybe(overlay::joined(s, k, c), |e, x| e.child(x)).maybe(overlay::star(k, c), |e, x| e.child(x)).maybe(crate::remind::bell(s, k, c, ROW), |e, x| e.child(x)).maybe(overlay::place(s, k, c), |e, x| e.child(x)).child(overlay::from_app(s, k, A, c, format!("from-{n}")).drag_payload(ids).drag_out(move |s: &Carbon| s.carry(A, n, true)).drag_preview_label(word))
        .child(t(match (s.reminder(c), &s.lib.view) { (Some(r), View::Reminders) => if r.1 { short(r.0, s.now()) } else { carbon_engine::remind::until(r.0, s.now()) }, _ => c.when.map_or(String::new(), |t| short(t, s.now())) }, TNUM, if on { k.text_2 } else { k.text_3 }).w(30.0).align(rune::Align::End))
}
fn snip_row(s: &Carbon, k: &Theme, n: usize, x: &Snip) -> El {
    let on = n == s.lib.pane.sel;
    line(k, n, on, false).child(ui::icon_slot(k, x.icon, fit(ROW, 24.0))).child(overlay::name(k, &x.name, &s.found(A).marks, if on { BODY_M } else { BODY })).child(t(x.keyword.clone(), mono(12.0, 20.0), k.text_2))
}
fn head(k: &Theme, s: &str) -> El { hrow().h(30.0).pt(4.0).px(9.0).child(t(s.to_owned(), LABEL, k.text_3)) }

fn list(s: &Carbon, k: &Theme, height: f32) -> El {
    let clips = s.lib.pane.tab == Tab::Clips;
    let f = s.found(A);
    let count = if clips { f.clip_rows.len() } else { f.snip_rows.len() };
    let body = if count == 0 {
        let words = match (&s.lib.view, s.lib.pane.query.text.is_empty() && s.lib.pane.only.is_none()) {
            (_, false) => "No matches",
            (View::Favorites, _) => "Star a clip to keep it here",
            (View::Snippets, _) => "Text you paste often goes here",
            (View::Reminders, _) => "Nothing to remind you of",
            (View::Collection(_), _) => "Add clips from the history",
            _ => "Nothing copied yet",
        };
        let first = !clips && s.snips.is_empty();
        col().w_full().items_start().child(hrow().h(ROW).px(10.0).child(t(words, BODY, k.text_3))).maybe(first.then_some(()), |e, _| e.child(overlay::first_snippet(k, A).ml(10.0)))
    } else {
        let row = move |s: &Carbon, i: usize| { let f = s.found(A); if clips { f.clip_rows.get(i).cloned() } else { f.snip_rows.get(i).cloned() } };
        ui::swapping(col().key(format!("lib-rows-{:?}", s.lib.view))).w_full().pr(8.0).pb(FOOT + 8.0).growth(rune::GrowthSpec::default()).virtual_rows(count, ROW,
            move |s: &Carbon, i| row(s, i).map_or_else(|| format!("gone-{i}"), |r| overlay::row_key(&r)).into(),
            move |s: &Carbon, i| {
                let k = &s.theme();
                match row(s, i) {
                    Some(Row::Head(name, _)) => ui::row_motion(head(k, &name).key(format!("head-{name}"))),
                    Some(Row::Item(n)) if clips => s.found_clip(A, n).map_or_else(el, |c| clip_row(s, k, n, c)),
                    Some(Row::Item(n)) => s.found_snip(A, n).map_or_else(el, |x| snip_row(s, k, n, x)),
                    None => el(),
                }
            })
    };
    ui::fade_bottom(el().key("lib-list").role("listbox").child(ui::scrolls(k, ui::sliding(col().key(format!("lib-list-{:?}", s.lib.view)), 0.0).w_full().h_full().scroll_padding_sides([30.0, 0.0, FOOT, 0.0]), body)), height, FOOT + 10.0, 0.0)
}

/// The picture whole, over a blurred copy of itself, or closer. It is one picture at every size, so
/// going from one to another grows it instead of drawing it anew.
fn picture(s: &Carbon, k: &Theme, c: &Clip, w: f32, h: f32) -> Option<El> {
    let img = s.pics.large(c)?;
    let (iw, ih) = c.size.map_or_else(|| { let (a, b) = img.size(); (a as f32, b as f32) }, |(a, b)| (a as f32, b as f32));
    let fit = (w * 0.86 / iw.max(1.0)).min(h * 0.86 / ih.max(1.0)).min(if s.stage { f32::MAX } else { 2.0 });
    let place = Shot { room: [w, h], size: [iw, ih], fit };
    s.lib.shot.set(place);
    let zoom = s.lib.zoom;
    let all = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let [x, y, pw, ph] = place.place(zoom);
    let back = ui::swapping(el().key("shot-back")).absolute(-w * 0.1, -h * 0.1).size(w * 1.2, h * 1.2).pixels_fit(&s.pics.small(c).unwrap_or_else(|| img.clone()), SurfaceFit::Fill).blur(34.0);
    let moving = s.lib.zoom_from.is_some();
    let mut shot = ui::swapping(el().key("shot")).absolute(x, y).size(pw, ph).radius(if zoom.is_some_and(|z| z.scale > fit) { 0.0 } else { 8.0 }).frame_motion(if moving { rune::Anim::INSTANT } else { ui::SLIDE.into() })
        .box_shadow(ui::drop(22.0, 48.0, -12.0, Color::BLACK.alpha(0.75))).box_shadow(ui::drop(0.0, 0.0, 1.0, Color::WHITE.alpha(0.10))).pixels_fit(&img, SurfaceFit::Fill);
    // Every pixel, laid over the lighter copy once it is open.
    if zoom.is_some_and(|z| z.scale > fit) && let Some(sharp) = s.pics.whole(c) { shot = shot.child(ui::swapping(all().key("shot-sharp")).pixels_fit(&sharp, SurfaceFit::Fill)) }
    let n = s.lib.pane.sel;
    let mut frame = ui::edged(k, ui::swapping(el().key(format!("picture-{}", c.id))).size(w, h).radius(12.0).fill(Color::srgb_u8(11, 11, 11)), false).on_double_press(|s: &mut Carbon| s.flip_zoom())
        .on_wheel(|s: &mut Carbon, e: rune::WheelEvent, _: &mut Tx| { let now = s.lib.zoom.map_or(s.lib.shot.get().fit, |z| z.scale); if e.dy != 0.0 { s.zoom_to(now * (e.dy.clamp(-160.0, 160.0) * 0.0022).exp(), [e.x, e.y]) } true })
        .child(ui::swapping(all().key("shot-room")).animated_changes().clip_rounded(12.0).child(back).child(ui::swapping(all().key("shot-dim")).fill(Color::BLACK.alpha(0.38))).child(shot));
    frame = match zoom.filter(|_| pw > w || ph > h) {
        Some(z) => frame.cursor(rune::Cursor::Grab).drag_threshold(0.0).on_drag(move |s: &mut Carbon, d, _| {
            let from = *s.lib.zoom_from.get_or_insert(place.middle(Some(z)));
            s.lib.zoom = Some(Zoom { at: place.middle(Some(Zoom { at: [from[0] - d.dx / pw, from[1] - d.dy / ph], ..z })), ..z });
            if d.phase == rune::Phase::Up { s.lib.zoom_from = None }
        }),
        None => frame.drag_out(move |s: &Carbon| s.carry(A, n, false)).drag_preview_label(c.title.chars().take(40).collect::<String>()),
    };
    let scale = zoom.map_or(fit, |z| z.scale);
    let (low, high) = place.range();
    let step = |id: &'static str, name: &'static str, i: &'static Icon, closer: bool, can: bool| {
        let e = hrow().key(id).role("button").label(name).help(name).size(24.0, 24.0).radius(7.0).justify_center().child(ic(i, crate::ui::fit(24.0, 14.0), if can { k.text } else { k.text_3 }));
        if can { e.hover_fill(k.fill).on_press(move |s: &mut Carbon| s.zoom_step(closer)) } else { e }
    };
    let bar = hrow().key("zoom").hit().paint_contained_self().instant_changes().h(28.0).padding(2.0).gap(1.6).radius(9.0).fill(k.menu.alpha(1.0)).border(1.0, k.edge)
        .child(step("zoom-out", "Smaller, Ctrl −", &i::SEARCH_MINUS, false, scale > low * 1.01)).child(t(format!("{:.0}%", scale * 100.0), TNUM, k.text_2).w(38.0).align(rune::Align::Center)).child(step("zoom-in", "Larger, Ctrl +", &i::SEARCH_ADD, true, scale < high * 0.99))
        .child(ui::segments(k, "zoom-switch", &[("Fit", None, zoom.is_none()), ("100%", None, zoom.is_some_and(|z| z.scale == 1.0))], |s, n, _| s.lib.zoom = (n == 1).then_some(Zoom { scale: 1.0, at: [0.5; 2] })));
    Some(if !s.stage || zoom.is_some() { frame.child(hrow().key("zoom-place").pin(Some(0.0), None, Some(0.0), Some(10.0)).justify_center().child(bar)) } else { frame })
}

fn preview(s: &Carbon, k: &Theme, w: f32, h: f32) -> El {
    let p = col().key("lib-preview").instant_changes().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).pt(4.0).px(20.0);
    let scroll = |key: String, body: El| ui::scrolls(k, ui::swapping(col().key(key)).grow(1.0).min_h(0.0).w_full(), body);
    if s.lib.pane.tab == Tab::Snippets {
        let Some(x) = s.selected_snip(A) else { return p };
        return p.child(ui::ground(k, false, scroll(format!("lib-snippet-{}", x.id), el().w_full().px(14.0).pt(10.0).pb(12.0).child(overlay::template(k, &x.body, &s.found(A).marks, sans(13.0, 400.0, 23.0)))))).child(el().h(12.0)).child(col().w_full()
            .child(ui::info_row(k, "Keyword", overlay::keyword(s, k, x)))
            .child(ui::info_row(k, if x.tags.len() > 1 { "Tags" } else { "Tag" }, overlay::tags(k, A, x)))
            .child(ui::info_row(k, "Used", ui::value(k, match x.used { 1 => "1 time".to_owned(), n => format!("{n} times") })))
            .child(ui::info_row(k, "Last used", ui::value(k, x.last_used.clone()))));
    }
    if s.picked(A) > 0 { return p.child(fan(s, k)) }
    let Some(c) = s.selected_clip(A) else { return p };
    if s.lib.shown { s.ahead(A); }
    let lines = overlay::lines(s, A, c).len();
    let p = p.child(overlay::preview_bar(s, k, A, c));
    let (card, taken) = overlay::inspector(s, k, A, c, 300.0);
    let room = (h - 4.0 - 14.0 - overlay::BAR - taken - lines as f32 * ui::INFO).max(80.0);
    let facts = || col().w_full().maybe(card, |e, x| e.child(x)).child(overlay::facts(s, k, A, c));
    if c.kind == Kind::Image && let Some(e) = picture(s, k, c, w, room) { return p.child(e).child(el().h(12.0)).child(facts()) }
    if c.kind == Kind::Color && !s.lib.pane.writing { return p.child(ui::edged(k, el().w_full().grow(1.0).min_h(60.0).radius(12.0).fill(c.swatch.unwrap_or(k.fill)), false)).child(el().h(12.0)).child(facts()) }
    p.child(overlay::text_of(s, k, A, c, |e| scroll(overlay::body_key(A, &c.id), e))).child(el().h(12.0)).child(facts())
}

/// Several clips at once: the last three picked, fanned, and what they are.
fn fan(s: &Carbon, k: &Theme) -> El {
    let picked = &s.lib.pane.picked;
    let clips: Vec<&Clip> = picked.iter().filter_map(|id| s.clips(A).iter().find(|c| c.id == *id)).collect();
    let top: Vec<&&Clip> = clips.iter().rev().take(3).collect();
    let spots: &[(f32, f32, f32)] = match top.len() { 0 | 1 => &[(0.0, 0.0, 0.0)], 2 => &[(-34.0, 6.0, -0.09), (34.0, 0.0, 0.07)], _ => &[(-72.0, 12.0, -0.14), (72.0, 12.0, 0.14), (0.0, 0.0, 0.0)] };
    let cards = top.iter().rev().zip(spots).fold(el().size(340.0, 190.0), |e, (c, (x, y, turn))| {
        let card = el().absolute(100.0 + x, 16.0 + y).size(140.0, 150.0).radius(14.0).rotate(*turn).fill(if k.look.light { Color::WHITE } else { Color::srgb_u8(38, 38, 38) }).border(1.0, k.edge).shadow_outside().box_shadow(ui::drop(16.0, 32.0, -10.0, k.shadow));
        e.child(match (s.pics.large(c), c.swatch) {
            (Some(img), _) => card.child(el().pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)).radius(9.0).pixels_fit(&img, SurfaceFit::Fill)),
            (_, Some(color)) => card.child(el().pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)).radius(9.0).fill(color)),
            _ => card.child(col().pin(Some(14.0), Some(14.0), Some(14.0), Some(14.0)).gap(9.0).child(ic(c.kind.icon(), 15.0, k.text_2)).child(t(c.title.chars().take(70).collect::<String>(), sans(12.0, 400.0, 18.0), k.text).w_full().wrap())),
        })
    });
    let mut kinds: Vec<String> = Kind::ALL.iter().filter_map(|x| { let n = clips.iter().filter(|c| c.kind == *x).count(); (n > 0).then(|| x.count(n)) }).collect();
    if let Some(first) = kinds.first_mut() && let Some(c) = first.get(..1) { let c = c.to_uppercase(); first.replace_range(..1, &c) }
    let (title, under) = if s.lib.pane.confirm { (format!("Delete {} clips?", clips.len()), "Ctrl Z brings them back".to_owned()) } else { (format!("{} clips", clips.len()), kinds.join(", ")) };
    col().key("fan").grow(1.0).w_full().items_center().justify_center().child(cards).child(t(title, HEAD, k.text).mt(16.0)).child(t(under, BODY, k.text_2).mt(2.0))
}

// ---- Locked collections ----

fn locked(s: &Carbon, k: &Theme, c: &carbon_engine::db::Collection) -> El {
    let rgb = c.color.as_deref().and_then(crate::sheets::parse).unwrap_or([255, 147, 161]);
    let [r, g, b] = rgb;
    let glow = Color::srgb_u8(r, g, b);
    let gate = &s.lib.gate;
    let (title, under, go, other) = match gate {
        Gate::Unlock => (c.name.clone(), crate::live::plural(c.item_count, "clip"), "Unlock", "Use recovery code"),
        Gate::Recover => (c.name.clone(), "Enter the recovery code you saved".into(), "Continue", "Use passcode"),
        Gate::Prove { remove } => (c.name.clone(), if *remove { "Enter the passcode to remove it" } else { "Enter the passcode you use now" }.into(), if *remove { "Remove passcode" } else { "Continue" }, "Cancel"),
        Gate::Choose { first: None, .. } => (format!("Passcode for {}", c.name), "At least 4 characters".into(), "Continue", "Cancel"),
        Gate::Choose { .. } => (format!("Passcode for {}", c.name), "Type it again".into(), "Set passcode", "Cancel"),
        Gate::Code(_) => ("Save this recovery code".into(), "It opens the collection if you forget the passcode".into(), "I’ve saved it", "Copy the code"),
    };
    let key = |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| match e.key { Key::Enter => { s.gate_go(tx); true } Key::Escape => { s.gate_back(tx); true } _ => false };
    let edge = if s.lib.wrong { k.danger } else { k.edge };
    let field = hrow().key("pin-field").size(264.0, 36.0).mt(22.0).radius(10.0).justify_center().fill(k.fill).border(1.0, edge);
    let input = |style| text_input(&s.lib.pin, style).key("pin").single_line().on_edit(|s: &mut Carbon| { s.lib.wrong = false; &mut s.lib.pin }).on_input_key(key);
    let field = match gate {
        Gate::Code(code) => field.border(1.0, k.line).child(t(code.clone(), rune::TextStyle { weight: 500.0, ..mono(14.0, 24.0) }, k.text).selectable(true)),
        Gate::Recover => field.child(input(mono(13.0, 24.0)).label("Recovery code").w(236.0).align(rune::Align::Center).color(k.text).caret(k.accent, k.accent_wash)),
        _ => {
            // The field covers the whole box so a press anywhere in it counts. Its own letters are
            // clear; dots stand for them.
            let n = s.lib.pin.text.chars().count();
            let caret = s.lib.pin.focused || s.stage;
            field.child((0..n.min(14)).fold(hrow().gap(10.0), |e, _| e.child(el().size(6.4, 6.4).radius(3.2).fill(k.text))).maybe(caret.then_some(()), |e, _| e.child(ui::caret(k, 17.0))))
                .child(input(sans(13.0, 400.0, 36.0)).label("Passcode").secure().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).px(16.0).color(Color::TRANSPARENT).caret(Color::TRANSPARENT, Color::TRANSPARENT))
        }
    };
    let under = if s.lib.wrong { t(match gate { Gate::Recover => "That code doesn’t match", Gate::Choose { .. } => "Those two didn’t match. Choose it again", _ => "Wrong passcode" }, BODY, k.danger) } else { t(under, BODY, k.text_2) };
    let page = col().key("unlock").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).items_center().justify_center().pb(20.0)
        .child(crate::sheets::folder(rgb, 96.0, true))
        .child(t(title, sans(16.0, 600.0, 24.0), k.text).mt(14.0)).child(under).child(field)
        .child(hrow().key("unlock-go").role("button").label(go).size(264.0, 34.0).mt(10.0).radius(10.0).justify_center().fill(k.text).hover_fill(k.text.alpha(0.88)).child(t(go, sans(13.0, 600.0, 20.0), k.sheet.alpha(1.0)))
            .on_press(|s: &mut Carbon, tx: &mut Tx| s.gate_go(tx)))
        .child(hrow().key("gate-other").role("button").label(other).h(28.0).mt(12.0).px(10.0).radius(8.0).hover_fill(k.fill).child(t(other, BODY, k.text_2)).on_press(|s: &mut Carbon, tx: &mut Tx| {
            if let Gate::Code(code) = &s.lib.gate { let code = code.clone(); return s.copy(&code, tx) }
            s.lib.pin.replace_text("");
            s.lib.wrong = false;
            if s.lib.gate == Gate::Unlock { s.lib.gate = Gate::Recover; return tx.focus("pin", false) }
            s.gate_back(tx)
        }));
    el().pin(Some(left(s)), Some(0.0), Some(0.0), Some(0.0))
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radial_gradient([0.5, 0.32], [420.0, 300.0], [(0.0, glow.alpha(0.13)), (1.0, glow.alpha(0.0))]))
        .child(hrow().pin(Some(0.0), Some(0.0), Some(0.0), None).h(TOP).pr(14.0).justify_end().window_drag().child(caps(k, |s, tx| s.hide_library(tx))))
        .child(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let shot = Shot { room: [600.0, 400.0], size: [2000.0, 1500.0], fit: 0.25 };
        let on = |z: Option<Zoom>, p: [f32; 2]| { let [x, y, w, h] = shot.place(z); [(p[0] - x) / w, (p[1] - y) / h] };
        let p = [380.0, 150.0];
        let (before, mut z) = (on(None, p), None);
        for scale in [0.5, 1.0, 2.0, 3.0] {
            z = shot.zoomed(z, scale, p);
            let now = on(z, p);
            assert!((now[0] - before[0]).abs() < 0.004 && (now[1] - before[1]).abs() < 0.004, "{scale}: {before:?} {now:?}");
        }
        assert_eq!(shot.zoomed(z, 0.25, p), None, "all of it is on show again");
        // Never past the picture's edges.
        let [x, y, w, h] = shot.place(Some(Zoom { scale: 1.0, at: [2.0, -1.0] }));
        assert_eq!((x + w, y, h), (600.0, 0.0, 1500.0));
        assert_eq!(shot.zoomed(None, 99.0, p).unwrap().scale, 4.0);
    }
    #[test]
    fn ages_stay_short() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap().and_hms_opt(18, 52, 0).unwrap();
        for (mins, says) in [(0, "now"), (4, "4m"), (60, "1h"), (1439, "23h"), (1440, "1d"), (10080, "1w"), (525_600, "1y"), (-5, "now")] {
            assert_eq!(short(now - chrono::Duration::minutes(mins), now), says);
        }
    }
}
