//! The settings window: seven pages from one small set of parts, titled groups of rows.
use crate::ui::Lifted;
use crate::app::Carbon;
use crate::icons as i;
use crate::live::{bytes, grouped};
use crate::model::Kind;
use crate::overlay::Maybe;
use crate::theme::{Look, Theme};
use crate::ui::{self, BODY, BODY_M, BODY_S, Behind, HEAD, LABEL, fit, hrow, ic, mono, sans, t};
use carbon_engine::db::DbStats;
use carbon_engine::settings::{AppSettings, CaptureRule, Limits};
use carbon_engine::system::{self, Release};
use rune::{Align, Color, Cx, El, Icon, Key, KeyEvent, Side, Span, SurfaceFit, TextEdit, Tx, col, el, row, text, text_input};

pub const W: f32 = 880.0;
pub const H: f32 = 590.0;
const LEFT: f32 = 196.0;
const TOP: f32 = 46.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page { Appearance, Shortcuts, #[default] Behavior, Rules, Privacy, Storage, About }
type Entry = (Page, &'static str, &'static Icon, [u8; 3]);
const PAGES: [(&str, &[Entry]); 3] = [
    ("App", &[(Page::Behavior, "General", &i::SLIDERS_HORIZONTAL, [0x4d, 0x82, 0xde]), (Page::Appearance, "Appearance", &i::PAINT_BOARD, [0xd5, 0x67, 0x9c]), (Page::Shortcuts, "Shortcuts", &i::KEYBOARD, [0x6d, 0x6d, 0x74])]),
    ("Clipboard", &[(Page::Rules, "Capture rules", &i::FILTER, [0xdf, 0x8a, 0x3a]), (Page::Privacy, "Privacy", &i::SHIELD01, [0x3f, 0x9f, 0x66]), (Page::Storage, "Storage", &i::DATABASE, [0x2b, 0x99, 0xad])]),
    ("Carbon", &[(Page::About, "About", &i::INFORMATION_CIRCLE, [0x85, 0x85, 0x8d])]),
];
fn entries() -> impl Iterator<Item = &'static Entry> { PAGES.iter().flat_map(|p| p.1) }
fn entry(page: Page) -> &'static Entry { entries().find(|e| e.0 == page).unwrap_or(&PAGES[0].1[0]) }

/// Every setting, by the name its row shows, with other words people look for it by.
const OPTIONS: [(Page, &str, &str); 41] = [
    (Page::Behavior, "Paste to fit the app", "smart terminal path picture markdown notes per app rule format"),
    (Page::Behavior, "Suggest work sessions", "group copies collection continue project"),
    (Page::Privacy, "Let agents read clips", "mcp ai claude codex cursor assistant server access"),
    (Page::Appearance, "Sidebar", "intensity strength opacity panel navigation contrast"),
    (Page::Appearance, "Scroll speed", "sensitivity touchpad trackpad two fingers wheel mouse"),
    (Page::Appearance, "Interface size", "zoom scale text font bigger larger smaller small"),
    (Page::Appearance, "Theme", "dark light system mode color"), (Page::Appearance, "Material", "glass solid acrylic blur transparent"), (Page::Appearance, "Glass", "strength intensity transparent clear frosted blur blurry opacity"), (Page::Appearance, "Overlay opens at", "position center caret pointer mouse cursor screen"),
    (Page::Appearance, "Accent", "color tint highlight"), (Page::Appearance, "Reduce motion", "animation overlay slide fade effects"),
    (Page::Shortcuts, "Quick overlay", "hotkey keyboard keys open"), (Page::Shortcuts, "Library", "hotkey keyboard keys open main window"),
    (Page::Behavior, "Start with Windows", "startup launch boot login autostart"), (Page::Behavior, "Move the clip to the top", "paste order recent"), (Page::Behavior, "Clear the selection", "paste deselect highlighted web"),
    (Page::Behavior, "Always paste plain text", "formatting unformatted"), (Page::Behavior, "Merge rapid copies", "clipmerge combine join append"), (Page::Behavior, "Time between copies", "clipmerge merge seconds window"),
    (Page::Behavior, "Expand keywords as you type", "snippets expansion abbreviation text typing"), (Page::Behavior, "Show snippets in the overlay and library", "hide tab"),
    (Page::Behavior, "Text in images", "ocr read recognize words picture extract download model"),
    (Page::Rules, "Strip tracking from links", "url utm clean parameters"), (Page::Rules, "Find and replace", "regex rule pattern substitute capture"),
    (Page::Privacy, "Hide secrets and delete them after 5 minutes", "sensitive passwords tokens keys cards mask"), (Page::Privacy, "Never captured from", "ignore exclude block apps applications"), (Page::Privacy, "Password managers", "1password bitwarden keepass ignore"),
    (Page::Storage, "Keep clips for", "retention days history delete old limit"), (Page::Storage, "Maximum clips", "limit count number history"), (Page::Storage, "Skip images over", "size limit large big mb picture"),
    (Page::Storage, "Different for a type", "expiry retention limit keep images text links code files days per kind"), (Page::Privacy, "Remember the web page a copy is from", "browser link url source address website origin"), (Page::Privacy, "Hide Carbon from screen sharing", "capture recording screenshot meeting zoom teams obs share invisible"),
    (Page::Storage, "Backup", "export restore import save json file"), (Page::Storage, "Clear history", "delete erase everything remove"),
    (Page::About, "Version", "update release number"), (Page::About, "Check for updates", "new version upgrade install"), (Page::About, "Licence", "license mit open source"),
    (Page::Shortcuts, "Paste", "enter plain stack position keyboard shortcut"), (Page::Shortcuts, "All actions for a clip", "ctrl k menu keyboard shortcut"),
];
/// Settings that match every searched word. Those with the words in their own name come first.
fn found(query: &str) -> Vec<(Page, &'static str)> {
    let q = ui::fold(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() { return vec![] }
    let all = |hay: &str| { let hay = ui::fold(hay); words.iter().all(|w| hay.contains(w)) };
    let mut hits: Vec<(u8, Page, &'static str)> = OPTIONS.iter().filter_map(|&(page, name, more)| {
        let place = entry(page).1;
        let rank = if ui::fold(name).starts_with(words[0]) && all(name) { 0 } else if all(name) { 1 } else if all(&format!("{name} {more} {place}")) { 2 } else { return None };
        Some((rank, page, name))
    }).collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| (h.1, h.2)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop { Days, Clips, Image, Apps, Accent, Types, Type(Kind), Fits, Fit(usize) }
#[derive(Clone, Debug, Default)]
pub enum Update { #[default] Idle, Checking, Latest, Found(Release), Fetching(Release), Failed(String) }

/// The download of what reads the words in pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reader { #[default] Idle, Fetching { done: u64, all: u64 }, Failed(String) }

pub struct Draft { pub id: String, pub find: TextEdit, pub with: TextEdit, pub name: TextEdit, pub sample: TextEdit, pub regex: bool }

pub struct Prefs {
    pub page: Page,
    pub set: AppSettings,
    /// Counts openings of the window, so each one plays its entrance.
    pub opens: u64,
    /// Its card is in the window. It comes a moment after the window itself, which is what lets it spring up.
    pub up: bool,
    /// While the material changes: how far the windows cover it, and which change it is.
    pub melt: Option<f32>,
    pub melts: u64,
    pub window: Option<rune::WindowHandle>,
    pub wake: std::sync::Arc<crate::live::Gate>,
    pub query: TextEdit,
    /// Which search result is chosen, and the setting being pointed out on its page.
    pub sel: usize,
    pub point: Option<&'static str>,
    /// Whether the search field has the keyboard, the window is up, and it asks about typed keywords.
    pub typing: bool,
    pub shown: bool,
    pub consent: bool,
    pub drop: Option<Drop>,
    /// Which shortcut is waiting for keys, and why the last try failed.
    pub record: Option<usize>,
    pub refused: Option<(usize, String)>,
    pub rule: Option<Draft>,
    /// Limits that would delete clips, waiting for a yes: days, clips, how many go.
    pub trim: Option<(Limits, u64)>,
    pub clear: bool,
    pub usage: Option<(DbStats, [u64; 4])>,
    pub apps: Vec<String>,
    /// What agents looked at, the latest first.
    pub reads_by: Vec<carbon_engine::agents::Read>,
    /// Hue, saturation and value while mixing an accent.
    pub mix: [f32; 3],
    /// The interface size under the knob, until it is let go.
    pub sizing: Option<u32>,
    pub update: Update,
    pub checked: Option<chrono::NaiveDateTime>,
    /// Whether the files that read pictures are here, how getting them goes, and a way to stop it.
    pub reads: bool,
    pub reader: Reader,
    pub stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Default for Prefs {
    fn default() -> Self { Prefs { page: Page::Behavior, set: AppSettings::default(), opens: 0, up: false, melt: None, melts: 0, window: None, wake: std::sync::Arc::new(crate::live::Gate::new(false)), query: TextEdit::new(""), sel: 0, point: None, typing: false, shown: false, consent: false, drop: None, record: None, refused: None, rule: None, trim: None, clear: false, usage: None, apps: vec![], reads_by: vec![], mix: [0.5, 0.7, 0.9], sizing: None, update: Update::Idle, checked: None, reads: false, reader: Reader::Idle, stop: Default::default() } }
}

// ---- Accent ----

/// Name, the color as saved (Carbon 0.1's own values), then on dark, its ink, and on light.
pub const ACCENTS: [(&str, &str, u32, u32, u32); 6] = [
    ("Lagoon", "#14B8A6", 0x45d3bd, 0x06231e, 0x0b7a6c), ("Emerald", "#10B981", 0x5fd38a, 0x07230f, 0x2a7d47), ("Periwinkle", "#5B7CFA", 0x93abff, 0x0c1436, 0x4a5fc4),
    ("Amethyst", "#8B5CF6", 0xbca2ff, 0x1d0f3a, 0x7a4fc0), ("Amber", "#F59E0B", 0xefb64a, 0x2a1a02, 0x8d5f0a), ("Rose", "#F43F5E", 0xff93a1, 0x360a11, 0xb93b50),
];
fn rgb(n: u32) -> [u8; 3] { [(n >> 16) as u8, (n >> 8) as u8, n as u8] }
fn color([r, g, b]: [u8; 3]) -> Color { Color::srgb_u8(r, g, b) }
fn bright(c: [u8; 3]) -> f32 {
    let [r, g, b] = c.map(|x| { let x = x as f32 / 255.0; if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) } });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
/// Keeps a color's hue and moves its lightness until it reads clearly on the window: at least 4.5 to 1.
fn readable(c: [u8; 3], light: bool) -> [u8; 3] {
    let [h, mut s, mut v] = crate::sheets::hsv(c);
    for _ in 0..60 {
        let c = crate::sheets::rgb([h, s, v]);
        let l = bright(c) + 0.05;
        if if light { 1.0 / l >= 5.2 } else { l / 0.0563 >= 6.0 } { return c }
        if light { v -= 0.02 } else if v < 1.0 { v = (v + 0.03).min(1.0) } else { s -= 0.03 }
        (s, v) = (s.max(0.0), v.max(0.0));
    }
    crate::sheets::rgb([h, s, v])
}
/// The theme for a look with the chosen accent in it. Lagoon is what the theme was designed with.
pub fn theme(look: Look, accent: &str) -> Theme {
    let mut k = Theme::new(look);
    if accent.is_empty() || accent.eq_ignore_ascii_case(ACCENTS[0].1) { return k }
    let wash = k.accent_wash;
    let (c, ink) = match ACCENTS.iter().find(|a| a.1.eq_ignore_ascii_case(accent)) {
        Some(a) => (rgb(if look.light { a.4 } else { a.2 }), if look.light { [255; 3] } else { rgb(a.3) }),
        None => {
            let Some(c) = crate::sheets::parse(accent) else { return k };
            let c = readable(c, look.light);
            let [h, s, _] = crate::sheets::hsv(c);
            (c, if look.light { [255; 3] } else { crate::sheets::rgb([h, (s * 1.3).min(0.8), 0.16]) })
        }
    };
    let alpha = match (look.light, look.glass) { (false, false) => 0.14, (false, true) => 0.18, (true, false) => 0.11, _ => 0.13 };
    (k.accent, k.accent_ink, k.accent_wash) = (color(c), color(ink), color(c).alpha(alpha));
    let _ = wash;
    k
}

/// How much of the desktop the glass lets through: a little at 0, as much as words can bear at 100. The tint is one
/// even layer over the whole window, and never goes: without it there is no window, only words lying on other words.
pub fn tint(strength: u32) -> f32 { 0.95 - 0.23 * (strength.min(100) as f32 / 100.0).powf(1.15) }
pub fn glassy(mut k: Theme, strength: u32) -> Theme {
    if !k.look.glass { return k }
    let clear = strength.min(100) as f32 / 100.0;
    // 85% halfway: there every word can still be read over a white window and over a black one.
    let a = tint(strength);
    k.win = k.win.alpha(a);
    // The greys come closer to the text as their ground goes.
    let lift = ((0.95 - a) / 0.2).clamp(0.0, 1.0);
    (k.text_2, k.text_3) = (k.text_2.mix(k.text, 0.7 * lift), k.text_3.mix(k.text, 0.6 * lift));
    // The sidebar stands on the window itself, so it only gets a breath of its own.
    k.panel = k.panel.alpha(k.panel.a * (1.0 - 0.7 * clear));
    // What opens over other words is glass as well: what is under it is blurred until nothing in it can be read, and
    // it stays dense enough for its own words over anything.
    k.sheet = k.sheet.alpha(0.90 - 0.16 * clear);
    k.raised = k.raised.alpha(0.90 - 0.16 * clear);
    k
}

// ---- Changes ----

impl Carbon {
    /// Light or dark, solid or glass, as the settings and Windows say.
    pub fn restyle(&mut self) {
        if self.stage { return }
        let set = &self.prefs.set;
        self.look = Look { light: carbon_engine::settings::resolve_effective_theme(&set.theme) == "light", glass: set.window_material != "solid" };
        self.show_snippets = set.show_snippets;
    }
    /// Changes settings, saves them and puts them into effect.
    pub fn change(&mut self, f: impl FnOnce(&mut AppSettings), tx: &mut Tx) {
        let (old, cover) = (self.prefs.set.clone(), self.theme().win.a);
        f(&mut self.prefs.set);
        let new = self.prefs.set.clone();
        if let Some(e) = &self.engine {
            if let Err(why) = e.settings.update(new.clone()) { self.prefs.set = old; return self.say(why, tx) }
            if old.snippet_expansion_enabled != new.snippet_expansion_enabled { carbon_engine::expansion::set_hook_enabled(new.snippet_expansion_enabled) }
        }
        let was = self.look;
        self.restyle();
        if was != self.look { tx.color_motion(rune::Spring::new(0.26, 0.0)) }
        if was.glass != self.look.glass { self.melt(cover) }
        self.settle_settings();
        if old.interface_size != new.interface_size { self.resize_windows() }
    }
    /// Changes the material without it being seen. Windows takes a moment to build its blur, and shows the bare
    /// desktop until then: so every window first closes over it, changes, waits, and only then opens again.
    fn melt(&mut self, cover: f32) {
        use ui::COVER as FULL;
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        let p = &mut self.prefs;
        p.melts += 1;
        p.melt = Some(cover.min(FULL));
        let mine = p.melts;
        std::thread::spawn(move || {
            let frame = |n: u64| std::thread::sleep(std::time::Duration::from_millis(n));
            let step = |go: Box<dyn FnOnce(&mut Carbon) + Send>| window.update(move |s: &mut Carbon, _: &mut Tx| if s.prefs.melts == mine { go(s) });
            if cover < FULL { for n in 1..=8 { frame(16); let at = n as f32 / 8.0; step(Box::new(move |s| s.prefs.melt = Some(cover + (FULL - cover) * at * (2.0 - at)))) } }
            frame(24);
            frame(240);
            for n in 1..=14 {
                frame(16);
                let at = n as f32 / 14.0;
                step(Box::new(move |s| {
                    s.prefs.melt = None;
                    let to = s.theme().win.a.min(FULL);
                    if n < 14 { s.prefs.melt = Some(FULL + (to - FULL) * at * at * (3.0 - 2.0 * at)) }
                    // Solid keeps the material under it until nobody is looking.
                    else if !s.look.glass { s.prefs.melt = Some(FULL); s.let_go() }
                }));
            }
        });
    }
    /// Takes away the material a switch to Solid left behind, once every window is gone from the screen.
    pub fn let_go(&mut self) {
        let away = |s: &Carbon| !s.look.glass && s.prefs.melt == Some(ui::COVER) && !s.shown && !s.lib.shown && !s.prefs.shown;
        let Some(window) = self.engine.as_ref().filter(|_| away(self)).map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(400)); window.update(move |s: &mut Carbon, _: &mut Tx| if away(s) { s.prefs.melt = None }); });
    }
    /// Sets how long and how many clips stay, asking first when that deletes something.
    fn limit(&mut self, to: Limits, tx: &mut Tx) {
        self.prefs.drop = None;
        let gone = self.engine.as_ref().and_then(|e| e.db.would_trim(&to).ok()).unwrap_or(0);
        if gone > 0 { self.prefs.trim = Some((to, gone)); return }
        self.keep_to(to, tx);
    }
    fn keep_to(&mut self, to: Limits, tx: &mut Tx) { self.change(|s| (s.retention_days, s.max_entries, s.retention_by_type) = (to.days, to.clips, to.kinds), tx) }
    pub fn open_settings(&mut self, tx: &mut Tx) {
        let _ = tx;
        if !self.prefs.shown {
            self.prefs.opens += 1;
            self.load_reads();
            // Should the window's first picture never be reported, the card is simply there.
            let (opens, Some(window)) = (self.prefs.opens, self.engine.as_ref().map(|e| e.window.clone())) else { return };
            std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(600)); window.update(move |s: &mut Carbon, _: &mut Tx| if s.prefs.shown && s.prefs.opens == opens { s.prefs.up = true; s.load_usage() }) });
        }
        self.prefs.shown = true;
        self.prefs.wake.set(true);
        self.cancel_trim();
        // Closing only hides the window, so from the second time on it is there at once.
        if let Some(w) = self.prefs.window.as_ref().filter(|w| !w.is_closed()) { w.show(); return w.focus() }
        self.ready_settings(true);
    }
    /// Makes the settings window. It is always the same size, and only opens and closes.
    pub fn ready_settings(&mut self, show: bool) {
        if self.prefs.window.as_ref().is_some_and(|w| !w.is_closed()) { return }
        let Some(e) = &self.engine else { return };
        let mut look = rune::WindowOptions::default();
        look.visible = show;
        let look = look.borderless(true).transparent(true).resizable(false)
            // A tool window has no button on the taskbar, so putting it away leaves nothing behind.
            .windows(|w| w.tool_window(true).undecorated_shadow(false).exclude_from_capture(crate::live::HIDDEN.load(std::sync::atomic::Ordering::SeqCst)));
        let spec = rune::SharedWindowSpec::new("settings", "Carbon settings", crate::live::outer((W, H), self.size()), view).options(look).centered().on_key(window_key)
            .on_focus(|s: &mut Carbon, on, _| if on { s.restyle(); s.prefs.wake.nudge() } else { s.stop_recording() })
            .on_close(|s: &mut Carbon, _| { s.settings_gone(); s.prefs.window = None; s.prefs.wake.nudge() });
        self.prefs.wake.set(show);
        let w = e.window.open_shared_window(spec);
        crate::live::settle(e.window.clone(), w.clone(), false, self.prefs.wake.clone());
        self.prefs.window = Some(w);
    }
    fn settings_gone(&mut self) {
        self.stop_recording();
        self.keep_rule();
        let p = &mut self.prefs;
        (p.drop, p.trim, p.clear, p.shown, p.up, p.consent, p.point, p.typing) = (None, None, false, false, false, false, None, false);
        p.wake.set(false);
        p.query = TextEdit::new("");
    }
    fn close_settings(&mut self, _tx: &mut Tx) {
        self.settings_gone();
        if let Some(w) = &self.prefs.window { w.hide_now() }
        self.let_go();
        self.schedule_trim();
    }
    fn turn_to(&mut self, page: Page) {
        if self.prefs.page == page { return }
        self.stop_recording();
        self.keep_rule();
        let p = &mut self.prefs;
        (p.page, p.drop, p.trim, p.clear, p.refused, p.point) = (page, None, None, false, None, None);
        if matches!(page, Page::Storage | Page::About) { self.load_usage() }
        self.load_reads();
    }
    pub fn load_reads(&mut self) { if self.prefs.page == Page::Privacy && self.engine.is_some() { self.prefs.reads_by = carbon_engine::agents::reads(&carbon_engine::paths::data()) } }
    /// Shows the chosen search result where it lives. `done` ends the search and leaves the setting
    /// marked for a moment.
    fn show_option(&mut self, sel: usize, done: bool, tx: &mut Tx) {
        let hits = found(&self.prefs.query.text);
        let Some(&(page, name)) = hits.get(sel) else { self.prefs.point = None; return };
        self.turn_to(page);
        (self.prefs.sel, self.prefs.point) = (sel, Some(name));
        tx.scroll_center(format!("opt-{name}"));
        if !done { return tx.scroll_into_view(format!("found-{sel}")) }
        self.prefs.query = TextEdit::new("");
        tx.focus("settings", false);
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1800));
            window.update(move |s: &mut Carbon, _: &mut Tx| if s.prefs.query.text.is_empty() && s.prefs.point == Some(name) { s.prefs.point = None });
        });
    }
    /// Counts what is stored. It reads every clip's size, so it never holds a window up.
    fn load_usage(&mut self) {
        let Some(e) = &self.engine else { return };
        let (db, window) = (e.db.clone(), e.window.clone());
        std::thread::spawn(move || {
            let usage = db.get_stats().ok().zip(db.usage().ok());
            window.update(move |s: &mut Carbon, _: &mut Tx| s.prefs.usage = usage);
        });
    }

    // Shortcuts. The old ones let go while new keys are being pressed, or they would answer first.
    fn start_recording(&mut self, which: usize, tx: &mut Tx) {
        (self.prefs.record, self.prefs.refused) = (Some(which), None);
        self.bind(None);
        tx.focus("settings", false);
    }
    /// The keys of shortcut `which` as they are now: the two for all of Windows, then those in Carbon.
    fn combo(&self, which: usize) -> String {
        let set = &self.prefs.set;
        match which { 0 => set.quick_hotkey.clone(), 1 => set.enlarged_hotkey.clone(), n => { let own = OWN[n - 2].1; set.shortcuts.get(own).cloned().unwrap_or_else(|| own.into()) } }
    }
    /// What else already has these keys.
    fn taken(&self, which: usize, combo: &str) -> Option<String> {
        let name = |n: usize| match n { 0 => "Quick overlay", 1 => "Library", n => OWN[n - 2].0 };
        if let Some(n) = (0..OWN.len() + 2).find(|n| *n != which && self.combo(*n) == combo) { return Some(format!("Already used for {}", name(n))) }
        (which > 1 && KEPT.contains(&combo)).then(|| "Carbon needs these keys itself".into())
    }
    fn stop_recording(&mut self) {
        if self.prefs.record.take().is_some() { let keys = [self.prefs.set.quick_hotkey.clone(), self.prefs.set.enlarged_hotkey.clone()]; self.bind(Some(keys)); }
    }
    fn record(&mut self, e: &KeyEvent, tx: &mut Tx) {
        let Some(which) = self.prefs.record else { return };
        if e.key == Key::Escape { return self.stop_recording() }
        let Some(name) = key_name(&e.key) else { return };
        let mods = [(e.mods.ctrl || e.mods.cmd, "Ctrl"), (e.mods.alt, "Alt"), (e.mods.shift, "Shift"), (e.mods.logo, "Win")];
        let solo = matches!(e.key, Key::Function(_)) || which > 1 && (e.key == Key::Delete || e.mods.shift && e.key == Key::Enter);
        if !solo && !(mods[0].0 || mods[1].0 || mods[3].0) { self.prefs.refused = Some((which, "Add Ctrl, Alt or the Windows key".into())); return }
        let combo = mods.iter().filter(|m| m.0).map(|m| m.1).chain([&*name]).collect::<Vec<_>>().join("+");
        if let Some(why) = self.taken(which, &combo) { self.prefs.refused = Some((which, why)); return }
        if which > 1 {
            let own = OWN[which - 2].1;
            self.stop_recording();
            self.prefs.refused = None;
            return self.change(|s| if combo == own { s.shortcuts.remove(own); } else { s.shortcuts.insert(own.into(), combo); }, tx);
        }
        let mut keys = [self.prefs.set.quick_hotkey.clone(), self.prefs.set.enlarged_hotkey.clone()];
        keys[which] = combo;
        match self.bind(Some(keys.clone())) {
            Some((_, why)) => { self.bind(None); self.prefs.refused = Some((which, why)) }
            None => { self.prefs.record = None; self.prefs.refused = None; self.change(|s| [s.quick_hotkey, s.enlarged_hotkey] = keys, tx) }
        }
    }

    /// Puts one shortcut back to what Carbon comes with.
    fn reset_key(&mut self, which: usize, tx: &mut Tx) {
        self.stop_recording();
        if which > 1 {
            let own = OWN[which - 2].1;
            if let Some(why) = self.taken(which, own) { self.prefs.refused = Some((which, why)); return }
            self.prefs.refused = None;
            return self.change(|s| { s.shortcuts.remove(own); }, tx);
        }
        let set = &self.prefs.set;
        let mut keys = [set.quick_hotkey.clone(), set.enlarged_hotkey.clone()];
        keys[which] = own_keys()[which].clone();
        if keys[0] == keys[1] { self.prefs.refused = Some((which, "Already used for the other window".into())); return }
        match self.bind(Some(keys.clone())) {
            Some(refused) => { let old = [self.prefs.set.quick_hotkey.clone(), self.prefs.set.enlarged_hotkey.clone()]; self.bind(Some(old)); self.prefs.refused = Some(refused) }
            None => { self.prefs.refused = None; self.change(|s| [s.quick_hotkey, s.enlarged_hotkey] = keys, tx) }
        }
    }

    // Find and replace rules.
    pub fn edit_rule(&mut self, id: Option<String>, tx: &mut Tx) {
        self.keep_rule();
        let r = id.and_then(|id| self.prefs.set.capture_rules.iter().find(|r| r.id == id).cloned());
        let r = r.unwrap_or_else(|| CaptureRule { id: format!("rule-{}", chrono::Utc::now().timestamp_millis()), name: String::new(), pattern: String::new(), replacement: String::new(), is_regex: false, enabled: true });
        if !self.prefs.set.capture_rules.iter().any(|x| x.id == r.id) { self.prefs.set.capture_rules.push(r.clone()) }
        let sample = if r.pattern.is_empty() { "" } else { sample(&r) };
        self.prefs.rule = Some(Draft { id: r.id, find: TextEdit::new(&r.pattern), with: TextEdit::new(&r.replacement), name: TextEdit::new(&r.name), sample: TextEdit::new(sample), regex: r.is_regex });
        tx.focus("rule-name", false);
    }
    /// Closes the rule being edited. An empty one goes away; one that can't work stays off.
    fn keep_rule(&mut self) {
        let Some(d) = self.prefs.rule.take() else { return };
        let list = &mut self.prefs.set.capture_rules;
        if d.find.text.is_empty() { list.retain(|r| r.id != d.id) } else if let Some(r) = list.iter_mut().find(|r| r.id == d.id) {
            let name = d.name.text.trim();
            (r.name, r.pattern, r.replacement, r.is_regex) = (if name.is_empty() { d.find.text.clone() } else { name.to_owned() }, d.find.text.clone(), d.with.text.clone(), d.regex);
            if d.regex && regex::Regex::new(&r.pattern).is_err() { r.enabled = false }
        }
        if let Some(e) = &self.engine { e.settings.update(self.prefs.set.clone()).ok(); }
    }

    // Files, history and updates. Dialogs and downloads wait on their own thread.
    fn backup(&mut self, tx: &mut Tx) {
        let Some(e) = &self.engine else { return };
        let (db, window) = (e.db.clone(), e.window.clone());
        let _ = tx;
        std::thread::spawn(move || {
            let name = format!("Carbon backup {}.json", chrono::Local::now().format("%Y-%m-%d"));
            let Some(path) = system::ask_file(true, "Export a backup", &name, "Carbon backup", "json") else { return };
            let done = db.export_backup().and_then(|b| { let n = b.total_items; let j = serde_json::to_string_pretty(&b).map_err(|e| e.to_string())?; std::fs::write(&path, j).map(|_| n).map_err(|e| format!("Couldn’t save the backup: {e}")) });
            window.update(move |s: &mut Carbon, tx: &mut Tx| s.say(match done { Ok(n) => format!("Saved {} clips", grouped(n as u64)), Err(why) => why }, tx));
        });
    }
    fn restore(&mut self) {
        let Some(e) = &self.engine else { return };
        let (db, window) = (e.db.clone(), e.window.clone());
        std::thread::spawn(move || {
            let Some(path) = system::ask_file(false, "Restore a backup", "", "Carbon backup", "json") else { return };
            let done = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|j| serde_json::from_str(&j).map_err(|_| "That isn’t a Carbon backup.".to_owned())).and_then(|b| db.import_backup(b, &carbon_engine::paths::data().join("media")));
            carbon_engine::expansion::on_snippets_changed();
            window.update(move |s: &mut Carbon, tx: &mut Tx| { s.reload(); s.load_usage(); s.say(match done { Ok(r) => format!("Restored {} of {} clips", r.imported_count, r.total_in_file), Err(why) => why }, tx) });
        });
    }
    pub fn check_updates(&mut self) {
        let Some(e) = &self.engine else { return };
        if matches!(self.prefs.update, Update::Checking | Update::Fetching(_)) { return }
        let window = e.window.clone();
        self.prefs.update = Update::Checking;
        std::thread::spawn(move || {
            let r = system::latest();
            window.update(move |s: &mut Carbon, _: &mut Tx| {
                s.prefs.checked = Some(chrono::Local::now().naive_local());
                s.prefs.update = match r { Ok(r) if system::newer(&r.version, VERSION) => Update::Found(r), Ok(_) => Update::Latest, Err(why) => Update::Failed(why) };
            });
        });
    }
    /// Gets what reads the words in pictures. It isn't part of the app because most people never need it.
    fn get_reader(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        let Some(e) = &self.engine else { return };
        if matches!(self.prefs.reader, Reader::Fetching { .. }) { return }
        let (window, stop) = (e.window.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        self.prefs.stop = stop.clone();
        self.prefs.reader = Reader::Fetching { done: 0, all: carbon_engine::ocr::SIZE };
        std::thread::spawn(move || {
            let mut last = std::time::Instant::now();
            let r = carbon_engine::ocr::download(&mut |done, all| {
                if last.elapsed().as_millis() > 80 { last = std::time::Instant::now(); window.update(move |s: &mut Carbon, _: &mut Tx| if let Reader::Fetching { .. } = s.prefs.reader { s.prefs.reader = Reader::Fetching { done, all } }) }
                !stop.load(Relaxed)
            });
            let stopped = stop.load(Relaxed);
            window.update(move |s: &mut Carbon, tx: &mut Tx| {
                s.prefs.reads = carbon_engine::ocr::ready();
                s.prefs.reader = match r { Err(why) if !stopped => Reader::Failed(why), _ => Reader::Idle };
                if s.prefs.reads && s.prefs.reader == Reader::Idle { s.change(|x| x.ocr_enabled = true, tx); s.say("Text in images is ready".into(), tx) }
            });
        });
    }
    fn drop_reader(&mut self, tx: &mut Tx) {
        let r = carbon_engine::ocr::remove();
        self.prefs.reads = carbon_engine::ocr::ready();
        if let Err(why) = r { self.say(why, tx) }
    }
    fn install(&mut self) {
        let (Some(e), Update::Found(r)) = (&self.engine, self.prefs.update.clone()) else { return };
        let window = e.window.clone();
        self.prefs.update = Update::Fetching(r.clone());
        std::thread::spawn(move || {
            // The installer closes this copy, replaces it and starts the new one.
            let done = system::fetch(&r).and_then(|f| std::process::Command::new(f).args(["/P", "/R"]).spawn().map_err(|e| format!("The installer didn’t start: {e}")));
            window.update(move |s: &mut Carbon, tx: &mut Tx| match done { Ok(_) => tx.quit(), Err(why) => s.prefs.update = Update::Failed(why) });
        });
    }
    /// Starts mixing an accent from the one in use.
    fn mix_accent(&mut self) {
        self.prefs.mix = crate::sheets::parse(&self.prefs.set.accent_color).map_or([0.5, 0.7, 0.9], crate::sheets::hsv);
        self.prefs.drop = if self.prefs.drop == Some(Drop::Accent) { None } else { Some(Drop::Accent) };
    }
}
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The shortcuts Carbon comes with.
fn own_keys() -> [String; 2] { let s = AppSettings::default(); [s.quick_hotkey, s.enlarged_hotkey] }

/// The shortcuts inside Carbon, by what they do and the keys they come with.
const OWN: [(&str, &str); 31] = [
    ("Paste as plain text", "Ctrl+Enter"), ("Add to paste stack", "Shift+Enter"), ("Copy", "Ctrl+C"), ("All actions for a clip", "Ctrl+K"), ("What is inside a clip", "Ctrl+I"), ("Open a link", "Ctrl+O"), ("Show in folder", "Ctrl+Shift+F"),
    ("Edit", "Ctrl+E"), ("Favorite", "Ctrl+D"), ("Add to collection", "Ctrl+Shift+A"), ("Save as snippet", "Ctrl+Shift+S"), ("Text in an image", "Ctrl+Shift+T"), ("Formatted or raw", "Ctrl+R"), ("Delete", "Delete"),
    ("New snippet or collection", "Ctrl+N"), ("Select every clip", "Ctrl+A"), ("Hide the sidebar", "Ctrl+B"), ("Settings", "Ctrl+Comma"),
    ("Paste as Markdown", "Ctrl+Shift+M"), ("Paste as JSON", "Ctrl+Shift+J"), ("Paste in uppercase", "Ctrl+Shift+U"), ("Paste in lowercase", "Ctrl+Shift+L"),
    ("Paste Base64 encoded", "Ctrl+Shift+E"), ("Paste Base64 decoded", "Ctrl+Shift+B"), ("Paste URL encoded", "Ctrl+Shift+R"), ("Paste URL decoded", "Ctrl+Shift+Y"),
    ("Paste by typing", "Ctrl+Shift+V"), ("Save as a file", "Ctrl+S"), ("Rename", "F2"), ("Show in history", "Ctrl+Shift+H"), ("Remind me", "Ctrl+T"),
];
/// The same by what they are for, as the page shows them.
const PARTS: [(&str, &[&str]); 4] = [
    ("Use a clip", &["Paste as plain text", "Paste by typing", "Add to paste stack", "Copy", "Open a link", "Show in folder", "All actions for a clip"]),
    ("Look and change", &["What is inside a clip", "Text in an image", "Formatted or raw", "Show in history", "Edit", "Rename", "Delete"]),
    ("Keep in order", &["Favorite", "Add to collection", "Save as snippet", "Save as a file", "Remind me", "New snippet or collection", "Select every clip", "Hide the sidebar", "Settings"]),
    ("Paste changed", &["Paste as Markdown", "Paste as JSON", "Paste in uppercase", "Paste in lowercase", "Paste Base64 encoded", "Paste Base64 decoded", "Paste URL encoded", "Paste URL decoded"]),
];
/// Keys that text fields and lists need for themselves.
const KEPT: [&str; 14] = ["Ctrl+V", "Ctrl+X", "Ctrl+Z", "Ctrl+Y", "Ctrl+Shift+Z", "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8", "Ctrl+9"];
fn combo_of(e: &KeyEvent) -> Option<String> {
    let name = key_name(&e.key)?;
    Some([(e.mods.ctrl || e.mods.cmd, "Ctrl"), (e.mods.alt, "Alt"), (e.mods.shift, "Shift"), (e.mods.logo, "Win")].iter().filter(|m| m.0).map(|m| m.1).chain([&*name]).collect::<Vec<_>>().join("+"))
}
/// What a key press means once shortcuts are changed: the new keys become the ones Carbon comes with, and
/// those they replaced mean nothing.
pub fn translate(s: &Carbon, e: &KeyEvent) -> Option<KeyEvent> {
    let changed = &s.prefs.set.shortcuts;
    if changed.is_empty() { return Some(e.clone()) }
    let Some(now) = combo_of(e) else { return Some(e.clone()) };
    let Some((own, _)) = changed.iter().find(|x| *x.1 == now) else { return (!changed.contains_key(&now)).then(|| e.clone()) };
    let (mut key, mut mods) = (Key::Enter, rune::Mods::default());
    for part in own.split('+') {
        match part { "Ctrl" => (mods.ctrl, mods.cmd) = (true, true), "Shift" => mods.shift = true, "Enter" => key = Key::Enter, "Delete" => key = Key::Delete, "Comma" => key = Key::Command(','), x if x.len() > 1 && x.starts_with('F') => key = Key::Function(x[1..].parse().ok()?), x => key = Key::Command(x.chars().next()?.to_ascii_lowercase()) }
    }
    Some(KeyEvent { key, mods })
}
/// Keys of the overlay and the library before anything in them: the settings open from everywhere.
pub fn pressed(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx, rest: impl FnOnce(&mut Carbon, &KeyEvent, &mut Tx) -> bool) -> bool {
    if translate(s, e).is_some_and(|x| (x.mods.ctrl || x.mods.cmd) && (x.key == Key::Command(',') || x.key == Key::Text(",".into()))) { s.open_settings(tx); return true }
    rest(s, e, tx)
}

fn key_name(k: &Key) -> Option<String> {
    Some(match k {
        Key::Command(c) => if *c == ' ' { "Space".into() } else { punctuation(*c)? },
        Key::Text(x) => { let c = x.chars().next()?; if c == ' ' { "Space".into() } else { punctuation(c)? } }
        Key::Function(n) => format!("F{n}"),
        Key::Enter => "Enter".into(), Key::Backspace => "Backspace".into(), Key::Delete => "Delete".into(), Key::Insert => "Insert".into(), Key::Tab => "Tab".into(), Key::Home => "Home".into(), Key::End => "End".into(),
        Key::PageUp => "PageUp".into(), Key::PageDown => "PageDown".into(), Key::Left => "Left".into(), Key::Right => "Right".into(), Key::Up => "Up".into(), Key::Down => "Down".into(),
        _ => return None,
    })
}
fn punctuation(c: char) -> Option<String> {
    if c.is_ascii_alphanumeric() { return Some(c.to_ascii_uppercase().to_string()) }
    Some(match c { '-' | '_' => "Minus", '=' | '+' => "Equal", '[' | '{' => "BracketLeft", ']' | '}' => "BracketRight", '\\' | '|' => "Backslash", ';' | ':' => "Semicolon", '\'' | '"' => "Quote", ',' | '<' => "Comma", '.' | '>' => "Period", '/' | '?' => "Slash", '`' | '~' => "Backquote", _ => return None }.into())
}
pub fn window_key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.prefs.record.is_some() { s.record(e, tx); return true }
    if s.prefs.consent { match e.key { Key::Escape => s.prefs.consent = false, Key::Enter => s.agree(tx), _ => {} } return true }
    match e.key {
        Key::Command('f') => tx.focus("settings-search", false),
        Key::Command('w') => s.close_settings(tx),
        Key::Escape => {
            let p = &mut s.prefs;
            if p.drop.take().is_some() || p.trim.take().is_some() || std::mem::take(&mut p.clear) {} else if p.rule.is_some() { s.keep_rule() } else if !p.query.text.is_empty() { (p.query, p.point) = (TextEdit::new(""), None) } else { s.close_settings(tx) }
        }
        // The page moves with the keys wherever the last press was.
        Key::Down | Key::Up | Key::PageDown | Key::PageUp | Key::Home | Key::End | Key::Text(_) if !s.prefs.typing => {
            let page = format!("page-{}", entry(s.prefs.page).1);
            match &e.key {
                Key::Down | Key::Up => { let by = if e.key == Key::Down { 90.0 } else { -90.0 }; tx.read_scroll_offset(page.clone(), move |_: &mut Carbon, at, tx| if let Some(at) = at { tx.scroll_to(page, 0.0, (at.offset[1] + by).max(0.0)) }) }
                Key::PageDown => tx.scroll_page(page, 1), Key::PageUp => tx.scroll_page(page, -1),
                Key::Home => tx.scroll_to(page, 0.0, 0.0), Key::End => tx.scroll_to_bottom(page),
                Key::Text(x) if x == " " => tx.scroll_page(page, if e.mods.shift { -1 } else { 1 }),
                _ => return false,
            }
        }
        _ => return false,
    }
    true
}

// ---- Parts ----

type Press = Box<dyn Fn(&mut Carbon, &mut Tx)>;
// The setting a search points out, for the parts below that draw it.
thread_local! { static POINT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) } }
/// Names a setting's row so a search can go to it, and marks it while it is pointed out.
fn option(k: &Theme, name: &str, radius: f32, e: El) -> El {
    let e = e.key(format!("opt-{name}"));
    if POINT.get() != Some(name) { return e }
    let out = if radius > 0.0 { -10.0 } else { 0.0 };
    e.child(el().key("pointed").pin(Some(out), Some(out), Some(out), Some(out)).radius(radius).fill(k.select).transition_motion(ui::enter(), ui::enter()))
}
fn titled(k: &Theme, name: &'static str, body: El) -> El { option(k, name, 14.0, col().w_full()).child(label(k, name, None)).child(body) }
fn label(k: &Theme, s: &'static str, right: Option<El>) -> El { hrow().h(28.0).w_full().px(4.0).pb(4.0).justify_between().child(t(s, LABEL, k.text_3)).maybe(right, |e, r| e.child(r)) }
fn card(k: &Theme) -> El { ui::edged(k, col().w_full().radius(11.0).fill(k.card).clip_rounded(11.0), false) }
fn group(k: &Theme, title: &'static str, right: Option<El>, rows: Vec<El>) -> El { option(k, title, 14.0, col().w_full()).child(label(k, title, right)).child(card(k).py(5.0).children(rows)) }
/// A setting: its name and what sets it, on one line, with nothing between it and the next. `art` is for things that
/// have a face of their own, like an app; `now` says how something is going while that matters.
fn line(k: &Theme, art: Option<El>, title: impl Into<String>, now: Option<String>, ctl: El) -> El {
    let title = title.into();
    option(k, &title, 0.0, hrow().w_full().min_h(LINE).pl(14.0).pr(14.0).gap(12.0)).maybe(art, |e, a| e.child(hrow().size(fit(LINE, 18.0), fit(LINE, 18.0)).justify_center().child(a)))
        .child(t(title, BODY, k.text).truncate().grow(1.0).shrink().min_w(0.0)).maybe(now, |e, s| e.child(t(s, SMALL, k.text_3).truncate().max_w(360.0))).child(ctl)
}
const LINE: f32 = 36.0;
/// The usual one. What its name leaves open is said when the pointer rests on it.
fn plain(k: &Theme, title: &'static str, more: &'static str, ctl: El) -> El { let e = line(k, None, title, None, ctl); if more.is_empty() { e } else { e.help(more) } }
fn toggle(k: &Theme, name: &'static str, on: bool, f: fn(&mut AppSettings) -> &mut bool) -> El {
    ui::switch(k, on).key(name).label(name).on_press(move |s: &mut Carbon, tx: &mut Tx| s.change(|x| { let v = f(x); *v = !*v }, tx))
}
fn quiet(k: &Theme, name: &'static str, bad: bool, go: impl Fn(&mut Carbon, &mut Tx) + 'static) -> El {
    hrow().key(name).role("button").label(name).h(ui::tall(26.0)).paint_contained_self().px(10.0).radius(7.0).justify_center().lifted(k).child(t(name, SMALL, if bad { k.danger } else { k.text })).on_press(go)
}
/// A word with an icon at the right end of a group's title.
fn link(k: &Theme, id: &'static str, i: &'static Icon, name: &'static str, first: bool, go: impl Fn(&mut Carbon, &mut Tx) + 'static) -> El {
    let (a, b) = (ic(i, fit(24.0, 11.2), k.text), t(name, SMALL, k.text));
    let e = hrow().key(id).role("button").label(name).h(24.0).px(6.0).mr(-6.0).gap(6.0).radius(7.0).hover_fill(k.fill);
    if first { e.child(a).child(b) } else { e.child(b).child(a) }.on_press(go)
}
fn drop(k: &Theme, which: Drop, number: String, unit: &'static str) -> El {
    hrow().key(format!("drop-{which:?}")).role("combobox").label(format!("{number} {unit}")).h(ui::tall(26.0)).paint_contained_self().min_w(96.0).pl(10.0).pr(7.0).gap(4.0).radius(7.0).lifted(k)
        .child(t(number, SMALL, k.text)).child(t(unit, sans(12.0, 400.0, 20.0), k.text_2).grow(1.0)).child(ic(&i::ARROW_DOWN01, fit(26.0, 10.4), k.text_3)).press_on_down()
        .on_press(move |s: &mut Carbon| { let p = &mut s.prefs; (p.drop, p.trim) = (if p.drop == Some(which) { None } else { Some(which) }, None) })
}
/// The list under a value. It hangs off the button's key, over everything else in the window.
fn choices(s: &Carbon, k: &Theme, which: Drop, w: f32, rows: Vec<(String, bool, Press)>) -> El {
    let tall = rows.len() as f32 * 28.0;
    let list = rows.into_iter().enumerate().fold(col().w_full(), |e, (n, (name, on, go))| e.child(ui::hot(s, k, "choice-mark", n, hrow().key(format!("choice-{n}")).role("option").label(name.clone()).h(28.0).w_full().pl(9.0).pr(8.0).gap(8.0).radius(7.0))
        .child(t(name, BODY, k.text).grow(1.0).shrink().min_w(0.0).truncate()).maybe(on.then_some(()), |e, _| e.child(ic(&i::TICK02, fit(28.0, 12.0), k.text)))
        .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.prefs.drop = None; go(s, tx) })));
    pop(k, which, w, tall.min(280.0) + 12.0).child(ui::scrolls(k, col().key("choices").pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)), list))
}
fn pop(k: &Theme, which: Drop, w: f32, h: f32) -> El {
    ui::popping(el().key("drop-list"), (1.0, 0.0)).role("listbox").size(w, h).radius(12.0).hit().shadow_outside().box_shadow(ui::drop(18.0, 40.0, -10.0, k.shadow))
        .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0))).anchored(format!("drop-{which:?}"), Side::Bottom, Align::End, 6.0).anchored_in("settings")
}
const ROW: f32 = 32.0;
const SMALL: rune::TextStyle = sans(12.0, 450.0, 20.0);
fn icon_tile([r, g, b]: [u8; 3], i: &'static Icon) -> El {
    let mix = |to: u8, a: f32| { let m = |c: u8| (c as f32 + (to as f32 - c as f32) * a).round() as u8; Color::srgb_u8(m(r), m(g), m(b)) };
    let size = fit(ROW, 20.0);
    hrow().size(size, size).radius(5.6).justify_center().linear_gradient(ui::DOWN, [(0.0, mix(255, 0.10)), (1.0, mix(0, 0.08))]).child(ic(i, fit(size, 12.0), Color::WHITE))
}

// ---- Window ----

pub fn view(s: &Carbon, cx: &mut Cx<Carbon>) -> El {
    ui::begin(s, cx);
    let up = s.prefs.up || s.stage || s.engine.is_none();
    // Asked for in this window and once it is on the screen: what another window changes is shown here without moving.
    let begin = (!up && s.prefs.shown).then(|| el().key(format!("opening-{}", s.prefs.opens)).size(1.0, 1.0).on_mount(|_: &mut Carbon, tx: &mut Tx| tx.after_presented(|s: &mut Carbon, _, tx: &mut Tx| if s.prefs.shown && !s.prefs.up { s.prefs.up = true; tx.animated() })));
    let (size, full) = crate::library::inner(s, cx, (W, H));
    let [x, top, _] = if full { [0.0; 3] } else { crate::overlay::MARGIN };
    // The page is there all along, also while the window is hidden, so opening it has nothing to build and only this to move.
    let grow: rune::Anim = if up { rune::Spring::new(0.32, 0.26).into() } else { rune::Anim::INSTANT };
    let fade: rune::Anim = if up { rune::Curve::tween(0.10, rune::Easing::EASE_OUT).into() } else { rune::Anim::INSTANT };
    // It isn't resized on the way: Windows would have to cut its glass to a new size for every picture.
    let card = window(s, size, full).absolute(x, top).key("settings-card")
        .offset(0.0, if up { 0.0 } else { 26.0 }).offset_motion(grow).opacity(if up { 1.0 } else { 0.0 }).opacity_motion(fade);
    el().w_full().h_full().child(card).maybe(begin, |e, b| e.child(b))
}
pub fn window(s: &Carbon, (w, h): (f32, f32), full: bool) -> El {
    let k = &s.theme();
    let p = &s.prefs;
    let name = entry(p.page).1;
    POINT.set(p.point);
    let body = match p.page { Page::Appearance => appearance(s, k), Page::Shortcuts => shortcuts(s, k), Page::Behavior => behavior(s, k), Page::Rules => rules(s, k), Page::Privacy => privacy(s, k), Page::Storage => storage(s, k), Page::About => about(s, k) };
    let page = body.into_iter().fold(col().w_full().shrink_by(0.0).pt(2.0).px(20.0).pb(20.0).gap(16.0), |e, x| e.child(x));
    let inside = el().key("settings").focusable(true).w_full().h_full()
        .child(sidebar(s, k))
        .child(hrow().key("title").window_drag().pin(Some(LEFT), Some(0.0), Some(0.0), None).h(TOP).pl(24.0).pr(12.0).justify_between().child(t(name, HEAD, k.text).key(format!("name-{name}")).transition_motion(ui::enter(), rune::Anim::INSTANT)).child(crate::library::cross(k, |s, tx| s.close_settings(tx))))
        .child(ui::scrolls(k, col().key(format!("page-{name}")).pin(Some(LEFT), Some(TOP), Some(0.0), Some(0.0)), ui::rising(page.key(format!("inside-{name}")))))
        // A press anywhere else closes an open list.
        .maybe(p.drop, |e, _| e.child(ui::backdrop(|s, _| s.prefs.drop = None)))
        .maybe(p.drop, |e, d| e.child(open_drop(s, k, d)))
        .maybe(p.consent.then(|| crate::sheets::consent(k, (w - 2.0, h - 2.0))), |e, x| e.child(x))
        .maybe(s.note.as_ref().filter(|_| !s.shown && !s.lib.shown || s.stage || p.shown), |e, (words, _)| e.child(crate::overlay::note(s, k, words, 14.0)));
    // Its own switch is on it, so it has the material from the start.
    let kept = Theme { win: k.win.alpha(k.win.a.min(ui::COVER)), ..k.clone() };
    crate::library::frame(s, if s.stage { k } else { &kept }, (w, h), full, true, inside)
}
fn sidebar(s: &Carbon, k: &Theme) -> El {
    let k = &ui::on_side(k);
    let p = &s.prefs;
    let searching = !p.query.text.trim().is_empty();
    let hits = found(&p.query.text);
    let count = hits.len();
    let sel = p.sel.min(count.saturating_sub(1));
    let search = hrow().paint_contained_self().key("settings-find").h(30.0).pl(8.0).pr(6.0).mb(6.0).gap(7.0).radius(8.0).fill(k.fill).child(ic(&i::SEARCH01, fit(30.0, 13.6), k.text_2))
        .child(text_input(&p.query, BODY).key("settings-search").label("Search settings").single_line().grow(1.0).min_w(0.0).color(k.text).placeholder("Search", k.text_3).caret(k.accent, k.accent_wash)
            .on_edit(|s: &mut Carbon| &mut s.prefs.query).on_focus_change(|s: &mut Carbon, on, _| s.prefs.typing = on).on_input_change(|s: &mut Carbon, tx: &mut Tx| s.show_option(0, false, tx))
            .on_input_key(move |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| {
                match e.key {
                    Key::Enter if count > 0 => s.show_option(sel, true, tx),
                    Key::Down if count > 0 => s.show_option((sel + 1) % count, false, tx),
                    Key::Up if count > 0 => s.show_option((sel + count - 1) % count, false, tx),
                    _ => return false,
                }
                true
            }))
        // The hint makes way as soon as the field is in use.
        .maybe((!p.typing && !searching).then_some(()), |e, _| e.child(ui::keys(k, &["Ctrl", "F"], false)))
        .maybe(searching.then_some(()), |e, _| e.child(hrow().key("search-clear").role("button").label("Clear search").size(fit(30.0, 18.0), fit(30.0, 18.0)).radius(5.0).justify_center().hover_fill(k.select).child(ic(&i::CANCEL01, 10.0, k.text_2)).on_press(|s: &mut Carbon, tx: &mut Tx| { (s.prefs.query, s.prefs.point) = (TextEdit::new(""), None); tx.focus("settings-search", false) })));
    let side = el().key("settings-side").pin(Some(7.0), Some(7.0), None, Some(7.0)).w(LEFT - 8.0);
    let side = ui::slab(k, side, 12.0);
    let list = if searching {
        if hits.is_empty() { col().key("found").w_full().px(10.0).pt(8.0).child(t("No settings match", BODY, k.text_2)) } else {
            hits.into_iter().enumerate().fold(col().key("found").role("listbox").w_full().gap(2.0), |e, (n, (page, name))| {
                let &(_, place, icon, tint) = entry(page);
                let row = hrow().key(format!("found-{n}")).role("option").label(name).help(name).w_full().h(44.0).px(8.0).gap(9.0).radius(8.0);
                let row = { let row = row.child(ui::glide(n == sel, "found-row", 8.0, k.select)); if n == sel { row } else { row.hover_fill(k.fill) } };
                e.child(row.child(icon_tile(tint, icon)).child(col().grow(1.0).shrink().min_w(0.0).child(hrow().w_full().h(20.0).child(crate::overlay::name(k, name, &p.query.text, BODY_M))).child(t(place, sans(12.0, 400.0, 16.0), k.text_2)))
                    .on_press(move |s: &mut Carbon, tx: &mut Tx| s.show_option(n, true, tx)))
            })
        }
    } else {
        PAGES.iter().fold(col().key("settings-pages").role("tablist").w_full(), |e, (name, pages)| {
            let e = e.child(hrow().h(26.0).mt(if *name == "App" { 0.0 } else { 10.0 }).px(8.0).child(t(*name, LABEL, k.text_3)));
            pages.iter().fold(e, |e, &(page, name, icon, tint)| {
                let on = page == p.page;
                let r = hrow().key(name).role("tab").label(name).h(ROW).mb(1.6).w_full().px(7.0).gap(9.0).radius(8.0).press_on_down();
                let r = { let r = r.child(ui::glide_up(k, on, "settings-row", 8.0)); if on { r } else { r.hover_fill(k.fill) } };
                e.child(r.child(icon_tile(tint, icon)).child(t(name, if on { BODY_S } else { BODY }, if on { k.text } else { k.text_2 })).on_press(move |s: &mut Carbon| s.turn_to(page)))
            })
        })
    };
    side.child(col().pin(Some(8.0), Some(8.0), Some(8.0), Some(0.0)).child(search).child(ui::scrolls(k, col().key("settings-list").w_full().grow(1.0).min_h(0.0), list.pb(8.0))))
}
fn open_drop(s: &Carbon, k: &Theme, d: Drop) -> El {
    let set = &s.prefs.set;
    match d {
        Drop::Days => choices(s, k, d, 150.0, [7, 14, 30, 60, 90, 180, 365, 0].map(|n| (span(n), n == set.retention_days, Box::new(move |s: &mut Carbon, tx: &mut Tx| { let to = Limits { days: n, ..s.prefs.set.limits() }; s.limit(to, tx) }) as Press)).into()),
        Drop::Clips => choices(s, k, d, 150.0, [500, 1000, 2500, 5000, 10_000, 25_000, 0].map(|n| (if n == 0 { "No limit".into() } else { grouped(n as u64) }, n == set.max_entries, Box::new(move |s: &mut Carbon, tx: &mut Tx| { let to = Limits { clips: n, ..s.prefs.set.limits() }; s.limit(to, tx) }) as Press)).into()),
        Drop::Image => choices(s, k, d, 130.0, [5, 10, 20, 50, 100].map(|n| (format!("{n} MB"), n == set.image_size_limit_mb, Box::new(move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.image_size_limit_mb = n, tx)) as Press)).into()),
        Drop::Apps => {
            let list: Vec<_> = s.prefs.apps.iter().filter(|a| !set.ignore_apps.iter().any(|x| x.eq_ignore_ascii_case(a))).cloned().collect();
            choices(s, k, d, 230.0, list.into_iter().map(|a| (crate::overlay::app_name(&a), false, Box::new(move |s: &mut Carbon, tx: &mut Tx| { let a = a.clone(); s.change(|x| x.ignore_apps.push(a), tx) }) as Press)).collect())
        }
        Drop::Fits => {
            let list: Vec<_> = s.prefs.apps.iter().filter(|a| !set.paste_by_app.contains_key(&a.to_lowercase())).cloned().collect();
            choices(s, k, d, 230.0, list.into_iter().map(|a| (crate::overlay::app_name(&a), false, Box::new(move |s: &mut Carbon, tx: &mut Tx| {
                let a = a.to_lowercase();
                s.change(|x| { x.paste_by_app.insert(a.clone(), "original".into()); }, tx);
                s.prefs.drop = s.prefs.set.paste_by_app.keys().position(|x| *x == a).map(Drop::Fit);
            }) as Press)).collect())
        }
        Drop::Fit(n) => {
            let Some((app, now)) = set.paste_by_app.iter().nth(n) else { return el() };
            choices(s, k, d, 170.0, WAYS.map(|(id, name)| { let app = app.clone(); (name.to_owned(), now == id, Box::new(move |s: &mut Carbon, tx: &mut Tx| { let app = app.clone(); s.change(|x| { x.paste_by_app.insert(app, id.into()); }, tx) }) as Press) }).into())
        }
        Drop::Accent => mixer(s, k),
        // It starts with what holds for everything, and its own list opens to change that.
        Drop::Types => choices(s, k, d, 150.0, Kind::ALL.into_iter().filter(|x| !set.retention_by_type.contains_key(x.id())).map(|x| (several(x).into(), false, Box::new(move |s: &mut Carbon, tx: &mut Tx| {
            s.change(|p| { p.retention_by_type.insert(x.id().into(), p.retention_days); }, tx);
            s.prefs.drop = Some(Drop::Type(x));
        }) as Press)).collect()),
        Drop::Type(x) => { let now = set.retention_by_type.get(x.id()).copied(); choices(s, k, d, 150.0, [1, 7, 14, 30, 60, 90, 180, 365, 0].map(|n| (span(n), Some(n) == now, Box::new(move |s: &mut Carbon, tx: &mut Tx| { let mut to = s.prefs.set.limits(); to.kinds.insert(x.id().into(), n); s.limit(to, tx) }) as Press)).into()) }
    }
}
/// How clips can arrive in an app, whatever they are.
const WAYS: [(&str, &str); 4] = [("original", "As copied"), ("plain", "Plain text"), ("markdown", "Markdown"), ("path", "Pictures as paths")];
/// A type as the settings speak of all its clips.
fn several(x: Kind) -> &'static str { match x { Kind::Text => "Text", Kind::Code => "Code", Kind::Rich => "Rich text", Kind::Image => "Images", Kind::File => "Files", Kind::Link => "Links", Kind::Email => "Emails", Kind::Color => "Colors" } }
fn span(days: u32) -> String { match days { 0 => "Forever".into(), 1 => "1 day".into(), 365 => "1 year".into(), n => format!("{n} days") } }

// ---- Appearance ----

struct Mini { bg: Color, glass: Color, tx: Color, lo: Color, se: Color, edge: Color, accent: Color }
fn mini(k: &Theme, light: bool) -> Mini {
    let a = |on: Color, a: f32| on.alpha(a);
    let accent = theme(Look { light, glass: false }, &accent_of(k)).accent;
    if light { Mini { bg: Color::srgb_u8(251, 251, 250), glass: a(Color::WHITE, 0.56), tx: a(Color::BLACK, 0.70), lo: a(Color::BLACK, 0.20), se: a(Color::BLACK, 0.09), edge: a(Color::BLACK, 0.12), accent } }
    else { Mini { bg: Color::srgb_u8(21, 21, 21), glass: Color::srgb_u8(20, 20, 20).alpha(0.50), tx: a(Color::WHITE, 0.72), lo: a(Color::WHITE, 0.20), se: a(Color::WHITE, 0.12), edge: a(Color::WHITE, 0.18), accent } }
}
thread_local! { static ACCENT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) } }
fn accent_of(_: &Theme) -> String { ACCENT.with(|a| a.borrow().clone()) }
fn bar(w: f32, h: f32, c: Color) -> El { el().size(w, h).radius(h / 2.0).fill(c) }
fn wall(s: &Carbon, light: bool) -> El {
    let e = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(if light { Color::srgb_u8(222, 222, 222) } else { Color::srgb_u8(14, 14, 14) });
    match &s.walls[light as usize] { Some(w) => e.pixels_fit(w.pixels(), SurfaceFit::Fill), None => e }
}
/// A tiny Carbon window, drawn with the same colors as the real one.
fn mini_win(m: &Mini, glass: bool) -> El {
    let rows = [34.0, 26.0, 30.0].iter().enumerate().fold(col().grow(1.0).min_w(0.0).gap(2.0), |e, (n, w)| {
        let on = n == 0;
        e.child(hrow().h(9.0).px(3.0).gap(3.0).radius(2.5).fill(if on { m.se } else { Color::TRANSPARENT }).child(el().size(4.0, 4.0).radius(1.5).fill(m.lo)).child(bar(w * 0.62, 2.5, if on { m.tx } else { m.lo })))
    });
    let e = el().radius(6.0).fill(if glass { m.glass } else { m.bg }).border(1.0, m.edge).box_shadow(ui::drop(8.0, 16.0, -4.0, Color::BLACK.alpha(0.45)));
    let e = if glass { e.backdrop_blur(rune::BackdropBlur::new(5.0)) } else { e };
    e.child(col().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(hrow().h(13.0).px(6.0).gap(4.0).child(bar(3.0, 3.0, m.tx)).child(bar(20.0, 2.5, m.lo)))
        .child(row().w_full().px(4.0).gap(4.0).items_start().child(rows).child(el().w_frac(0.42).h(26.0).radius(3.0).fill(m.se))))
        .child(el().pin(None, None, Some(4.0), Some(4.0)).size(18.0, 7.0).radius(4.0).fill(m.se).child(el().pin(None, Some(1.5), Some(1.5), None).size(6.0, 4.0).radius(2.0).fill(m.accent)))
}
fn centred(e: El) -> El { e.pin(None, None, None, None).left_frac(0.17).top_frac(0.20).w_frac(0.66).h_frac(0.62) }
fn pick(k: &Theme, name: &'static str, on: bool, h: f32, inner: Vec<El>, go: impl Fn(&mut Carbon, &mut Tx) + 'static) -> El {
    let frame = el().w_full().h(h).radius(12.0).padding(3.0).border(if on { 2.0 } else { 1.0 }, if on { k.text } else { k.edge })
        .child(el().w_full().h_full().radius(9.0).clip_rounded(9.0).children(inner));
    col().key(name).role("radio").label(name).grow(1.0).flex_basis(0.0).min_w(0.0).gap(8.0).items_center().child(frame).child(t(name, if on { BODY_S } else { BODY }, if on { k.text } else { k.text_2 })).on_press(go)
}
/// One half of the "System" picture: the left or right side of a whole one.
fn half(s: &Carbon, k: &Theme, light: bool) -> El {
    let e = el().clip_rounded(0.0).pin(if light { Some(0.0) } else { None }, Some(0.0), if light { None } else { Some(0.0) }, Some(0.0)).w_frac(0.5);
    let whole = el().pin(if light { Some(0.0) } else { None }, Some(0.0), if light { None } else { Some(0.0) }, Some(0.0)).w_frac(2.0);
    e.child(whole.child(wall(s, light)).child(centred(mini_win(&mini(k, light), false))))
}
fn place(s: &Carbon, k: &Theme, at: &'static str) -> Vec<El> {
    let (light, glass) = (k.look.light, k.look.glass);
    let m = &mini(k, light);
    let lines = [0.70, 0.58, 0.64, 0.46].iter().enumerate().fold(col().w_full().gap(6.0), |e, (n, w)| {
        let here = n == 1 && at == "caret";
        e.child(hrow().w_full().h(3.0).gap(3.0).child(el().w_frac(if here { 0.22 } else { *w }).h(3.0).radius(1.5).fill(m.lo)).maybe(here.then_some(()), |e, _| e.child(el().size(1.5, 10.0).my(-3.5).radius(1.0).fill(m.accent))))
    });
    let page = el().pin(None, None, None, Some(0.0)).left_frac(0.09).top_frac(0.12).w_frac(0.82).h_frac(1.0).radius(7.0).fill(m.bg).border(1.0, m.edge).px(14.0).pt(13.0).child(lines);
    let (x, y) = match at { "caret" => (0.26, 0.42), "cursor" => (0.52, 0.38), _ => (0.31, 0.30) };
    let mut v = vec![wall(s, light), page, mini_win(m, glass).pin(None, None, None, None).left_frac(x).top_frac(y).size(86.0, 50.0)];
    if at == "cursor" {
        let art = rune::OwnedIcon::svg("tiny-pointer", r##"<svg viewBox="0 0 13 15"><path d="M1.2 1l10 7.6-4.7.7-2.5 4.2z" fill="#ffffff" stroke="#000000" stroke-width="1" stroke-linejoin="round"/></svg>"##);
        v.push(rune::icon(art, 14.0).pin(None, None, None, None).left_frac(0.47).top_frac(0.28));
    }
    v
}
fn appearance(s: &Carbon, k: &Theme) -> Vec<El> {
    let set = &s.prefs.set;
    ACCENT.with(|a| *a.borrow_mut() = set.accent_color.clone());
    let (light, glass) = (k.look.light, k.look.glass);
    let theme_is = |name: &'static str| move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.theme = name.into(), tx);
    let made_of = |name: &'static str| move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.window_material = name.into(), tx);
    let opens = |name: &'static str| move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.overlay_position = name.into(), tx);
    let whole = |light, glass| vec![wall(s, light), centred(mini_win(&mini(k, light), glass))];
    let themes = hrow().w_full().gap(12.0).child(pick(k, "System", set.theme == "system", 84.0, vec![half(s, k, true), half(s, k, false)], theme_is("system")))
        .child(pick(k, "Light", set.theme == "light", 84.0, whole(true, false), theme_is("light"))).child(pick(k, "Dark", set.theme == "dark", 84.0, whole(false, false), theme_is("dark")));
    let materials = hrow().w_full().gap(12.0).child(pick(k, "Solid", !glass, 84.0, whole(light, false), made_of("solid"))).child(pick(k, "Glass", glass, 84.0, whole(light, true), made_of("acrylic")));
    let places = [("Center of the screen", "center"), ("Text caret", "caret"), ("Mouse pointer", "cursor")].into_iter().fold(hrow().w_full().gap(12.0), |e, (name, id)| e.child(pick(k, name, set.overlay_position == id, 112.0, place(s, k, id), opens(id))));
    let own = !ACCENTS.iter().any(|a| a.1.eq_ignore_ascii_case(&set.accent_color));
    let ring = |e: El, on: bool| hrow().size(24.0, 24.0).radius(12.0).justify_center().border(1.6, if on { k.text } else { Color::TRANSPARENT }).child(e);
    let dots = ACCENTS.iter().fold(hrow().gap(7.0), |e, a| {
        let on = a.1.eq_ignore_ascii_case(&set.accent_color);
        e.child(ring(el().size(16.0, 16.0).radius(8.0).fill(color(rgb(if light { a.4 } else { a.2 }))), on).key(a.0).role("radio").label(a.0).help(a.0).on_press(move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.accent_color = a.1.into(), tx)))
    }).child(el().size(1.0, 16.0).mx(2.0).fill(k.line)).child({
        let wheel = el().size(24.0, 24.0).radius(12.0).linear_gradient(ui::RIGHT, ui::hue_stops());
        let hole = hrow().pin(Some(4.0), Some(4.0), None, None).size(16.0, 16.0).radius(8.0).justify_center().fill(if own { k.accent } else { k.sheet.alpha(1.0) }).child(ic(&i::COLOR_PICKER, 9.6, if own { k.accent_ink } else { k.text }));
        wheel.child(hole).key(format!("drop-{:?}", Drop::Accent)).role("button").label("Mix a color").help("Mix a color").on_press(|s: &mut Carbon| s.mix_accent())
    });
    // Only glass has these. Every window, and the picture over them, follows while they move.
    let knob = |art: &'static Icon, name: &'static str, id: &'static str, v: u32, of: fn(&mut AppSettings) -> &mut u32| hrow().w_full().h(LINE).px(14.0).gap(10.0).child(ic(art, fit(LINE, 14.0), k.text_2)).child(t(name, BODY, k.text)).child(el().grow(1.0))
        .child(ui::slider(k, id, name, 440.0, v.min(100) as f32 / 100.0, move |s, at, up, tx| {
            let v = (at * 100.0).round() as u32;
            if up { s.change(|x| *of(x) = v, tx) } else { *of(&mut s.prefs.set) = v }
        })).child(t(format!("{}%", v.min(100)), rune::TextStyle { features: "'tnum' 1", ..SMALL }, k.text).w(38.0).align(Align::End));
    let strength = col().w_full().py(5.0).child(knob(&i::DROPLET, "Clear", "glass-strength", set.glass_strength, |x| &mut x.glass_strength)).child(knob(&i::BLUR, "Blur", "glass-blur", set.glass_blur, |x| &mut x.glass_blur));
    // Everything in every window grows together, words, icons and spaces.
    let mut details = vec![plain(k, "Accent", "", dots)];
    let far = set.scroll_speed.clamp(50, 200);
    let scroll = hrow().gap(12.0).child(ui::slider(k, "scroll-speed", "Scroll speed", 180.0, (far - 50) as f32 / 150.0, |s, at, up, tx| {
        let v = 50 + (at * 15.0).round() as u32 * 10;
        if up { s.change(|x| x.scroll_speed = v, tx) } else { s.prefs.set.scroll_speed = v }
    })).child(t(format!("{far}%"), rune::TextStyle { features: "'tnum' 1", ..SMALL }, k.text).w(38.0).align(Align::End));
    // The sidebar of this very window follows while it moves, so it is its own picture.
    let side = set.sidebar_strength.min(100);
    let side = hrow().gap(12.0).child(ui::slider(k, "sidebar-strength", "Sidebar", 180.0, side as f32 / 100.0, |s, at, up, tx| {
        // The look it was designed with is easy to find again.
        let v = (at * 100.0).round() as u32;
        let v = if v.abs_diff(50) <= 2 { 50 } else { v };
        if up { s.change(|x| x.sidebar_strength = v, tx) } else { s.prefs.set.sidebar_strength = v }
    })).child(t(format!("{side}%"), rune::TextStyle { features: "'tnum' 1", ..SMALL }, k.text).w(38.0).align(Align::End));
    details.push(plain(k, "Sidebar", "How much it stands out from the window", side));
    details.push(plain(k, "Scroll speed", "For two fingers and the wheel", scroll));
    details.push(plain(k, "Reduce motion", "Nothing slides or grows, in every window", toggle(k, "Reduce motion", set.reduce_motion, |x| &mut x.reduce_motion)));
    let mut all = vec![
        row().w_full().gap(20.0).items_start().child(col().grow(3.12).flex_basis(0.0).min_w(0.0).child(titled(k, "Theme", themes))).child(col().grow(2.0).flex_basis(0.0).min_w(0.0).child(titled(k, "Material", materials))),
        titled(k, "Interface size", interface(s, k)),
        titled(k, "Overlay opens at", places),
        group(k, "Details", None, details),
    ];
    if glass { all.insert(1, titled(k, "Glass", card(k).child(through(s, k)).child(strength))) }
    all
}
/// The glass under the knobs, over a dark window, a picture and a light window: what it has to stay readable on.
fn through(s: &Carbon, k: &Theme) -> El {
    let win = glassy(theme(k.look, &s.prefs.set.accent_color), s.prefs.set.glass_strength).win;
    let part = |n: usize, e: El| e.pin(None, Some(0.0), None, Some(0.0)).left_frac(n as f32 / 3.0).w_frac(1.0 / 3.0);
    let page = |n: usize, light: bool| {
        let (ground, ink) = if light { (Color::srgb_u8(252, 252, 252), Color::srgb_u8(60, 60, 60)) } else { (Color::srgb_u8(8, 8, 8), Color::srgb_u8(214, 214, 214)) };
        part(n, col()).fill(ground).px(20.0).pt(16.0).gap(11.0).children([0.86, 0.62, 0.74, 0.48, 0.80, 0.56, 0.70, 0.40].map(|w| el().w_frac(w).h(5.0).radius(2.5).fill(ink)))
    };
    // An evening sky, from its blue side to its warm one.
    const SKY: [(f32, [u8; 3]); 4] = [(0.0, [24, 78, 158]), (0.42, [46, 138, 176]), (0.72, [238, 164, 96]), (1.0, [226, 92, 58])];
    let of = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    let picture = part(1, el().clip_rounded(0.0)).linear_gradient(ui::RIGHT, SKY.map(|(at, c)| (at, of(c))))
        .child(el().pin(None, Some(18.0), None, None).left_frac(0.70).size(34.0, 34.0).radius(17.0).fill(Color::srgb_u8(255, 226, 170)))
        .child(el().pin(None, None, None, Some(-84.0)).left_frac(-0.30).w_frac(1.0).h(130.0).radius(65.0).fill(Color::srgb_u8(16, 44, 66)))
        .child(el().pin(None, None, None, Some(-96.0)).left_frac(0.35).w_frac(1.0).h(130.0).radius(65.0).fill(Color::srgb_u8(28, 34, 52)));
    let row = |n: usize, art: &'static Icon, name: &'static str, age: &'static str| hrow().h(34.0).px(9.0).gap(10.0).radius(9.0).fill(if n == 0 { k.select } else { Color::TRANSPARENT })
        .child(ic(art, fit(34.0, 15.0), k.text_2)).child(t(name, if n == 0 { BODY_M } else { BODY }, k.text).grow(1.0)).child(t(age, sans(11.0, 400.0, 20.0), k.text_3));
    let whole = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(16.0);
    let sample = ui::edged(k, col().key("glass-sample").radius(16.0), false).shadow_outside().box_shadow(ui::drop(14.0, 34.0, -8.0, k.shadow))
        .child(whole().backdrop_blur(rune::BackdropBlur::new(26.0).saturate(ui::VIVID)).opacity(ui::haze(s.prefs.set.glass_blur, s.prefs.set.glass_strength)).instant_changes()).child(whole().fill(win).instant_changes())
        .child(hrow().h(40.0).px(16.0).gap(9.0).child(ic(&i::SEARCH01_BOLD, fit(40.0, 14.0), k.text_2)).child(t("Search clips", BODY, k.text_3)))
        .child(col().w_full().px(8.0).child(row(0, &i::TEXT, "Notes from Thursday", "now")).child(row(1, &i::LINK04, "github.com/anomalyco/rune", "4m")).child(row(2, &i::IMAGE02, "Harbour at dusk.png", "2h")));
    el().w_full().h(196.0).clip_rounded(0.0).child(page(0, false)).child(picture).child(page(2, true))
        .child(sample.pin(None, Some(20.0), None, Some(20.0)).left_frac(0.10).w_frac(0.80))
}
/// How large everything is: the overlay as it will be, then the slider that makes it so. The windows
/// follow when the knob is let go; while it moves, only the picture does.
fn interface(s: &Carbon, k: &Theme) -> El {
    let now = s.prefs.set.interface_size.clamp(100, 150);
    let v = s.prefs.sizing.unwrap_or(now);
    let most = if s.engine.is_some() { crate::live::most(carbon_engine::place::room()).max(now) } else { 150 };
    // This window is drawn at the size in use already, so the picture is only as much larger as the new one is.
    let f = v as f32 / now as f32;
    let words = |x: &str, size: f32, weight: f32, ink: Color| t(x.to_owned(), sans(size * f, weight, 20.0 * f), ink);
    let row = |n: usize, art: &'static Icon, name: &str, age: &str| {
        let on = n == 0;
        hrow().h(36.0 * f).px(9.0 * f).gap(10.0 * f).radius(9.0 * f).fill(if on { k.select } else { Color::TRANSPARENT }).child(ic(art, 15.0 * f, k.text_2)).child(words(name, 13.0, if on { 450.0 } else { 400.0 }, k.text).grow(1.0)).child(words(age, 11.0, 400.0, k.text_3))
    };
    let sample = ui::edged(k, col().key("size-sample").w(380.0 * f).h(300.0 * f).radius(16.0 * f).fill(k.sheet.alpha(if k.look.glass { 0.78 } else { 1.0 })), false).box_shadow(ui::drop(14.0, 34.0, -8.0, k.shadow))
        .child(hrow().h(44.0 * f).px(16.0 * f).gap(9.0 * f).child(ic(&i::SEARCH01_BOLD, 15.0 * f, k.text_2)).child(words("Search clips", 14.0, 400.0, k.text_3)))
        .child(col().w_full().px(8.0 * f).child(row(0, &i::TEXT, "Overlay first, then the library", "now")).child(row(1, &i::LINK04, "github.com/anomalyco/rune", "4m")).child(row(2, &i::FOLDER01, "Carbon release notes.md", "2h")));
    let sample = if k.look.glass { sample.backdrop_blur(rune::BackdropBlur::new(14.0)) } else { sample };
    let stage = el().w_full().h(172.0).clip_rounded(0.0).child(wall(s, k.look.light)).child(hrow().pin(Some(0.0), Some(24.0), Some(0.0), None).justify_center().items_start().child(sample));
    let span = (most - 100).max(5) as f32;
    let slide = ui::slider(k, "interface-size", "Interface size", 500.0, (v.saturating_sub(100)) as f32 / span, move |s, at, up, tx| {
        let to = 100 + (at * span / 5.0).round() as u32 * 5;
        if up { s.prefs.sizing = None; if to != s.prefs.set.interface_size { s.change(|x| x.interface_size = to, tx) } } else { s.prefs.sizing = Some(to) }
    });
    card(k).child(stage).child(hrow().w_full().h(48.0).px(16.0).gap(12.0).child(t("A", sans(12.0, 450.0, 20.0), k.text_2)).child(slide).child(t("A", sans(18.0, 450.0, 24.0), k.text_2)).child(el().grow(1.0)).child(t(format!("{v}%"), SMALL, k.text)))
}
/// The same shade and hue strips as the collection sheet, in a pop-up.
fn mixer(s: &Carbon, k: &Theme) -> El {
    let [h, sat, val] = s.prefs.mix;
    let c = crate::sheets::rgb(s.prefs.mix);
    let fill = |e: El| e.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(10.0);
    let knob = |size: f32, c: Color| el().size(size, size).radius(size / 2.0).fill(c).border(2.4, Color::WHITE).box_shadow(ui::drop(2.0, 7.0, 0.0, Color::BLACK.alpha(0.5)));
    fn apply(s: &mut Carbon, up: bool, tx: &mut Tx) {
        let [r, g, b] = crate::sheets::rgb(s.prefs.mix);
        s.prefs.set.accent_color = format!("#{r:02X}{g:02X}{b:02X}");
        if up { s.change(|_| {}, tx) }
    }
    let shade = el().key("accent-shade").w_full().h(120.0).radius(10.0).fill(color(crate::sheets::rgb([h, 1.0, 1.0]))).cursor(rune::Cursor::Crosshair)
        .child(fill(el()).linear_gradient(ui::RIGHT, [(0.0, Color::WHITE), (1.0, Color::WHITE.alpha(0.0))])).child(fill(el()).linear_gradient(ui::UP, [(0.0, Color::BLACK), (1.0, Color::BLACK.alpha(0.0))]))
        .child(knob(18.4, color(c)).pin(None, None, None, None).left_frac(sat).top_frac(1.0 - val).ml(-9.2).mt(-9.2)).drag_threshold(0.0)
        .on_drag(|s: &mut Carbon, g, tx: &mut Tx| { s.prefs.mix[1] = (g.x / g.w).clamp(0.0, 1.0); s.prefs.mix[2] = 1.0 - (g.y / g.h).clamp(0.0, 1.0); apply(s, g.phase == rune::Phase::Up, tx) });
    let hue = el().key("accent-hue").w_full().h(12.0).radius(6.0).linear_gradient(ui::RIGHT, ui::hue_stops())
        .child(knob(18.0, color(crate::sheets::rgb([h, 0.816, 1.0]))).pin(None, Some(-3.0), None, None).left_frac(h).ml(-9.0)).drag_threshold(0.0)
        .on_drag(|s: &mut Carbon, g, tx: &mut Tx| { s.prefs.mix[0] = (g.x / g.w).clamp(0.0, 0.9999); apply(s, g.phase == rune::Phase::Up, tx) });
    pop(k, Drop::Accent, 236.0, 178.0).child(col().pin(Some(14.0), Some(14.0), Some(14.0), Some(14.0)).gap(18.0).child(shade).child(hue))
}

// ---- Shortcuts ----

/// Splits a saved shortcut into keycaps.
pub fn caps_of(combo: &str) -> Vec<String> {
    combo.split('+').map(|x| match x.trim() { "Enter" => "↵", "Delete" => "Del", "Backquote" => "`", "Minus" => "-", "Equal" => "=", "BracketLeft" => "[", "BracketRight" => "]", "Backslash" => "\\", "Semicolon" => ";", "Quote" => "'", "Comma" => ",", "Period" => ".", "Slash" => "/", x => x }.to_owned()).collect()
}
fn shortcuts(s: &Carbon, k: &Theme) -> Vec<El> {
    let p = &s.prefs;
    let row = |name: &'static str, right: El| option(k, name, 0.0, hrow().w_full().min_h(34.0).pl(14.0).pr(12.0).gap(14.0)).child(t(name, BODY, k.text).grow(1.0)).child(right);
    let own = |n: usize, name: &'static str, combo: &str| {
        let live = p.record == Some(n);
        let keys = if live { hrow().gap(8.0).child(ui::caret(k, 16.0)).child(t("Press the new keys", BODY_M, k.text)).child(ui::key(k, "Esc", false)) }
            else { caps_of(combo).into_iter().fold(hrow().gap(3.2), |e, c| e.child(ui::flat_key(k, &c))) };
        let button = hrow().key(format!("change-{n}")).role("button").label(format!("Change the shortcut for {name}")).help(if live { "" } else { "Change" }).h(fit(36.0, 26.0)).px(6.0).radius(7.0).fill(if live { k.select } else { Color::TRANSPARENT }).hover_fill(k.fill).child(keys)
            .on_press(move |s: &mut Carbon, tx: &mut Tx| if s.prefs.record == Some(n) { s.stop_recording() } else { s.stop_recording(); s.start_recording(n, tx) });
        let ours = if n < 2 { own_keys()[n].clone() } else { OWN[n - 2].1.to_owned() };
        let changed = combo != ours && !live;
        let back = format!("Put back {}", caps_of(&ours).join(" "));
        let reset = changed.then(|| hrow().key(format!("reset-{n}")).role("button").label(back.clone()).help(back).size(fit(36.0, 24.0), fit(36.0, 24.0)).radius(7.0).justify_center().hover_fill(k.fill).child(ic(&i::UNDO02, 12.8, k.text_2)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.reset_key(n, tx)));
        let why = p.refused.as_ref().filter(|r| r.0 == n).map(|r| t(r.1.clone(), sans(12.0, 400.0, 16.0), k.danger));
        row(name, hrow().gap(8.0).maybe(why, |e, w| e.child(w)).maybe(reset, |e, r| e.child(r)).child(button)).pr(6.0)
    };
    let list = |title: &'static str, rows: Vec<El>| col().w_full().child(label(k, title, None)).child(card(k).py(5.0).children(rows));
    let reads = p.reads && p.set.ocr_enabled;
    let fixed = |rows: &[(&'static str, &[&'static str])]| rows.iter().map(|(name, keys)| row(name, keys.iter().fold(hrow().gap(3.2), |e, c| e.child(ui::flat_key(k, c))))).collect::<Vec<_>>();
    // A few at a time, by what they are for; one long list was more than anyone reads.
    let part = |g: usize| list(PARTS[g].0, PARTS[g].1.iter().filter(|x| reads || **x != "Text in an image").map(|name| { let n = OWN.iter().position(|x| x.0 == *name).unwrap(); own(n + 2, OWN[n].0, &s.combo(n + 2)) }).collect());
    vec![
        list("Anywhere in Windows", vec![own(0, "Quick overlay", &p.set.quick_hotkey), own(1, "Library", &p.set.enlarged_hotkey)]),
        part(0), part(1), part(2), part(3),
        list("Always the same", fixed(&[("Paste", &["↵"]), ("Paste one of the first nine", &["Ctrl", "1–9"]), ("Clips or snippets", &["Tab"]), ("Undo a delete", &["Ctrl", "Z"]), ("Picture closer or further", &["Ctrl", "+ −"])])),
    ]
}

// ---- Behavior ----

fn behavior(s: &Carbon, k: &Theme) -> Vec<El> {
    let set = &s.prefs.set;
    let ms = set.clip_merge_window_ms;
    let at = (ms as f32 - 500.0) / 9500.0;
    let slider = ui::slider(k, "merge-window", "Time between copies", 180.0, at, |s, at, up, tx| {
        // Half-second steps, from 0.5 to 10 seconds.
        let v = 500 + (at * 19.0).round() as u64 * 500;
        if up { s.change(|x| x.clip_merge_window_ms = v, tx) } else { s.prefs.set.clip_merge_window_ms = v }
    });
    let mut merge = vec![plain(k, "Merge rapid copies", "Quick copies in a row become one clip", toggle(k, "Merge rapid copies", set.clip_merge_enabled, |x| &mut x.clip_merge_enabled))];
    if set.clip_merge_enabled { merge.push(plain(k, "Time between copies", "", hrow().gap(12.0).child(slider).child(t(format!("{:.1} s", ms as f32 / 1000.0), rune::TextStyle { features: "'tnum' 1", ..SMALL }, k.text).w(38.0).align(Align::End)))) }
    let mut fits = vec![plain(k, "Paste to fit the app", "A picture goes into a terminal as its path, formatted text into Markdown notes as Markdown", toggle(k, "Paste to fit the app", set.fit_paste, |x| &mut x.fit_paste))];
    for (n, (app, way)) in set.paste_by_app.iter().enumerate() {
        let gone = app.clone();
        let name = WAYS.iter().find(|w| w.0 == way).map_or("As copied", |w| w.1);
        fits.push(line(k, Some(s.pics.app(app, fit(LINE, 16.0), k)), crate::overlay::app_name(app), None, hrow().gap(6.0)
            .child(hrow().key(format!("unfit-{app}")).role("button").label("Remove").help("Remove").size(22.0, 22.0).radius(6.0).justify_center().hover_fill(k.fill).child(ic(&i::CANCEL01, fit(22.0, 10.4), k.text_3)).on_press(move |s: &mut Carbon, tx: &mut Tx| { let gone = gone.clone(); s.change(|x| { x.paste_by_app.remove(&gone); }, tx) }))
            .child(drop(k, Drop::Fit(n), name.into(), ""))));
    }
    let waiting = set.snippet_expansion_enabled && !s.stage && carbon_engine::expansion::get_expansion_status() != carbon_engine::expansion::ExpansionStatus::Active;
    let example = s.snips.iter().find(|x| !x.keyword.is_empty()).map_or("Type a snippet’s keyword in any app".to_owned(), |x| format!("Type {} in any app to insert {}", x.keyword, x.name));
    vec![
        group(k, "Startup", None, vec![plain(k, "Start with Windows", "", toggle(k, "Start with Windows", set.start_with_windows, |x| &mut x.start_with_windows))]),
        group(k, "After pasting", None, vec![plain(k, "Move the clip to the top", "", toggle(k, "Move the clip to the top", set.move_to_top_on_paste, |x| &mut x.move_to_top_on_paste)),
            plain(k, "Clear the selection", "For web fields that leave pasted text highlighted", toggle(k, "Clear the selection", set.paste_deselect_after, |x| &mut x.paste_deselect_after)),
            plain(k, "Always paste plain text", "", toggle(k, "Always paste plain text", set.paste_plain_text, |x| &mut x.paste_plain_text))]),
        group(k, "Into other apps", Some(link(k, "add-fit", &i::PLUS_SIGN, "Choose for an app", true, |s: &mut Carbon, _| { if s.engine.is_some() { s.prefs.apps = system::running_apps() } s.prefs.drop = Some(Drop::Fits) }).key(format!("drop-{:?}", Drop::Fits))), fits),
        group(k, "ClipMerge", None, merge),
        group(k, "Work sessions", None, vec![plain(k, "Suggest work sessions", "Offers to keep copies made close together, and to go on with your last session", toggle(k, "Suggest work sessions", set.suggest_sessions, |x| &mut x.suggest_sessions))]),
        group(k, "Snippets", None, vec![line(k, None, "Expand keywords as you type", waiting.then(|| "Waiting for Windows".to_owned()), ui::switch(k, set.snippet_expansion_enabled).key("Expand keywords as you type").label("Expand keywords as you type")
                // Turning it on means watching what is typed, so it asks first. Turning it off doesn't.
                .on_press(|s: &mut Carbon, tx: &mut Tx| if s.prefs.set.snippet_expansion_enabled { s.change(|x| x.snippet_expansion_enabled = false, tx) } else { s.prefs.consent = true })).help(example),
            plain(k, "Show snippets in the overlay and library", "", toggle(k, "Show snippets in the overlay and library", set.show_snippets, |x| &mut x.show_snippets))]),
        pictures(s, k),
    ]
}
/// Reading words in pictures. Until its files are here there is only a button that gets them, and
/// nothing about it anywhere else in the app.
fn pictures(s: &Carbon, k: &Theme) -> El {
    let p = &s.prefs;
    let mb = |n: u64| (n as f64 / 1_000_000.0).round() as u64;
    let (sub, ctl) = match &p.reader {
        Reader::Fetching { done, all } => (format!("{} of {} MB", mb(*done), mb(*all)), {
            let part = (*done as f32 / (*all).max(1) as f32).clamp(0.0, 1.0);
            hrow().gap(12.0).child(el().key("reader-bar").size(140.0, 4.0).radius(2.0).fill(k.select).child(el().absolute(0.0, 0.0).size(140.0 * part, 4.0).radius(2.0).fill(k.accent)))
                .child(quiet(k, "Stop", false, |s, _| { s.prefs.stop.store(true, std::sync::atomic::Ordering::Relaxed); s.prefs.reader = Reader::Idle }))
        }),
        _ if p.reads => (String::new(), hrow().gap(12.0).child(quiet(k, "Remove", false, |s, tx| s.drop_reader(tx))).child(toggle(k, "Text in images", p.set.ocr_enabled, |x| &mut x.ocr_enabled))),
        Reader::Failed(why) => (why.clone(), quiet(k, "Try again", false, |s, _| s.get_reader())),
        Reader::Idle => (format!("{} MB", mb(carbon_engine::ocr::SIZE)), quiet(k, "Download", false, |s, _| s.get_reader())),
    };
    group(k, "Pictures", None, vec![line(k, None, "Text in images", Some(sub).filter(|x| !x.is_empty()), ctl).help("Finds the words in pictures, on this PC")])
}

// ---- Capture rules ----

const CODE: rune::TextStyle = mono(12.0, 20.0);
/// Something a rule would change, for its "Try it" line.
fn sample(r: &CaptureRule) -> &'static str { match &*r.pattern { r"\s+$" => "Ship it   ", "[“”]" => "“Ship it,” she said", _ => "" } }
/// A pattern with its pieces told apart.
fn pattern(k: &Theme, s: &str, regex: bool) -> El {
    let mut spans = vec![];
    if regex {
        let mut it = s.char_indices().peekable();
        while let Some((a, c)) = it.next() {
            let (b, ink) = match c { '\\' => { let b = it.next().map_or(s.len(), |(b, c)| b + c.len_utf8()); (b, k.syn_type) } '[' | ']' | '(' | ')' => (a + 1, k.syn_fn), '+' | '*' | '?' | '^' | '$' | '|' | '.' => (a + 1, k.syn_keyword), _ => continue };
            spans.push(Span::new(a, b).color(ink));
        }
    }
    text(s.to_owned()).font(CODE).color(k.text).spans(spans)
}
/// Runs a rule on a sample. The changed parts of both lines are marked.
fn try_rule(find: &str, with: &str, regex: bool, text: &str) -> Result<(String, Vec<(usize, usize)>, Vec<(usize, usize)>), ()> {
    let re = regex::Regex::new(&if regex { find.to_owned() } else { regex::escape(find) }).map_err(|_| ())?;
    let (mut out, mut last, mut a, mut b) = (String::new(), 0, vec![], vec![]);
    if find.is_empty() { return Ok((text.into(), a, b)) }
    for m in re.captures_iter(text) {
        let Some(x) = m.get(0) else { continue };
        out.push_str(&text[last..x.start()]);
        let from = out.len();
        if regex { m.expand(with, &mut out) } else { out.push_str(with) }
        a.push((x.start(), x.end()));
        b.push((from, out.len()));
        last = x.end();
    }
    out.push_str(&text[last..]);
    Ok((out, a, b))
}
fn rules(s: &Carbon, k: &Theme) -> Vec<El> {
    let set = &s.prefs.set;
    let marks = |v: Vec<(usize, usize)>| v.into_iter().filter(|(a, b)| b > a).map(|(a, b)| Span::new(a, b).color(k.accent).bg(k.accent_wash, 2.0)).collect::<Vec<_>>();
    let arrow = || ic(&i::ARROW_RIGHT01, 12.0, k.text_3);
    let art = |r: bool| if r { t(".*", rune::TextStyle { weight: 500.0, ..mono(12.0, 20.0) }, k.text_2) } else { ic(&i::TEXT, fit(LINE, 14.4), k.text_2) };
    let sw = |r: &CaptureRule| { let id = r.id.clone(); ui::switch(k, r.enabled).key(format!("rule-on-{id}")).label("Use this rule").on_press(move |s: &mut Carbon, tx: &mut Tx| { let id = id.clone(); s.change(|x| if let Some(r) = x.capture_rules.iter_mut().find(|r| r.id == id) { r.enabled = !r.enabled }, tx) }) };
    let link_text = "shop.example/boots?id=42&utm_source=mail&fbclid=IwAR2k";
    let cut = link_text.find("&utm").unwrap_or(0);
    let shown = text(link_text).font(CODE).color(k.text);
    let shown = if set.strip_tracking_params { shown.spans(vec![Span::new(cut, link_text.len()).color(k.text_3)]).strike(cut, link_text.len(), Some(k.text_3)) } else { shown };
    let links = card(k).pt(5.0).child(plain(k, "Strip tracking from links", "", toggle(k, "Strip tracking from links", set.strip_tracking_params, |x| &mut x.strip_tracking_params)))
        .child(hrow().ml(14.0).mr(14.0).mt(2.0).mb(9.0).px(12.0).h(32.0).radius(8.0).fill(k.fill).child(shown));
    let mut rows = vec![];
    for r in &set.capture_rules {
        let id = r.id.clone();
        if let Some(d) = s.prefs.rule.as_ref().filter(|d| d.id == r.id) { rows.push(rule_editor(k, d, art(d.regex), sw(r), &marks)); continue }
        let gone = r.replacement.is_empty();
        let pair = hrow().gap(9.0).min_w(0.0).shrink().child(pattern(k, &r.pattern, r.is_regex).truncate().min_w(0.0).shrink()).child(arrow()).child(t(if gone { "nothing".to_owned() } else { r.replacement.clone() }, CODE, if gone { k.text_3 } else { k.text }).truncate().min_w(0.0).shrink());
        rows.push(line(k, Some(art(r.is_regex)), r.name.clone(), None, hrow().gap(16.0).max_w(420.0).min_w(0.0).child(pair).child(sw(r))).key(format!("rule-{id}")).hover_fill(k.fill).on_press(move |s: &mut Carbon, tx: &mut Tx| s.edit_rule(Some(id.clone()), tx)));
    }
    if rows.is_empty() {
        type Ready = (&'static str, &'static str, &'static str);
        const READY: [Ready; 2] = [("Trim trailing spaces", r"\s+$", ""), ("Straight quotes", "[“”]", "\"")];
        for (name, find, with) in READY {
            let gone = with.is_empty();
            rows.push(line(k, Some(art(true)), name, None, hrow().gap(16.0).child(hrow().gap(9.0).child(pattern(k, find, true)).child(arrow()).child(t(if gone { "nothing" } else { with }, CODE, if gone { k.text_3 } else { k.text }))).child(ui::switch(k, false)
                .key(name).label(name).on_press(move |s: &mut Carbon, tx: &mut Tx| s.change(|x| x.capture_rules.extend(READY.iter().map(|r| CaptureRule { id: format!("ready-{}", r.1), name: r.0.into(), pattern: r.1.into(), replacement: r.2.into(), is_regex: true, enabled: r.0 == name })), tx)))));
        }
    }
    vec![col().w_full().child(label(k, "Links", None)).child(links), group(k, "Find and replace", Some(link(k, "new-rule", &i::PLUS_SIGN, "New rule", true, |s, tx| s.edit_rule(None, tx))), rows)]
}
fn draft(s: &mut Carbon) -> &mut Draft { s.prefs.rule.as_mut().expect("a rule is open while its fields are on screen") }
fn rule_editor(k: &Theme, d: &Draft, art: El, on: El, marks: &dyn Fn(Vec<(usize, usize)>) -> Vec<Span>) -> El {
    let field = |id: &'static str, name: &'static str, x: &TextEdit, get: fn(&mut Draft) -> &mut TextEdit| col().grow(1.0).flex_basis(0.0).min_w(0.0).gap(6.0).child(t(name, sans(12.0, 400.0, 20.0), k.text_2))
        .child(hrow().h(30.0).w_full().px(10.0).radius(8.0).fill(k.fill).child(text_input(x, CODE).key(id).label(name).single_line().w_full().color(k.text).caret(k.accent, k.accent_wash).on_edit(move |s: &mut Carbon| get(draft(s)))
            .on_input_key(|s: &mut Carbon, e: &KeyEvent, _: &mut Tx| if e.key == Key::Enter { s.keep_rule(); true } else { false })));
    let seg = [("Text", false), ("Regex", true)].into_iter().fold(hrow().h(30.0).padding(2.4).radius(8.0).fill(k.fill), |e, (name, to)| {
        let on = d.regex == to;
        e.child(hrow().key(name).role("radio").label(name).h_full().min_w(50.0).px(10.0).radius(6.0).justify_center().fill(if on { k.select } else { Color::TRANSPARENT }).child(t(name, if on { SMALL } else { sans(12.0, 400.0, 20.0) }, if on { k.text } else { k.text_2 })).on_press(move |s: &mut Carbon| draft(s).regex = to))
    });
    let result = try_rule(&d.find.text, &d.with.text, d.regex, &d.sample.text);
    let (a, out) = match result {
        Err(()) => (vec![], t("This pattern can’t be read", BODY, k.danger)),
        Ok((x, a, b)) => (marks(a), text(x).font(CODE).color(k.text).truncate().spans(marks(b))),
    };
    let id = d.id.clone();
    col().w_full().fill(k.fill)
        .child(hrow().w_full().h(42.0).pl(14.0).pr(14.0).gap(12.0).child(hrow().size(fit(42.0, 18.0), fit(42.0, 18.0)).justify_center().child(art))
            .child(text_input(&d.name, BODY_M).key("rule-name").label("Rule name").single_line().grow(1.0).min_w(0.0).color(k.text).placeholder("Name this rule", k.text_3).caret(k.accent, k.accent_wash).on_edit(|s: &mut Carbon| &mut draft(s).name)
                .on_input_key(|s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| if e.key == Key::Enter { let _ = s; tx.focus("rule-find", false); true } else { false }))
            .child(hrow().key("delete-rule").role("button").label("Delete rule").help("Delete rule").size(26.0, 26.0).radius(7.0).justify_center().hover_fill(k.select).child(ic(&i::DELETE02, fit(26.0, 13.6), k.text_2)).on_press(move |s: &mut Carbon, tx: &mut Tx| { let id = id.clone(); s.prefs.rule = None; s.change(|x| x.capture_rules.retain(|r| r.id != id), tx) }))
            .child(on))
        .child(col().w_full().pl(44.0).pr(14.0).pt(2.0).pb(14.0).gap(12.0)
            .child(row().w_full().gap(12.0).items_end().child(field("rule-find", "Find", &d.find, |d| &mut d.find)).child(field("rule-with", "Replace with", &d.with, |d| &mut d.with)).child(seg))
            .child(col().w_full().gap(6.0).child(t("Try it", sans(12.0, 400.0, 20.0), k.text_2)).child(hrow().w_full().h(30.0).px(10.0).gap(10.0).radius(8.0).fill(k.fill)
                .child(text_input(&d.sample, CODE).key("rule-sample").label("Sample text").single_line().grow(1.0).flex_basis(0.0).min_w(0.0).color(k.text).placeholder("Type something to test", k.text_3).caret(k.accent, k.accent_wash).spans(a).on_edit(|s: &mut Carbon| &mut draft(s).sample))
                .child(ic(&i::ARROW_RIGHT01, 13.0, k.text_3)).child(hrow().grow(1.0).flex_basis(0.0).min_w(0.0).child(out)))))
}

// ---- Privacy ----

const KEEPERS: [&str; 7] = ["1password", "keepass", "keepassxc", "bitwarden", "enpass", "dashlane", "lastpass"];
fn privacy(s: &Carbon, k: &Theme) -> Vec<El> {
    let set = &s.prefs.set;
    let kinds = [("sk-••••••3f2a", "API keys"), ("eyJ••••••••", "Sign-in tokens"), ("•••• KEY ••••", "Private keys"), ("•••• 4242", "Payment cards")];
    let cells = kinds.into_iter().fold(row().w_full(), |e, (a, b)| e.child(col().grow(1.0).flex_basis(0.0).px(14.0).pt(4.0).pb(8.0).gap(2.0).child(t(a, CODE, k.text)).child(t(b, sans(12.0, 400.0, 20.0), k.text_2))));
    let secrets = card(k).pt(5.0).child(plain(k, "Hide secrets and delete them after 5 minutes", "", toggle(k, "Hide secrets", set.detect_sensitive_data, |x| &mut x.detect_sensitive_data))).child(cells);
    let bare = |a: &str| a.trim().trim_end_matches(".exe").trim_end_matches(".EXE").to_lowercase();
    let keeper = |a: &str| KEEPERS.contains(&&*bare(a));
    let mut rows = vec![];
    if set.ignore_apps.iter().any(|a| keeper(a)) {
        let logos = ["1password", "bitwarden", "keepass"].iter().fold(hrow().gap(10.0), |e, a| e.child(s.pics.app(a, 16.0, k)));
        rows.push(plain(k, "Password managers", "", hrow().gap(14.0).child(logos).child(t("Always", BODY, k.text_2))));
    }
    for a in set.ignore_apps.iter().filter(|a| !keeper(a)) {
        let gone = a.clone();
        rows.push(line(k, Some(s.pics.app(a, fit(LINE, 16.0), k)), crate::overlay::app_name(a), None, hrow().gap(14.0).child(t(a.clone(), mono(11.0, 20.0), k.text_2))
            .child(hrow().key(format!("allow-{a}")).role("button").label(format!("Stop ignoring {a}")).size(22.0, 22.0).radius(6.0).justify_center().lifted(k).child(ic(&i::CANCEL01, fit(22.0, 10.4), k.text_2)).on_press(move |s: &mut Carbon, tx: &mut Tx| { let gone = gone.clone(); s.change(|x| x.ignore_apps.retain(|a| *a != gone), tx) }))));
    }
    let add = link(k, "add-app", &i::PLUS_SIGN, "Add an app", true, |s: &mut Carbon, _| { if s.engine.is_some() { s.prefs.apps = system::running_apps() } s.prefs.drop = Some(Drop::Apps) }).key(format!("drop-{:?}", Drop::Apps));
    vec![col().w_full().child(label(k, "Secrets", None)).child(secrets), group(k, "Never captured from", Some(add), rows),
        group(k, "Screen and web", None, vec![plain(k, "Hide Carbon from screen sharing", "You still see it. Meetings, recordings and screenshots don’t", toggle(k, "Hide from screen sharing", set.hide_from_capture, |x| &mut x.hide_from_capture)), plain(k, "Remember the web page a copy is from", "So a clip opens it again, at the same post or words. Not in private windows", toggle(k, "Remember the web page", set.keep_pages, |x| &mut x.keep_pages))]),
        agents(s, k)]
}
/// What an agent needs to know to start Carbon's reader.
pub fn setup_line() -> String {
    let exe = std::env::current_exe().map_or_else(|_| "Carbon.exe".into(), |p| p.display().to_string());
    format!("claude mcp add --scope user carbon -- \"{exe}\" --mcp")
}
fn agents(s: &Carbon, k: &Theme) -> El {
    let on = s.prefs.set.agents_read;
    let mut rows = vec![plain(k, "Let agents read clips", "Coding agents on this PC can search your clips. What they read goes to the company behind them", toggle(k, "Let agents read clips", on, |x| &mut x.agents_read))];
    if on {
        rows.push(line(k, None, "Add to Claude Code", None, quiet(k, "Copy command", false, |s, tx| s.copy(&setup_line(), tx))).help("Run it once in a terminal. Other agents take the same program with --mcp"));
        let today = s.now().date();
        for r in s.prefs.reads_by.iter().take(4) {
            let at = crate::live::when(&r.at).map_or_else(String::new, |t| crate::live::ago(t, today));
            rows.push(line(k, None, r.what.clone(), None, t(format!("{}, {at}", r.who), SMALL, k.text_2).truncate().max_w(300.0)));
        }
    }
    let clear = (on && !s.prefs.reads_by.is_empty()).then(|| quiet(k, "Clear list", false, |s, _| { carbon_engine::agents::forget(&carbon_engine::paths::data()); s.prefs.reads_by.clear() }));
    group(k, "Agents", clear, rows)
}

// ---- Storage ----

fn storage(s: &Carbon, k: &Theme) -> Vec<El> {
    let (p, set) = (&s.prefs, &s.prefs.set);
    let mut v = vec![];
    if let Some((n, size)) = &p.usage {
        let other = n.file_count + n.link_count + n.email_count + n.color_count;
        let parts = [("Images", n.image_count, size[0], 0xd5679c), ("Text and code", n.text_count + n.code_count, size[1], 0x4d82de), ("Rich text", n.rich_text_count, size[2], 0xdf8a3a), ("Other", other, size[3], 0x85858d)];
        let all: u64 = size.iter().sum();
        // Every kind that exists stays wide enough to see.
        let shares: Vec<f32> = parts.iter().map(|x| if x.1 == 0 { 0.0 } else { (x.2 as f32 / all.max(1) as f32).max(0.022) }).collect();
        let bars = parts.iter().zip(&shares).enumerate().filter(|(_, (_, w))| **w > 0.0).fold(hrow().w_full().h(10.0).gap(2.4).clip_rounded(5.0), |e, (_, (x, w))| e.child(el().grow(*w).flex_basis(0.0).h_full().radius(3.0).fill(color(rgb(x.3)))));
        let legend = parts.iter().fold(row().w_full(), |e, x| e.child(row().grow(1.0).flex_basis(0.0).gap(8.0).items_start().child(el().size(8.0, 8.0).radius(4.0).mt(6.0).fill(color(rgb(x.3))))
            .child(col().child(t(x.0, BODY_M, k.text)).child(t(format!("{}, {}", crate::live::plural(x.1 as usize, "clip"), bytes(x.2)), sans(12.0, 400.0, 20.0), k.text_2)))));
        let of = if set.max_entries > 0 { format!("{} of {} clips", grouped(n.total_items), grouped(set.max_entries as u64)) } else { crate::live::plural(n.total_items as usize, "clip") };
        v.push(card(k).px(16.0).pt(14.0).pb(14.0).gap(12.0).child(hrow().w_full().justify_between().child(t(format!("{} on this PC", bytes(all)), HEAD, k.text)).child(t(of, BODY, k.text_2))).child(bars).child(legend));
    }
    let parts = |days: u32| match days { 0 => ("Forever".to_owned(), ""), 1 => ("1".into(), "day"), 365 => ("1".into(), "year"), n => (n.to_string(), "days") };
    let (num, unit) = parts(set.retention_days);
    let clips = if set.max_entries == 0 { ("No limit".to_owned(), "") } else { (grouped(set.max_entries as u64), "clips") };
    let mut limits = vec![plain(k, "Keep clips for", "Favorites and locked clips always stay", drop(k, Drop::Days, num, unit))];
    for x in Kind::ALL {
        let Some(days) = set.retention_by_type.get(x.id()) else { continue };
        let (num, unit) = parts(*days);
        let name = format!("Keep {} for", several(x).to_lowercase());
        let gone = hrow().key(format!("same-{}", x.id())).role("button").label(format!("Keep {} as long as the rest", several(x).to_lowercase())).help("As long as the rest").size(22.0, 22.0).radius(6.0).justify_center().hover_fill(k.fill).child(ic(&i::CANCEL01, fit(22.0, 10.4), k.text_3))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| { let mut to = s.prefs.set.limits(); to.kinds.remove(x.id()); s.limit(to, tx) });
        limits.push(line(k, None, name, None, hrow().gap(6.0).child(gone).child(drop(k, Drop::Type(x), num, unit))));
    }
    limits.extend([plain(k, "Maximum clips", "", drop(k, Drop::Clips, clips.0, clips.1)),
        plain(k, "Skip images over", "", drop(k, Drop::Image, set.image_size_limit_mb.to_string(), "MB"))]);
    if let Some((to, gone)) = &p.trim {
        let to = to.clone();
        limits.push(line(k, None, format!("This deletes {}", crate::live::plural(*gone as usize, "older clip")), None, hrow().gap(8.0).child(quiet(k, "Cancel", false, |s, _| s.prefs.trim = None)).child(quiet(k, "Delete them", true, move |s, tx| {
            s.prefs.trim = None;
            s.keep_to(to.clone(), tx);
            let r = s.engine.as_ref().map(|e| e.db.trim_history(&to));
            if let Some(Err(why)) = r { s.say(why, tx) }
            s.reload();
            s.load_usage();
        }))));
    }
    let add = (set.retention_by_type.len() < Kind::ALL.len()).then(|| option(k, "Different for a type", 7.0, hrow()).child(link(k, "add-type", &i::PLUS_SIGN, "Different for a type", true, |s: &mut Carbon, _| (s.prefs.drop, s.prefs.trim) = (Some(Drop::Types), None)).key(format!("drop-{:?}", Drop::Types))));
    v.push(group(k, "Limits", add, limits));
    let clear = if p.clear { hrow().gap(8.0).child(quiet(k, "Cancel", false, |s, _| s.prefs.clear = false)).child(quiet(k, "Clear everything", true, |s, tx| {
        s.prefs.clear = false;
        // Cleared is cleared: nothing deleted before can come back either.
        s.undo.clear();
        let r = s.engine.as_ref().map(|e| e.db.clear_unpinned());
        s.say(match r { Some(Err(why)) => why, _ => "History cleared".into() }, tx);
        s.reload();
        s.load_usage();
    })) } else { quiet(k, "Clear", true, |s, _| s.prefs.clear = true) };
    v.push(group(k, "Your data", None, vec![plain(k, "Backup", "", hrow().gap(8.0).child(quiet(k, "Restore", false, |s, _| s.restore())).child(quiet(k, "Export", false, |s, tx| s.backup(tx)))),
        line(k, None, "Clear history", p.clear.then(|| "Favorites, snippets and locked collections stay".to_owned()), clear)]));
    v
}

// ---- About ----

fn about(s: &Carbon, k: &Theme) -> Vec<El> {
    let p = &s.prefs;
    let art = el().size(56.0, 56.0);
    let art = match &s.badge { Some(b) => art.pixels_fit(b.pixels(), SurfaceFit::Fit), None => art };
    // "today at 6:40 PM"
    let when = p.checked.map(|c| { let a = crate::live::ago(c, s.now().date()).replacen(", ", " at ", 1); if a.starts_with("Today") || a.starts_with("Yesterday") { a.to_lowercase().replace("am", "AM").replace("pm", "PM") } else { a } });
    let under = match &p.update {
        Update::Found(r) => format!("Version {} is ready", r.version),
        Update::Fetching(r) => format!("Installing {}", r.version),
        Update::Checking => "Looking for a newer version".into(),
        Update::Latest => when.map_or("Up to date".into(), |w| format!("Up to date, checked {w}")),
        Update::Failed(why) => why.clone(),
        Update::Idle => when.map_or(String::new(), |w| format!("Last checked {w}")),
    };
    // One button in one place. Only its word changes, and it is solid only when there is something to install.
    let base = |name: &'static str| hrow().key("update-button").role("button").label(name).h(ui::tall(28.0)).paint_contained_self().px(12.0).radius(8.0).justify_center();
    let button = match &p.update {
        Update::Found(_) => base("Install update").fill(k.text).hover_fill(k.text.alpha(0.88)).child(t("Install update", sans(12.0, 600.0, 20.0), if k.look.light { Color::WHITE } else { Color::srgb_u8(20, 20, 20) })).on_press(|s: &mut Carbon| s.install()),
        Update::Fetching(_) => base("Installing…").fill(k.fill).child(t("Installing…", SMALL, k.text_3)),
        Update::Checking => base("Checking…").fill(k.fill).child(t("Checking…", SMALL, k.text_3)),
        _ => base("Check for updates").lifted(k).child(t("Check for updates", SMALL, k.text)).on_press(|s: &mut Carbon| s.check_updates()),
    };
    let size = p.usage.as_ref().map_or_else(|| "–".to_owned(), |u| bytes(u.1.iter().sum()));
    let cells = [("Version", VERSION.to_owned()), ("Licence", "MIT".into()), ("Storage", size)].into_iter().enumerate().fold(row().w(360.0).radius(11.0).fill(k.card).border(1.0, k.line), |e, (n, (name, v))| e.maybe((n > 0).then_some(()), |e, _| e.child(el().w(1.0).fill(k.line)))
        .child(option(k, name, 0.0, col().grow(1.0).flex_basis(0.0).py(10.0).gap(2.0).items_center()).child(t(name, sans(12.0, 400.0, 16.0), k.text_2)).child(t(v, rune::TextStyle { weight: 500.0, ..mono(12.0, 20.0) }, k.text))));
    let mut v = vec![col().w_full().items_center().pt(44.0)
        .child(art).child(t("Carbon", sans(16.0, 600.0, 24.0), k.text).mt(12.0))
        .child(t("Everything you copy, kept on this PC and ready to paste.", BODY, k.text_2))
        .child(cells.mt(20.0))
        .child(option(k, "Check for updates", 12.0, hrow()).child(button).mt(18.0))
        .child(t(under, sans(12.0, 400.0, 20.0), if matches!(p.update, Update::Failed(_)) { k.danger } else { k.text_3 }).mt(8.0).h(20.0).max_w(520.0).truncate())];
    if let Update::Found(r) | Update::Fetching(r) = &p.update && !r.notes.is_empty() {
        let rows: Vec<El> = r.notes.iter().take(5).map(|x| hrow().w_full().min_h(36.0).px(14.0).child(t(x.clone(), BODY, k.text).truncate())).collect();
        v.push(col().w_full().child(label(k, "What’s new", Some(link(k, "notes", &i::ARROW_UP_RIGHT01, "Full notes", false, |_, _| { std::process::Command::new("explorer.exe").arg("https://github.com/sanirudh17/Carbon/releases/latest").spawn().ok(); })))).child(card(k).py(5.0).children(rows)));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_accent_stays_readable() {
        for c in ["#000000", "#FFFFFF", "#101040", "#FFFF00", "#7F7F7F", "#FF0000", "#0000FF", "#5B7CFA"] {
            for light in [false, true] {
                let l = bright(readable(crate::sheets::parse(c).unwrap(), light)) + 0.05;
                assert!(if light { 1.05 / l >= 4.5 } else { l / 0.0563 >= 4.5 }, "{c} on {}", if light { "light" } else { "dark" });
            }
        }
    }
    #[test]
    fn rules_show_what_they_change() {
        let (out, a, b) = try_rule("[“”]", "\"", true, "“Hi” there").unwrap();
        assert_eq!((&*out, a.len(), b), ("\"Hi\" there", 2, vec![(0, 1), (3, 4)]));
        assert_eq!(try_rule("a.c", "x", false, "a.c abc").unwrap().0, "x abc");
        assert_eq!(try_rule("(\\w+)@", "$1 at ", true, "me@home").unwrap().0, "me at home");
        assert_eq!(try_rule("", "x", true, "same").unwrap().0, "same");
        assert!(try_rule("(", "", true, "x").is_err());
    }
    #[test]
    fn search_finds_settings_by_name_and_meaning() {
        assert_eq!(found("skip")[0], (Page::Storage, "Skip images over"));
        assert_eq!(found("Ctrl k")[0].1, "All actions for a clip");
        assert_eq!(found("dark")[0], (Page::Appearance, "Theme"));
        assert_eq!(found("images skip")[0].1, "Skip images over");
        assert!(found("zebra").is_empty() && found("  ").is_empty());
        for (page, name, _) in OPTIONS { assert!(found(name).contains(&(page, name)), "{name}") }
    }
    #[test]
    fn glass_strength_goes_both_ways_and_solid_stays_solid() {
        let k = |light, s| glassy(Theme::new(Look { light, glass: true }), s).win.a;
        for light in [false, true] { assert!(k(light, 0) >= 0.85 && k(light, 0) > k(light, 50) && k(light, 50) > k(light, 100) && k(light, 100) >= 0.7) }
        for strength in 0..=100 { for blur in 0..=100 { assert!((1.0 - ui::haze(blur, strength)) * (1.0 - tint(strength)) <= ui::SHARP + 0.001, "nothing sharp gets in the way of words") } }
        assert_eq!(glassy(Theme::new(Look::default()), 100).win.a, 1.0);
    }
    /// Whatever is behind the glass, every shade of text can be read on it as Carbon comes (50) and below. Clearer than
    /// that the main words still can, at every place of the slider, and the faint ones stay visible.
    #[test]
    fn glass_stays_readable_over_anything() {
        let over = |a: Color, b: [f32; 3]| { let c = [a.r, a.g, a.b].map(rune_core_encode); [0, 1, 2].map(|n| c[n] * a.a + b[n] * (1.0 - a.a)) };
        fn rune_core_encode(v: f32) -> f32 { if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }
        let bright = |c: [f32; 3]| { let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }); 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2] };
        let mut worst = (99.0, String::new());
        for light in [false, true] { for strength in (0..=100).step_by(5) { for behind in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let k = glassy(Theme::new(Look { light, glass: true }), strength);
            let pane = over(k.win, [behind; 3]);
            for (place, ground) in [("window", pane), ("text box", over(ui::well(&k), pane)), ("selected row", over(k.select, pane))] {
                for (name, ink) in [("text", k.text), ("text_2", k.text_2), ("text_3", k.text_3)] {
                    let (a, b) = (bright(over(ink, ground)), bright(ground));
                    let r = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    // As a share of what this shade needs there.
                    let r = r / if strength <= 50 || name == "text" { 1.0 } else { 3.0 / 4.5 };
                    if r < worst.0 { worst = (r, format!("light {light}, {strength}%, behind {behind}: {name} on the {place}")) }
                }
            }
        } } }
        println!("{worst:?}");
        assert!(worst.0 >= 4.5, "{worst:?}");
    }
    /// The slider takes the sidebar from nothing to clearly there, always further, and its words stay readable.
    #[test]
    fn a_sidebar_of_any_strength_is_readable() {
        fn enc(v: f32) -> f32 { if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }
        let over = |a: Color, b: [f32; 3]| { let c = [a.r, a.g, a.b].map(enc); [0, 1, 2].map(|n| c[n] * a.a + b[n] * (1.0 - a.a)) };
        let lum = |c: [f32; 3]| { let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }); 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2] };
        let ratio = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
        for light in [false, true] { for glass in [false, true] {
            let k = glassy(Theme::new(Look { light, glass }), 50);
            assert_eq!(ui::side_ground(&k, 50).a, 0.0, "the middle is the design");
            let mut before = -1.0;
            for v in 0..=100 {
                let a = ui::side_ground(&k, v).a;
                assert!(a >= before && a < 1.0);
                before = a;
                for behind in if glass { vec![0.0, 0.5, 1.0] } else { vec![0.0] } {
                    let k = ui::on_side_at(&k, v);
                    let bare = over(ui::side_ground(&k, v), over(k.win, [behind; 3]));
                    // Under the light from above, and further down where there is none.
                    let lit = ui::side_light(&k, v).into_iter().fold(bare, |g, c| over(c, g));
                    let ground = if light { bare } else { lit };
                    for (name, ink) in [("text", k.text), ("text_2", k.text_2), ("text_3", k.text_3)] {
                        let r = ratio(lum(over(ink, ground)), lum(ground));
                        assert!(r >= 4.5, "light {light}, glass {glass}, {v}%, behind {behind}: {name} {r}");
                    }
                }
            }
        } }
    }
    /// Dialogs and lists open over the window, and on clear glass over whatever is behind that.
    #[test]
    fn what_opens_is_glass_and_stays_readable() {
        fn enc(v: f32) -> f32 { if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } }
        let over = |a: Color, b: [f32; 3]| { let c = [a.r, a.g, a.b].map(enc); [0, 1, 2].map(|n| c[n] * a.a + b[n] * (1.0 - a.a)) };
        let lum = |c: [f32; 3]| { let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }); 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2] };
        for light in [false, true] {
            assert_eq!(glassy(Theme::new(Look { light, glass: false }), 100).sheet.a, 1.0, "solid is solid");
            for strength in (0..=100).step_by(10) { for behind in [0.0, 0.5, 1.0] {
                let k = glassy(Theme::new(Look { light, glass: true }), strength);
                assert!(k.sheet.a < 0.91, "glass shows through");
                let ground = over(k.sheet, over(k.win, [behind; 3]));
                for (name, ink) in [("text", k.text), ("text_2", k.text_2)] {
                    let (a, b) = (lum(over(ink, ground)), lum(ground));
                    let r = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(r >= 4.5, "light {light}, {strength}%, behind {behind}: {name} {r}");
                }
            } }
        }
    }
    #[test]
    fn every_shortcut_is_on_its_page_once() {
        let mut shown: Vec<_> = PARTS.iter().flat_map(|p| p.1.iter().copied()).collect();
        let mut all: Vec<_> = OWN.iter().map(|x| x.0).collect();
        (shown.sort_unstable(), all.sort_unstable());
        assert_eq!(shown, all);
    }
    #[test]
    fn shortcut_names() {
        assert_eq!(key_name(&Key::Command('z')).as_deref(), Some("Z"));
        assert_eq!(key_name(&Key::Command('/')).as_deref(), Some("Slash"));
        assert_eq!(key_name(&Key::Escape), None);
        for combo in ["Ctrl+Shift+Z", "Ctrl+Alt+X", "Ctrl+Backquote", "Alt+F4", "Win+Ctrl+PageUp", "Ctrl+Space"] { assert!(combo.parse::<rune::Shortcut>().is_ok(), "{combo}") }
    }
}
