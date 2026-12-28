//! Joins the engine to the windows: loads history, runs actions, opens and hides the overlay.
use crate::app::{Carbon, Sheet};
use carbon_engine::{Bus, Event, db, expansion, history, paste, place, queue, settings, watcher};
use crate::model::{Action, At, Menu, Clip, Kind, Snip, Tab, snip_icon};
use crate::library::{self, View};
use crate::overlay;
use crate::sheets::SnippetDraft;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use rune::{AppHandle, Tx};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicU32, Ordering}};

/// Newest clips the overlay holds. The library reads the rest from the database.
const RECENT: usize = 1000;

/// Whether the overlay is up, for the thread that watches for presses beside it.
pub static SHOWN: AtomicBool = AtomicBool::new(false);
/// Set while a press outside belongs to something else, like the eyedropper.
pub static HOLD: AtomicBool = AtomicBool::new(false);
static OUTSIDE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
fn outside_active() -> bool { SHOWN.load(Ordering::SeqCst) && !HOLD.load(Ordering::SeqCst) }
pub fn set_shown(on: bool) {
    let _g = OUTSIDE.0.lock().unwrap_or_else(|e| e.into_inner());
    SHOWN.store(on, Ordering::SeqCst);
    if outside_active() { OUTSIDE.1.notify_all() }
}
pub fn set_hold(on: bool) {
    let _g = OUTSIDE.0.lock().unwrap_or_else(|e| e.into_inner());
    HOLD.store(on, Ordering::SeqCst);
    if outside_active() { OUTSIDE.1.notify_all() }
}
pub fn try_hold() -> bool {
    let _g = OUTSIDE.0.lock().unwrap_or_else(|e| e.into_inner());
    HOLD.swap(true, Ordering::SeqCst)
}
fn wait_outside() {
    let mut g = OUTSIDE.0.lock().unwrap_or_else(|e| e.into_inner());
    while !outside_active() { g = OUTSIDE.1.wait(g).unwrap_or_else(|e| e.into_inner()) }
}
/// Wakes a window's helper thread when the window shows or closes, so hidden windows never poll.
#[derive(Default)]
pub struct Gate { open: Mutex<bool>, wake: Condvar }
impl Gate {
    pub fn new(open: bool) -> Self { Gate { open: Mutex::new(open), wake: Condvar::new() } }
    pub fn set(&self, on: bool) {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if *g != on { *g = on; if on { self.wake.notify_all() } }
    }
    pub fn nudge(&self) {
        let _g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        self.wake.notify_all();
    }
    pub fn is_open(&self) -> bool { *self.open.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn wait_while_closed(&self, stop: impl Fn() -> bool) {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*g && !stop() { g = self.wake.wait(g).unwrap_or_else(|e| e.into_inner()) }
    }
}
/// Set while Carbon keeps itself out of screen sharing.
pub static HIDDEN: AtomicBool = AtomicBool::new(false);
static MAIN: Mutex<Option<rune::WindowHandle>> = Mutex::new(None);
pub fn is_main(w: &rune::WindowHandle) { *MAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(w.clone()) }
/// Takes the overlay off the screen at once, without Windows' own fade.
///
/// Windows reports the lost focus before this returns, and that asks to hide the overlay once more. So the
/// lock is let go first: held, the second call would wait for the first for good.
pub fn hide_now() { if let Some(w) = main_window() { w.hide_now() } }
fn main_window() -> Option<rune::WindowHandle> { MAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() }
/// How large the windows are drawn, in percent, for the threads that watch them.
static SIZE: AtomicU32 = AtomicU32::new(100);
pub fn scale_of(percent: u32) -> f32 { percent.clamp(100, 150) as f32 / 100.0 }
/// The largest size, in percent, at which every window still fits on this screen.
pub fn most((w, h): (f32, f32)) -> u32 {
    let fits = [(crate::prefs::W, crate::prefs::H), library::MIN, (overlay::W, overlay::H)].iter().map(|x| (w / x.0).min(h / x.1)).fold(1.5, f32::min);
    ((fits * 20.0 + 0.01).floor() as u32 * 5).clamp(100, 150)
}
/// The library as it opens: no larger than the screen it is on.
fn library_size(z: f32) -> (f32, f32) {
    let (w, h) = place::room();
    outer((library::W.min((w - 24.0) / z).max(library::MIN.0), library::H.min((h - 24.0) / z).max(library::MIN.1)), z)
}
/// The size chosen last time, before the engine is there to ask.
pub fn saved_size() -> f32 { scale_of(saved("interface_size").and_then(|v| v.as_u64()).unwrap_or(100) as u32) }
fn saved(name: &str) -> Option<serde_json::Value> {
    std::fs::read(carbon_engine::paths::data().join("settings.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).map(|v| v[name].clone())
}
/// A window's size with the room its shadow needs, as large as the setting says.
pub fn outer((w, h): (f32, f32), size: f32) -> (f32, f32) {
    let [x, top, bottom] = overlay::MARGIN;
    ((w + x * 2.0) * size, (h + top + bottom) * size)
}
/// Whether the overlay has had the keyboard since it opened.
static HAD: AtomicBool = AtomicBool::new(false);
/// Whether Carbon was told to stay out of screen sharing, known before its first window is made.
pub fn hides() -> bool { let on = saved("hide_from_capture").and_then(|v| v.as_bool()).unwrap_or(false); HIDDEN.store(on, Ordering::SeqCst); on }
/// Keeps every window out of screen sharing, if that is wanted. A window that is opened before Carbon has finished
/// starting may have missed it, so opening asks again; one that is hidden already costs nothing.
fn shield() { if HIDDEN.load(Ordering::SeqCst) { carbon_engine::system::hide_from_capture(true) } }
/// Whether one of Carbon's own windows is in front.
pub fn in_front() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut p = 0;
    // SAFETY: a plain read; a window that is gone answers with process 0.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&raw mut p)) };
    p == std::process::id()
}
/// Two fingers on a touchpad reach a window as contacts first; Windows turns them into fine wheel steps when the
/// app lets it. Rune takes the contacts for fingers on a screen and nothing scrolls, so they go to Windows here.
/// Rune also drops a wheel step while it believes the pointer is elsewhere, as it does after such a contact:
/// every step tells it first where the pointer is.
fn plain_touchpad(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::{Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM}, Graphics::Gdi::ScreenToClient,
        UI::{Input::Pointer::GetPointerType, Shell::{DefSubclassProc, SetWindowSubclass}, WindowsAndMessaging::{DM_POINTERHITTEST, DefWindowProcW, POINTER_INPUT_TYPE, PT_TOUCHPAD, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERENTER, WM_POINTERLEAVE, WM_POINTERUP, WM_POINTERUPDATE}}};
    const WM_MOUSELEAVE: u32 = 0x2A3;
    // The window whose pointer Rune knows, and since when.
    thread_local!(static AWAY: std::cell::RefCell<(isize, std::time::Instant)> = std::cell::RefCell::new((0, std::time::Instant::now())));
    unsafe extern "system" fn step(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        // SAFETY: passes on what Windows sent, unchanged; the added move has the step's own position.
        unsafe {
            match m {
                DM_POINTERHITTEST | WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERENTER | WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED => {
                    let mut kind = POINTER_INPUT_TYPE::default();
                    let pad = GetPointerType((w.0 & 0xffff) as u32, &mut kind).is_ok() && kind == PT_TOUCHPAD;
                    pad_log(h, m, kind.0);
                    if pad || m == DM_POINTERHITTEST { DefWindowProcW(h, m, w, l) } else { DefSubclassProc(h, m, w, l) }
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let Some(far) = tamed(m == WM_MOUSEHWHEEL, i32::from((w.0 >> 16) as i16)) else { return LRESULT(0) };
                    let w = WPARAM(((far as i16 as u16 as usize) << 16) | (w.0 & 0xffff));
                    pad_log(h, m, i32::from((w.0 >> 16) as i16));
                    let mut p = POINT { x: i32::from(l.0 as i16), y: i32::from((l.0 >> 16) as i16) };
                    // A move to where the pointer already was counts as none, so after a break it takes a step aside first.
                    let away = AWAY.with_borrow_mut(|a| { let old = a.0 != h.0 as isize || a.1.elapsed().as_millis() > 200; *a = (h.0 as isize, std::time::Instant::now()); old });
                    if ScreenToClient(h, &mut p).as_bool() {
                        for x in [p.x + 1, p.x].into_iter().skip(usize::from(!away)) { DefSubclassProc(h, WM_MOUSEMOVE, WPARAM(w.0 & 0xffff), LPARAM(((p.y as isize & 0xffff) << 16) | (x as isize & 0xffff))); }
                    }
                    DefSubclassProc(h, m, w, l)
                }
                WM_MOUSELEAVE => { pad_log(h, m, 0); AWAY.with_borrow_mut(|a| a.0 = 0); DefSubclassProc(h, m, w, l) }
                _ => DefSubclassProc(h, m, w, l),
            }
        }
    }
    // SAFETY: runs on the window's own thread; Windows drops it with the window.
    unsafe { let _ = SetWindowSubclass(hwnd, Some(step), 0xCA4B, 0); }
}
/// How far a wheel message really moves things. A wheel comes in whole steps of 120; two fingers send many fine
/// ones, which add up to far more than the fingers moved. What rounding leaves goes with the next message.
fn tamed(sideways: bool, step: i32) -> Option<i32> {
    thread_local!(static LEFT: std::cell::RefCell<([f32; 2], Option<std::time::Instant>)> = const { std::cell::RefCell::new(([0.0; 2], None)) });
    LEFT.with_borrow_mut(|(left, fine)| {
        let now = std::time::Instant::now();
        if step % 120 != 0 { *fine = Some(now) }
        let pad = fine.is_some_and(|t| now.duration_since(t).as_millis() < 400);
        let (go, rest) = scaled(step, pad, SPEED.load(Ordering::Relaxed), left[usize::from(sideways)]);
        left[usize::from(sideways)] = rest;
        (go != 0).then_some(go)
    })
}
static SPEED: AtomicU32 = AtomicU32::new(100);
/// Of the 100 points a full step moves by itself: 42 for two fingers, 76 for a wheel.
fn scaled(step: i32, pad: bool, speed: u32, left: f32) -> (i32, f32) {
    // What is left from going the other way would only hold this back.
    let left = if left * step as f32 > 0.0 { left } else { 0.0 };
    let much = step as f32 * if pad { 0.42 } else { 0.76 } * speed.clamp(25, 250) as f32 / 100.0 + left;
    let go = much.trunc().clamp(-32000.0, 32000.0);
    (go as i32, much - go)
}
/// The dev version notes which scroll messages came, a line for each run of the same one.
fn pad_log(h: windows::Win32::Foundation::HWND, m: u32, v: i32) {
    if carbon_engine::paths::is_release() { return }
    thread_local!(static LAST: std::cell::RefCell<(isize, u32, u32, i32, i32)> = const { std::cell::RefCell::new((0, 0, 0, 0, 0)) });
    LAST.with_borrow_mut(|l| {
        if (l.0, l.1) == (h.0 as isize, m) && l.2 < 200 { l.2 += 1; l.3 += v; l.4 = v; return }
        if l.2 > 0 { paste::log_diag(&format!("[PAD] window {:x}: message {:#x} came {} times, sum {}, last {}", l.0, l.1, l.2, l.3, l.4)) }
        *l = (h.0 as isize, m, 1, v, v);
    });
}
/// Set while the overlay is being drawn for the first time, far off every screen.
static WARMING: AtomicBool = AtomicBool::new(false);
/// A press of the shortcut this soon after a window appeared was meant for the wait before it.
const IMPATIENT: std::time::Duration = std::time::Duration::from_millis(250);
/// When a window was asked for, and when it was first seen.
#[derive(Clone, Copy, Default)]
pub struct Opened { asked: Option<std::time::Instant>, seen: Option<std::time::Instant> }
impl Opened {
    fn now() -> Self { Opened { asked: Some(std::time::Instant::now()), seen: None } }
    /// Whether it isn't on screen yet, or only just. A window that never says so counts as seen after a while.
    fn fresh(&self) -> bool {
        match (self.seen, self.asked) { (Some(t), _) => t.elapsed() < IMPATIENT, (None, Some(t)) => t.elapsed().as_secs() < 3, _ => false }
    }
}
/// Gives the overlay the keyboard. Windows can refuse that to an app whose shortcut was pressed a moment
/// ago, and an overlay without the keyboard can't be typed in.
fn take_keyboard() {
    use rune::raw_window_handle::RawWindowHandle;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible}};
    let Some(h) = main_window().and_then(|w| w.with_raw_handle(|h| match h.as_raw() { RawWindowHandle::Win32(h) => Some(h.hwnd.get()), _ => None }).ok().flatten()) else { return };
    plain_touchpad(HWND(h as _));
    std::thread::spawn(move || for n in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        if !SHOWN.load(Ordering::SeqCst) { return }
        // SAFETY: plain calls on a window that may be gone; each then fails and changes nothing.
        unsafe {
            if !IsWindowVisible(HWND(h as _)).as_bool() { continue }
            if GetForegroundWindow() == HWND(h as _) { HAD.store(true, Ordering::SeqCst); return }
            if n >= 3 { come_forward(HWND(h as _), n >= 6) }
        }
    });
}
/// Windows brings an app forward only if it had the last input, so an empty mouse event is sent first; no app
/// sees it. `hard`: for a moment, count as the app in front.
unsafe fn come_forward(hwnd: windows::Win32::Foundation::HWND, hard: bool) {
    use windows::Win32::{System::Threading::{AttachThreadInput, GetCurrentThreadId}, UI::{Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput}, WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow}}};
    unsafe {
        let now = GetForegroundWindow();
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        if !SetForegroundWindow(hwnd).as_bool() && hard {
            let (us, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(now, None));
            if AttachThreadInput(us, them, true).as_bool() { let _ = SetForegroundWindow(hwnd); let _ = AttachThreadInput(us, them, false); }
        }
    }
}

/// A press outside the overlay puts it away the moment the button goes down, and Escape does even
/// when Windows gave the keyboard to another app.
fn watch_outside(window: AppHandle<Carbon>) {
    // It reads the real mouse, which is the person's while tests run on a hidden desktop.
    if carbon_engine::paths::quiet() { return }
    use windows::Win32::{Foundation::POINT, UI::{Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON}, WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint}}};
    std::thread::spawn(move || {
        // SAFETY: plain reads; a window that is gone answers with process 0.
        let ours = |h| unsafe { let mut p = 0; GetWindowThreadProcessId(h, Some(&raw mut p)); p == std::process::id() };
        let down = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0;
        let mut was = [true; 2];
        loop {
            if !outside_active() { was = [true; 2]; wait_outside(); continue }
            std::thread::sleep(std::time::Duration::from_millis(10));
            if !outside_active() { continue }
            let now = [down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON), down(VK_ESCAPE)];
            let pressed = [now[0] && !was[0], now[1] && !was[1]];
            was = now;
            let mut p = POINT::default();
            let beside = pressed[0] && unsafe { GetCursorPos(&mut p).is_ok() && !ours(WindowFromPoint(p)) };
            let missed = pressed[1] && unsafe { !ours(GetForegroundWindow()) };
            if beside || missed { window.update(|s: &mut Carbon, tx: &mut Tx| if s.shown { s.hide_overlay(tx) }); }
        }
    });
}

pub struct Engine {
    pub db: Arc<db::DbState>,
    pub settings: Arc<settings::SettingsState>,
    pub watcher: Arc<watcher::ClipboardWatcher>,
    pub window: AppHandle<Carbon>,
}

impl Engine {
    pub fn start(window: AppHandle<Carbon>) -> Result<Engine, String> {
        let dir = carbon_engine::paths::data();
        let media = dir.join("media");
        std::fs::create_dir_all(&media).map_err(|e| format!("Can't create {}: {e}", media.display()))?;
        db::DbState::sweep_held(&media);
        let db = Arc::new(db::DbState::new(dir.join("carbon_history.db"))?);
        let settings = Arc::new(settings::SettingsState::new(dir.join("settings.json")));
        let to = window.clone();
        let bus = Bus::new(move |e| to.update(move |s, tx| s.on_event(e, tx)));
        let watcher = watcher::ClipboardWatcher::start(bus.clone(), db.clone(), settings.clone(), media);
        history::HistoryManager::start_cleanup_task(db.clone(), settings.clone());
        db.sweep_pastes().ok();
        queue::start(db.clone(), bus.clone());
        // A test copy never reads the clipboard; a file with ids says instead which clips "were copied".
        #[cfg(debug_assertions)]
        if carbon_engine::paths::quiet() {
            let (bus, db, file) = (bus.clone(), db.clone(), dir.join("test-copied"));
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let Ok(ids) = std::fs::read_to_string(&file) else { continue };
                std::fs::remove_file(&file).ok();
                for c in ids.lines().filter_map(|id| db.get_entry_by_id(id).ok().flatten()) { bus.send(Event::Clip(c)) }
            });
        }
        expansion::init_expansion(bus, db.clone(), settings.clone());
        Ok(Engine { db, settings, watcher, window })
    }
}

// ---- Database rows as the windows show them ----

pub fn when(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%d %H:%M:%S").or_else(|_| NaiveDateTime::parse_from_str(&s[..19], "%Y-%m-%dT%H:%M:%S")).ok()
}
pub fn group(day: NaiveDate, today: NaiveDate) -> &'static str {
    match (today - day).num_days() {
        ..=0 => "Today",
        1 => "Yesterday",
        n if n < 7 => "This week",
        _ if day.year() == today.year() && day.month() == today.month() => "This month",
        _ => "Older",
    }
}
/// "Today, 6:52 PM", "Tuesday, 11:20 AM", "3 Nov, 9:05 AM", "3 Nov 2025, 9:05 AM".
pub fn ago(t: NaiveDateTime, today: NaiveDate) -> String {
    let time = t.format("%-I:%M %p");
    match (today - t.date()).num_days() {
        ..=0 => format!("Today, {time}"),
        1 => format!("Yesterday, {time}"),
        n if n < 7 => format!("{}, {time}", t.format("%A")),
        _ if t.year() == today.year() => format!("{}, {time}", t.format("%-d %b")),
        _ => format!("{}, {time}", t.format("%-d %b %Y")),
    }
}
pub fn bytes(n: u64) -> String {
    match n {
        1 => "1 byte".into(),
        0..1000 => format!("{n} bytes"),
        1000..1_000_000 => format!("{} KB", (n + 500) / 1000),
        1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
    }
}
pub fn grouped(n: u64) -> String {
    let mut digits = n.to_string();
    let mut at = digits.len();
    while at > 3 { at -= 3; digits.insert(at, ',') }
    digits
}
pub fn plural(n: usize, one: &str) -> String { if n == 1 { format!("1 {one}") } else { format!("{} {one}s", grouped(n as u64)) } }
/// Keeps enough of a secret to recognise it: `sk-••••••3f2a`.
pub fn mask(s: &str) -> String {
    let c: Vec<char> = s.trim().chars().collect();
    if c.len() < 12 { return "••••••••".into() }
    let tail: String = c[c.len() - 4..].iter().collect();
    format!("{}••••••{tail}", c[..3].iter().collect::<String>())
}

pub fn clip(c: &db::ClipItem, today: NaiveDate) -> Clip {
    let kind = Kind::parse(&c.content_type);
    let text = c.text_content.clone().unwrap_or_default();
    let files: Vec<String> = c.file_paths.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
    // A picture copied as a file knows where that file is; a path copied as text is a file too.
    let origin = if kind == Kind::Image { files.clone() } else if kind == Kind::File && files.is_empty() { text.lines().map(|l| l.trim().trim_matches('"')).filter(|l| !l.is_empty()).map(str::to_owned).collect() } else { vec![] };
    let files = if kind == Kind::Image { vec![] } else { files };
    let mut body = if kind == Kind::File && !files.is_empty() { files.join("\n") } else { text };
    let mut title = if c.title.trim().is_empty() { body.lines().find(|l| !l.trim().is_empty() && carbon_engine::markdown::ruler(l).is_none()).or_else(|| body.lines().find(|l| !l.trim().is_empty())).unwrap_or(kind.name()).trim().to_owned() } else { c.title.clone() };
    // "Image" says nothing in a list: its first words do, or else its size.
    if kind == Kind::Image && matches!(title.trim(), "" | "Image") {
        let words = c.ocr_text.as_deref().and_then(|x| x.lines().map(str::trim).find(|l| l.chars().filter(|c| c.is_alphanumeric()).count() > 2));
        title = match (words, c.image_width, c.image_height) { (Some(x), ..) => x.chars().take(80).collect(), (_, Some(w), Some(h)) => format!("Image, {w} × {h}"), _ => "Image".into() };
    }
    if c.is_sensitive { body = mask(&body); title = body.clone() }
    // A name somebody gave it goes over all that; the other title can still be searched for.
    let auto = title.clone();
    let named = c.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    if let Some(n) = named { title = n.to_owned() }
    let mut facts = Vec::new();
    if let Some(app) = c.source_app.as_deref().filter(|a| !a.is_empty()) { facts.push(("Source", overlay::app_name(app))) }
    match kind {
        Kind::Image => {
            let ext = c.image_path.as_deref().and_then(|p| p.rsplit_once('.')).map(|x| x.1.to_uppercase());
            facts.push(("Type", ext.map_or("Image".into(), |x| format!("{x} image"))));
            if let (Some(w), Some(h)) = (c.image_width, c.image_height) { facts.push(("Dimensions", format!("{w} × {h}"))) }
            if c.file_size > 0 { facts.push(("Size", bytes(c.file_size))) }
        }
        Kind::File => {
            match if files.is_empty() { origin.as_slice() } else { files.as_slice() } {
                [one] => if let Some(folder) = std::path::Path::new(one).parent().filter(|p| !p.as_os_str().is_empty()) { facts.push(("Folder", folder.display().to_string())) },
                many => facts.push(("Files", many.len().max(1).to_string())),
            }
            if c.file_size > 0 { facts.push(("Size", bytes(c.file_size))) }
        }
        Kind::Color => facts.push(("Type", "Color".into())),
        _ => {
            facts.push(("Type", kind.name().into()));
            let char_count = if body.is_ascii() { body.len() } else { body.chars().count() };
            let chars = plural(char_count, "character");
            let lines = body.lines().count();
            if !c.is_sensitive { facts.push(("Length", if lines > 1 { format!("{}, {chars}", plural(lines, "line")) } else { chars })) }
        }
    }
    if c.is_sensitive { facts.push(("Privacy", if c.expires_at.is_some() { "Secret, deleted after 5 minutes" } else { "Secret, hidden" }.into())) }
    let t = when(&c.created_at);
    if let Some(t) = t { facts.push(("Copied", ago(t, today))) }
    let mut hay = if c.is_sensitive {
        if named.is_some() { format!("{title}\n{auto}") } else { title.clone() }
    } else {
        let ocr = c.ocr_text.as_deref().unwrap_or("");
        let qr = c.qr_content.as_deref().unwrap_or("");
        let app = c.source_app.as_deref().unwrap_or("");
        let mut s = String::with_capacity(title.len() + if named.is_some() { auto.len() + 1 } else { 0 } + body.len() + ocr.len() + qr.len() + app.len() + 4);
        s.push_str(&title);
        s.push('\n');
        if named.is_some() { s.push_str(&auto); s.push('\n'); }
        s.push_str(&body);
        s.push('\n');
        s.push_str(ocr);
        s.push('\n');
        s.push_str(qr);
        s.push('\n');
        s.push_str(app);
        s
    };
    if hay.is_ascii() { hay.make_ascii_lowercase(); } else { hay = crate::ui::fold(&hay); }
    Clip {
        id: c.id.clone(),
        kind,
        mono: kind == Kind::Code,
        app: c.source_app.clone().unwrap_or_default(),
        group: t.map_or("Older", |t| group(t.date(), today)).into(),
        swatch: if kind == Kind::Color { rune::hex(body.trim()) } else { None },
        file: c.image_path.as_ref().map(PathBuf::from),
        picture: None,
        favorite: c.is_pinned,
        when: t,
        size: c.image_width.zip(c.image_height),
        ocr: c.ocr_text.clone(),
        qr: c.qr_content.clone().filter(|x| !x.trim().is_empty()),
        secret: c.is_sensitive,
        has_text: !matches!(kind, Kind::Image | Kind::File) && !body.trim().is_empty(),
        paths: if files.is_empty() { c.image_path.iter().cloned().collect() } else { files },
        origin,
        html: c.html_content.clone().filter(|_| kind == Kind::Rich && !c.is_sensitive),
        rich: Default::default(),
        doc: Default::default(),
        inside: Default::default(),
        bytes: if c.file_size > 0 { c.file_size } else { body.len() as u64 },
        named: named.is_some(),
        title, body, facts, hay, auto,
    }
}
fn snip(x: db::Snippet, today: NaiveDate) -> Snip {
    Snip {
        icon: snip_icon(x.icon.as_deref()),
        icon_name: x.icon.clone(),
        hay: crate::ui::fold(&format!("{}\n{}\n{}\n{}", x.name, x.keyword, x.content, x.tags.join(" "))),
        last_used: x.last_used_at.as_deref().and_then(when).map_or("Never".into(), |t| ago(t, today)),
        id: x.id, name: x.name, keyword: x.keyword, body: x.content, tags: x.tags, used: x.use_count,
    }
}

/// Opens a web link in the browser Windows has for them. Asked through the shell that takes a moment, so the
/// browser itself is started, and never on the thread that draws.
pub fn open_url(link: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // Carbon has the keyboard now, and may let the browser come forward with it.
    // SAFETY: takes no pointers.
    unsafe { AllowSetForegroundWindow(ASFW_ANY).ok() };
    if carbon_engine::paths::quiet() { return carbon_engine::paths::noted("link", link) }
    let link = link.to_owned();
    std::thread::spawn(move || if !browse(&link) && !shell_open(&link) { paste::log_diag("[OPEN] Windows couldn't open a link") });
}
fn browse(link: &str) -> bool {
    use std::os::windows::process::CommandExt;
    let web = link.get(..8).is_some_and(|x| x.eq_ignore_ascii_case("https://")) || link.get(..7).is_some_and(|x| x.eq_ignore_ascii_case("http://"));
    if !web { return false }
    let Some((app, args)) = browser().as_deref().and_then(split_command) else { return false };
    if !args.contains("%1") || !std::path::Path::new(&app).is_file() { return false }
    std::process::Command::new(app).raw_arg(args.replace("%1", &plain_link(link))).spawn().is_ok()
}
/// A link that stays one word on a command line.
fn plain_link(link: &str) -> String {
    link.chars().map(|c| match c { '"' => "%22".into(), c if c.is_whitespace() || c.is_control() => { let mut b = [0; 4]; c.encode_utf8(&mut b).bytes().map(|b| format!("%{b:02X}")).collect() } c => c.to_string() }).collect()
}
/// The command of the browser chosen in Windows.
fn browser() -> Option<String> {
    use windows::{Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_COMMAND, AssocQueryStringW}, core::{PWSTR, w}};
    let mut buf = [0u16; 2048];
    let mut n = buf.len() as u32;
    // SAFETY: writes at most `n` characters into `buf`.
    unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_COMMAND, w!("https"), w!("open"), PWSTR(buf.as_mut_ptr()), &raw mut n) }.ok().ok()?;
    Some(String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0)?]))
}
/// Has Windows open a link or a folder with whatever it has for it.
fn shell_open(what: &str) -> bool {
    use windows::{Win32::{System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize}, UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}}, core::{HSTRING, PCWSTR, w}};
    // SAFETY: the string outlives the call, and COM is let go again on the thread that took it.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(what), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if com.is_ok() { CoUninitialize() }
        r.0 as usize > 32
    }
}
/// Shows where something is: a folder opens, a file is picked out in the folder it is in. Explorer does the
/// second, whatever app opens folders here: others are told only the folder, or go looking for the name.
fn show_in_folder(path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    let at = std::path::PathBuf::from(shell_path(path));
    if carbon_engine::paths::quiet() { carbon_engine::paths::noted("folder", path); return if at.exists() { Ok(()) } else { Err("That file isn’t there any more".into()) } }
    // SAFETY: takes no pointers.
    unsafe { AllowSetForegroundWindow(ASFW_ANY).ok() };
    if at.is_dir() { std::thread::spawn(move || shell_open(&at.to_string_lossy())); return Ok(()) }
    if !at.exists() { return Err("That file isn’t there any more".into()) }
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", at.display())).spawn().map(|_| ()).map_err(|e| e.to_string())
}
/// A path as the shell knows it: only its own slashes, no quotes and no long-path mark.
fn shell_path(path: &str) -> String {
    let p = path.trim().trim_matches('"').replace('/', "\\");
    p.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(p)
}
/// Where a clip is on this computer: the file it was copied from while that is there, or else Carbon's own copy.
fn whereabouts(c: &Clip) -> Option<String> {
    c.origin.iter().chain(&c.paths).find(|p| std::path::Path::new(&shell_path(p)).exists()).or(c.paths.first()).or(c.origin.first()).cloned()
}
/// `"C:\app.exe" --open "%1"` as the app and the rest.
fn split_command(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let (app, rest) = if let Some(x) = line.strip_prefix('"') { x.split_once('"')? } else { line.split_once(' ').unwrap_or((line, "")) };
    (!app.is_empty()).then(|| (app.to_owned(), rest.trim().to_owned()))
}

fn tray_menu(paused: bool, session: bool) -> Vec<rune::TrayItem> {
    use rune::TrayItem as I;
    let row = |id: &str, name: &str| I::Action { id: id.into(), label: name.into(), enabled: true };
    let pause = if paused { row("resume", "Resume capture") } else { I::Submenu { label: "Pause capture".into(), enabled: true, items: vec![row("pause-5", "For 5 minutes"), row("pause-15", "For 15 minutes"), row("pause-60", "For 1 hour"), row("pause-0", "Until I resume")] } };
    vec![row("open", "Open Carbon"), row("overlay", "Quick overlay"), I::Separator, row("session", if session { "End the work session" } else { "Start a work session" }), pause, row("settings", "Settings"), I::Separator, row("quit", "Quit Carbon")]
}

/// What a window needs from Windows once it is open. Clicks in the clear margin around it, where only its
/// shadow is, go to whatever is behind it. With `front` it also takes the keyboard from the app being
/// typed in: Windows allows that only to the app that had the last key press, and a snippet's keyword
/// is typed somewhere else, so an empty mouse event is sent first. No app sees it.
pub fn settle(app: AppHandle<Carbon>, w: rune::WindowHandle, front: bool, wake: Arc<Gate>) {
    std::thread::spawn(move || {
        use rune::raw_window_handle::RawWindowHandle;
        use std::time::Duration;
        use windows::Win32::{Foundation::{HWND, POINT, RECT}, UI::HiDpi::GetDpiForWindow,
            UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetWindowRect, IsWindow, IsWindowVisible, IsZoomed}};
        // Rune answers this on the main thread only.
        let find = || {
            let (tx, rx) = std::sync::mpsc::channel();
            let w = w.clone();
            app.update(move |_: &mut Carbon, _: &mut Tx| {
                let h = w.with_raw_handle(|h| match h.as_raw() { RawWindowHandle::Win32(h) => Some(h.hwnd.get()), _ => None }).ok().flatten();
                if let Some(h) = h { plain_touchpad(HWND(h as _)) }
                tx.send(h).ok();
            });
            rx.recv_timeout(Duration::from_secs(5)).ok().flatten().map(|h| HWND(h as _))
        };
        let (mut hwnd, mut through, mut tries) = (HWND::default(), false, if front { 100 } else { 0 });
        while !w.is_closed() {
            // SAFETY: plain calls on a window that may be gone; each then fails and changes nothing.
            unsafe {
                if !IsWindow(hwnd).as_bool() { match find() { Some(h) => (hwnd, through) = (h, false), None => { std::thread::sleep(Duration::from_millis(20)); continue } } }
                if !IsWindowVisible(hwnd).as_bool() {
                    if tries > 0 || wake.is_open() { std::thread::sleep(Duration::from_millis(5)); }
                    else { wake.wait_while_closed(|| w.is_closed() || IsWindowVisible(hwnd).as_bool()); }
                    continue;
                }
                if tries > 0 {
                    let now = GetForegroundWindow();
                    if now == hwnd { tries = 0; std::thread::sleep(Duration::from_millis(12)); continue }
                    tries -= 1;
                    come_forward(hwnd, tries < 96);
                }
                let (mut r, mut p) = (RECT::default(), POINT::default());
                // A drag sees to this itself, at every step.
                if !carbon_engine::drag::active() && GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0 && GetAsyncKeyState(i32::from(VK_RBUTTON.0)) >= 0 && GetCursorPos(&mut p).is_ok() && GetWindowRect(hwnd, &mut r).is_ok() {
                    let k = GetDpiForWindow(hwnd) as f32 / 96.0 * scale_of(SIZE.load(Ordering::Relaxed));
                    let [x, top, bottom] = overlay::MARGIN.map(|m| (m * k) as i32);
                    let on_window = p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
                    let outside = on_window && !IsZoomed(hwnd).as_bool() && (p.x < r.left + x || p.x >= r.right - x || p.y < r.top + top || p.y >= r.bottom - bottom);
                    if outside != through {
                        through = outside;
                        let w = w.clone();
                        app.update(move |_: &mut Carbon, _: &mut Tx| { w.set_click_through(outside).ok(); });
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    });
}

// ---- Actions ----

impl Carbon {
    pub fn reload(&mut self) {
        self.pics.forget();
        let Some(e) = &self.engine else { return };
        crate::pics::sweep();
        let today = chrono::Local::now().date_naive();
        let kept = self.selected_clip(At::Overlay).map(|c| c.id.clone());
        match e.db.get_overlay_entries(RECENT) {
            Ok(rows) => self.clips = rows.iter().map(|c| clip(c, today)).collect(),
            Err(e) => paste::log_diag(&format!("[LOAD] history: {e}")),
        }
        self.pics.warm(&self.clips);
        if let Ok(mut rows) = e.db.list_snippets() {
            rows.sort_by(|a, b| b.use_count.cmp(&a.use_count));
            self.snips = rows.into_iter().map(|x| snip(x, today)).collect();
        }
        self.collections = e.db.list_collections().unwrap_or_default();
        self.homes.clear();
        for (id, name) in e.db.memberships().unwrap_or_default() { self.homes.entry(id).or_default().push(crate::ui::fold(&name)) }
        self.pages = e.db.pages().unwrap_or_default().into_iter().collect();
        self.merged = e.db.merged().unwrap_or_default().into_iter().collect();
        *self.trail.borrow_mut() = None;
        self.reminders = e.db.reminders().unwrap_or_default().into_iter().map(|r| (r.id, (r.at, r.rang))).collect();
        self.tables = e.db.tables().unwrap_or_default().into_iter().collect();
        carbon_engine::remind::wait_for(self.reminders.values().filter(|r| !r.1).map(|r| r.0).min());
        carbon_engine::toast::keep(|tag| if tag == "list" { self.reminders.values().any(|r| r.1) } else { self.reminders.get(tag).is_some_and(|r| r.1) });
        self.queued = queue::list();
        let on = self.collections.iter().any(|c| c.recording && !c.is_locked);
        self.stack = self.queued.iter().filter_map(|id| queue::clip(&e.db, id)).map(|c| clip(&c, today)).collect();
        (self.eviction_gens, self.day) = (e.db.eviction_gens(), today);
        self.refresh();
        // The tray's menu says whether a session is on.
        if self.tray_session != on { self.tray_session = on; self.show_pause() }
        // The same clip stays selected when a new one arrives above it, unless the top one was.
        if self.overlay.sel > 0 && self.overlay.tab == Tab::Clips && let Some(id) = kept {
            self.select_clip(At::Overlay, &id);
        }
        self.reread_library();
    }

    /// Reads the library again after something changed. History shows `lib.all` itself, so which clip is
    /// chosen has to be noted before that goes, or a newer clip above it would leave its neighbour chosen.
    fn reread_library(&mut self) {
        let kept = self.selected_clip(At::Library).map(|c| c.id.clone()).filter(|_| self.lib.pane.sel > 0);
        self.lib.all = None;
        if !self.lib.shown { return }
        self.load_library();
        if let Some(id) = kept { self.select_clip(At::Library, &id) }
    }
    /// Everything in the library's open section. The database already leaves locked clips out of the rest.
    pub fn load_library(&mut self) {
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        let kept = self.selected_clip(At::Library).map(|c| c.id.clone()).filter(|_| self.lib.pane.sel > 0);
        let gated = self.gated().is_some();
        let today = chrono::Local::now().date_naive();
        let read = |col: Option<&str>| match db.get_library_entries(col) {
            Ok(rows) => Some(rows.iter().map(|c| clip(c, today)).collect::<Vec<_>>()),
            Err(e) => { paste::log_diag(&format!("[LOAD] library: {e}")); None }
        };
        // The history is read once; History borrows `lib.all` without cloning, and other sections filter it.
        if self.lib.all.is_none() { self.lib.all = read(None); self.lib.stats = db.get_stats().ok(); }
        let part = |has: &dyn Fn(&Clip) -> bool| self.lib.all.iter().flatten().filter(|c| has(c)).cloned().collect::<Vec<_>>();
        let rows = match &self.lib.view {
            _ if gated => Some(vec![]),
            View::History => Some(vec![]),
            View::Favorites => Some(part(&|c| c.favorite)),
            View::Reminders => Some(crate::remind::sorted(self.lib.all.as_deref().unwrap_or_default(), &self.reminders, self.now())),
            View::Kind(k) => Some(part(&|c| c.kind == *k)),
            View::Collection(id) => read(Some(id)),
            View::Snippets => Some(vec![]),
        };
        if let Some(rows) = rows { self.lib.clips = rows }
        self.refresh();
        if let Some(id) = kept { self.select_clip(At::Library, &id) }
    }

    /// The library's shortcut: opens it, brings it forward, or puts it away when it is in front.
    pub fn summon_library(&mut self, tx: &mut Tx) {
        if self.lib.shown && self.at == At::Library { if !self.opened[1].fresh() { self.hide_library(tx) } return }
        self.opened[1] = Opened { seen: Some(std::time::Instant::now()), ..Opened::now() };
        if self.shown { self.hide_overlay(tx) } else { paste::save_target_window() }
        self.name_target();
        self.at = At::Library;
        let first = !self.lib.shown;
        self.lib.shown = true;
        self.lib.wake.set(true);
        self.cancel_trim();
        self.bring_back();
        if first { self.load_library() }
        self.ahead(At::Library);
        let live = self.lib.window.as_ref().filter(|w| !w.is_closed()).cloned();
        match live {
            Some(w) => match tx.activation_token() { Some(token) => w.activate(token), None => w.open() },
            None => self.open_library_window(true),
        }
    }
    fn name_target(&mut self) {
        paste::keep_watch(true);
        let name = paste::get_target_app_name().unwrap_or_default();
        if name != self.overlay.target { paste::log_diag(&format!("[TARGET] Paste to {name:?}")); self.overlay.target = name }
    }
    /// "Paste to" names the app a paste would go to now, whatever was opened, closed or switched to since.
    pub fn retarget(&mut self) { if self.shown || self.lib.shown { paste::refresh_target(); self.name_target() } }
    /// Opens the library, or brings it forward if it is open already.
    pub fn show_library(&mut self, tx: &mut Tx) {
        if self.lib.shown && self.at == At::Library { if let Some(w) = &self.lib.window { w.open() } } else { self.summon_library(tx) }
        let (Some(app), Some(w)) = (self.engine.as_ref().map(|e| e.window.clone()), self.lib.window.clone()) else { return };
        // A press on a notification isn't a press on Carbon, so Windows may need to be asked more than once.
        std::thread::spawn(move || for n in 0..40 {
            use rune::raw_window_handle::RawWindowHandle;
            use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible}};
            std::thread::sleep(std::time::Duration::from_millis(20));
            let (tx, rx) = std::sync::mpsc::channel();
            let w = w.clone();
            app.update(move |s: &mut Carbon, _: &mut Tx| { tx.send(w.with_raw_handle(|h| match h.as_raw() { RawWindowHandle::Win32(h) => Some(h.hwnd.get()), _ => None }).ok().flatten().filter(|_| s.lib.shown)).ok(); });
            let Ok(Some(h)) = rx.recv_timeout(std::time::Duration::from_secs(2)) else { return };
            // SAFETY: plain calls on a window that may be gone; each then fails and changes nothing.
            unsafe {
                if !IsWindowVisible(HWND(h as _)).as_bool() { continue }
                if GetForegroundWindow() == HWND(h as _) { return }
                come_forward(HWND(h as _), n >= 3);
            }
        });
    }
    /// `show` false only makes the window, so that the first press of the shortcut finds it ready.
    fn open_library_window(&mut self, show: bool) {
        let Some(e) = &self.engine else { return };
        let fit = |x| outer(x, self.size());
        let mut look = rune::WindowOptions::default();
        look.visible = show;
        let look = look.borderless(true).transparent(true).windows(|w| w.undecorated_shadow(false).exclude_from_capture(HIDDEN.load(Ordering::SeqCst)));
        let spec = rune::SharedWindowSpec::new("library", "Carbon", library_size(self.size()), library::view)
            .options(look).min_size(fit(library::MIN)).centered().on_key(|s: &mut Carbon, e, tx| crate::prefs::pressed(s, e, tx, |s, e, tx| overlay::stray_key(s, At::Library, e, tx)))
            .on_focus(|s: &mut Carbon, on, _| if on { s.at = At::Library; s.lib.wake.nudge() })
            .on_close(|s: &mut Carbon, _| { s.lib.window = None; s.library_gone(); s.lib.wake.nudge() });
        self.lib.wake.set(show);
        let w = e.window.open_shared_window(spec);
        settle(e.window.clone(), w.clone(), false, self.lib.wake.clone());
        self.lib.window = Some(w);
    }
    pub fn hide_library(&mut self, _tx: &mut Tx) {
        if let Some(w) = &self.lib.window { w.hide_now() }
        self.library_gone();
        self.let_go();
        self.schedule_trim();
    }
    /// Closing the library locks its collections again and lets go of the clips it held.
    fn library_gone(&mut self) {
        self.keep_text(At::Library);
        if self.sheet_at == At::Library { self.keep_read(); self.keep_table(); }
        (self.lib.shown, self.lib.col_menu, self.at, self.note, self.lib.zoom) = (false, None, At::Overlay, None, None);
        self.lib.wake.set(false);
        paste::keep_watch(self.shown);
        self.lib.unlocked.clear();
        self.lib.pin.replace_text("");
        let p = &mut self.lib.pane;
        (p.menu, p.picker, p.stack, p.picked, p.confirm) = (None, None, false, vec![], false);
        self.lifted = None;
        self.revealed = None;
        self.lib.gate = library::Gate::Unlock;
        if self.sheet_at == At::Library { self.sheet = Sheet::None }
        if self.gated().is_some() { self.lib.view = View::History }
        (self.lib.clips, self.lib.all) = (vec![], None);
        self.refresh();
    }
    /// Takes the two shortcuts, letting go of the old ones first. `None` only lets go.
    /// The answer says which one was refused and why; the other still works.
    pub fn bind(&mut self, keys: Option<[String; 2]>) -> Option<(usize, String)> {
        let window = self.engine.as_ref()?.window.clone();
        for id in self.binds.drain(..) { window.unregister_shortcut(id).ok(); }
        let mut refused = None;
        for (n, combo) in keys?.into_iter().enumerate() {
            let Ok(chord) = combo.parse::<rune::Shortcut>() else { refused = Some((n, "These keys can’t be used".into())); continue };
            match window.register_shortcut(chord, move |s: &mut Carbon, tx: &mut Tx| if n == 0 { s.summon(tx) } else { s.summon_library(tx) }) {
                Ok(id) => self.binds.push(id),
                Err(why) => { if self.prefs.refused.is_none() { paste::log_diag(&format!("[HOTKEY] {combo}: {why}")) } refused = Some((n, format!("{combo} is taken by another app"))) }
            }
        }
        refused
    }
    /// Another app, an older Carbon perhaps, has a shortcut. It is taken as soon as that app lets go of it.
    fn wait_for_keys(&self) {
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        let done = Arc::new(AtomicBool::new(false));
        std::thread::spawn(move || while !done.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let done = done.clone();
            window.update(move |s: &mut Carbon, _: &mut Tx| {
                // New keys are being chosen, which settles it.
                if s.prefs.record.is_some() { return }
                if s.binds.len() < 2 { s.prefs.refused = s.bind(Some([s.prefs.set.quick_hotkey.clone(), s.prefs.set.enlarged_hotkey.clone()])) }
                if s.binds.len() == 2 { done.store(true, Ordering::SeqCst) }
            });
        });
    }
    /// Runs once the app's loop does; Windows takes no shortcuts before that.
    pub fn launched(&mut self) {
        // Rune readies the graphics card at launch only for apps that open a window then.
        if let Some(e) = &self.engine { e.window.warm_gpu_with(rune::wgpu::Features::empty(), |_| {}) }
        self.pics.warm(&self.clips);
        if let Some(e) = &self.engine { let w = e.window.clone(); self.pics.redraw = Some(Arc::new(move || { w.update(|_: &mut Carbon, _: &mut Tx| {}); })) }
        let keys = [self.prefs.set.quick_hotkey.clone(), self.prefs.set.enlarged_hotkey.clone()];
        if let Some(refused) = self.bind(Some(keys)) { self.prefs.refused = Some(refused); self.wait_for_keys() }
        if let Some(e) = &self.engine { watch_outside(e.window.clone()) }
        carbon_engine::drag::ready();
        self.prefs.reads = carbon_engine::ocr::ready();
        self.settle_settings();
        std::thread::spawn(|| { carbon_engine::ocr::tidy(); carbon_engine::rich::tidy() });
        self.start_tray();
        self.await_reminders();
        if let Some(w) = self.engine.as_ref().map(|e| e.window.clone()) { paste::watch_windows(move || { w.update(|s: &mut Carbon, _: &mut Tx| s.retarget()); }) }
        if carbon_engine::paths::is_release() { self.check_updates() }
        self.warm();
    }
    /// Makes the overlay's window and draws it once, where nobody sees it and without taking the keyboard.
    /// Left to the first press of the shortcut, that press would wait a second or two for it.
    fn warm(&mut self) {
        let Some(e) = &self.engine else { return };
        WARMING.store(true, Ordering::SeqCst);
        e.window.set_position((-20000, -20000));
        e.window.show();
        let (one, two) = (e.window.clone(), e.window.clone());
        one.update(|_: &mut Carbon, tx: &mut Tx| tx.after_presented(|s: &mut Carbon, _, _| s.warmed()));
        // Should Windows never say it was drawn.
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(5)); two.update(|s: &mut Carbon, _: &mut Tx| s.warmed()); });
    }
    fn warmed(&mut self) {
        if !WARMING.swap(false, Ordering::SeqCst) || self.shown { return }
        hide_now();
        if let Some(e) = &self.engine { e.window.hide() }
        self.settle_settings();
        if self.lib.window.is_none() { self.open_library_window(false) }
        // So do the settings, a little later.
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1500)); window.update(|s: &mut Carbon, _: &mut Tx| s.ready_settings(false)); });
    }
    /// The overlay lost the keyboard. While it opens Windows hands that back and forth, so then it is looked
    /// at again a moment later; afterwards it means another app was chosen.
    pub fn lost_focus(&mut self, tx: &mut Tx) {
        // On the hidden desktop tests run on no window is ever in front, and Windows says so at random.
        if carbon_engine::paths::quiet() { return }
        // A file dialog of its own is in front.
        if !self.shown || HOLD.load(Ordering::SeqCst) || carbon_engine::drag::active() { return }
        let left = self.opened[0].asked.map_or(std::time::Duration::ZERO, |t| std::time::Duration::from_millis(600).saturating_sub(t.elapsed()));
        if left.is_zero() { return self.hide_overlay(tx) }
        let (Some(window), opens) = (self.engine.as_ref().map(|e| e.window.clone()), self.opens) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(left);
            window.update(move |s: &mut Carbon, tx: &mut Tx| if s.shown && s.opens == opens && HAD.load(Ordering::SeqCst) && !HOLD.load(Ordering::SeqCst) && !in_front() && !carbon_engine::drag::active() { s.hide_overlay(tx) });
        });
    }
    /// Puts what the settings say into effect outside the windows' own drawing.
    pub fn settle_settings(&self) {
        queue::TO_TOP.store(self.prefs.set.move_to_top_on_paste, Ordering::SeqCst);
        SIZE.store(self.prefs.set.interface_size, Ordering::Relaxed);
        SPEED.store(self.prefs.set.scroll_speed, Ordering::Relaxed);
        let hide = self.prefs.set.hide_from_capture;
        // Left alone unless it was ever turned on.
        if HIDDEN.swap(hide, Ordering::SeqCst) || hide { carbon_engine::system::hide_from_capture(hide) }
    }
    /// Every window gets the size its drawing now has.
    pub fn resize_windows(&self) {
        let z = self.size();
        if let Some(w) = main_window() { w.resize_instant(outer((overlay::W, overlay::H), z)) }
        if let Some(w) = &self.lib.window { w.set_size_limits(Some(outer(library::MIN, z)), None); if !self.lib.shown { w.resize_instant(library_size(z)) } }
        if let Some(w) = &self.prefs.window {
            w.resize_instant(outer((crate::prefs::W, crate::prefs::H), z));
            // It grows from its corner, so it goes back to the middle.
            let [x, top, _] = overlay::MARGIN;
            if self.prefs.shown { w.set_position(place::origin("center", (crate::prefs::W * z, crate::prefs::H * z), (x * z, top * z))) }
        }
    }
    pub fn start_tray(&mut self) {
        let Some(e) = &self.engine else { return };
        let Ok(art) = image::load_from_memory(include_bytes!("../assets/icon.png")) else { return };
        let art = art.resize(32, 32, image::imageops::FilterType::Lanczos3).to_rgba8();
        let window = e.window.clone();
        let spec = rune::TraySpec::new("carbon", "Carbon", rune::TrayIcon::rgba(art.width(), art.height(), art.into_raw())).tooltip("Carbon").menu(tray_menu(false, self.session().is_some()));
        self.tray = rune::Tray::new(spec, move |e| { window.update(move |s: &mut Carbon, tx: &mut Tx| s.on_tray(e, tx)); }).ok();
    }
    fn on_tray(&mut self, e: rune::TrayEvent, tx: &mut Tx) {
        let id = match e { rune::TrayEvent::Activate { .. } => "open".to_owned(), rune::TrayEvent::Menu(id) => id, _ => return };
        match &*id {
            "open" => if !self.lib.shown { self.summon_library(tx) },
            "overlay" => if !self.shown { self.summon(tx) },
            "settings" => self.open_settings(tx),
            "session" => { if self.session().is_none() && !self.lib.shown { self.summon_library(tx) } self.flip_session(At::Library, tx) }
            "resume" => self.resume(),
            "quit" => { carbon_engine::toast::clear(); tx.quit() }
            _ => if let (Some(m), Some(e)) = (id.strip_prefix("pause-").and_then(|m| m.parse().ok()), &self.engine) {
                let window = e.window.clone();
                e.watcher.pause_for_minutes(Some(m).filter(|m| *m > 0), move || { window.update(|s: &mut Carbon, _: &mut Tx| s.show_pause()); });
                self.show_pause()
            }
        }
    }
    pub fn resume(&mut self) { if let Some(e) = &self.engine { e.watcher.resume() } self.show_pause() }
    pub fn show_pause(&mut self) {
        let Some(e) = &self.engine else { return };
        let now = e.watcher.status();
        self.paused = now.paused;
        let Some(tray) = &self.tray else { return };
        tray.set_menu(tray_menu(now.paused, self.session().is_some()));
        tray.set_tooltip(match now.resume_at_ms.and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)) {
            Some(t) => format!("Carbon, paused until {}", t.with_timezone(&chrono::Local).format("%-I:%M %p")),
            None if now.paused => "Carbon, paused".into(),
            None => "Carbon".into(),
        });
    }

    pub fn on_event(&mut self, e: Event, _tx: &mut Tx) {
        match e {
            Event::Clip(item) => self.on_clip(item.id),
            Event::SnippetsChanged => self.reload_snippets(),
            // A paste from the stack also settles a reminder and adds to where the clip was pasted.
            Event::Queue => self.reload(),
            Event::ExpansionStatus => {}
            Event::Ask(asks, answer) => self.ask(asks, answer),
        }
    }

    fn reload_snippets(&mut self) {
        let Some(e) = &self.engine else { return };
        let today = chrono::Local::now().date_naive();
        if let Ok(mut rows) = e.db.list_snippets() {
            rows.sort_by(|a, b| b.use_count.cmp(&a.use_count));
            self.snips = rows.into_iter().map(|x| snip(x, today)).collect();
        }
        self.refresh();
    }

    /// Applies a single captured or updated clip without re-reading the entire history from SQLite.
    /// Falls back to a full `reload()` whenever more than this clip may have changed: another one expired or
    /// was trimmed, a new day began, it waits in the paste stack, or a newer one is there already (two quick
    /// copies: the first one's place is not at the top).
    pub fn on_clip(&mut self, id: String) {
        let Some(e) = &self.engine else { return };
        let db = e.db.clone();
        let gens = db.eviction_gens();
        let max_entries = self.prefs.set.max_entries as usize;
        let cap_touches_overlay = max_entries > 0 && max_entries < RECENT;
        let trim_touched_overlay = gens.1 != self.eviction_gens.1 && (self.clips.len() < RECENT || cap_touches_overlay || self.prefs.set.retention_days > 0 || self.prefs.set.retention_by_type.values().any(|&d| d > 0));
        let today = chrono::Local::now().date_naive();
        if gens.0 != self.eviction_gens.0 || trim_touched_overlay || today != self.day || self.queued.contains(&id) { return self.reload() }
        // As it is now, not as it was when the event was sent: it may have been starred or changed since.
        let Some(item) = db.get_entry_by_id(&id).ok().flatten() else { return self.reload() };
        let locked = db.is_locked_away(&id);
        if !locked && !db.is_newest_unlocked(&id) { return self.reload() }
        self.eviction_gens = gens;
        self.pics.forget();
        let kept = self.selected_clip(At::Overlay).map(|c| c.id.clone());
        self.clips.retain(|c| c.id != id);
        if !locked {
            let fresh = clip(&item, today);
            self.pics.warm(std::slice::from_ref(&fresh));
            self.clips.insert(0, fresh);
            self.clips.truncate(RECENT);
        }
        if let Some(url) = db.page_of(&id) { self.pages.insert(id.clone(), url); }
        match db.merged_in(&id) { Some(n) => { self.merged.insert(id.clone(), n); } None => { self.merged.remove(&id); } }
        if self.collections.iter().any(|c| c.recording && !c.is_locked) {
            self.collections = db.list_collections().unwrap_or_default();
            self.homes.clear();
            for (cid, name) in db.memberships().unwrap_or_default() { self.homes.entry(cid).or_default().push(crate::ui::fold(&name)) }
        }
        *self.trail.borrow_mut() = None;
        self.refresh();
        if self.overlay.sel > 0 && self.overlay.tab == Tab::Clips && let Some(kept_id) = kept {
            self.select_clip(At::Overlay, &kept_id);
        }
        self.reread_library();
    }

    /// The quick overlay's shortcut: opens it for the app in front, or puts it away.
    pub fn summon(&mut self, tx: &mut Tx) {
        let Some(e) = &self.engine else { return };
        if HOLD.load(Ordering::SeqCst) { return }
        if self.shown { if !self.opened[0].fresh() { self.hide_overlay(tx) } return }
        WARMING.store(false, Ordering::SeqCst);
        paste::save_target_window();
        std::thread::spawn(paste::capture_selection_snapshot);
        let set = e.settings.get();
        let z = self.size();
        e.window.set_position(place::origin(&set.overlay_position, (overlay::W * z, overlay::H * z), (overlay::MARGIN[0] * z, overlay::MARGIN[1] * z)));
        HAD.store(false, Ordering::SeqCst);
        match tx.activation_token() { Some(token) => e.window.activate(token), None => e.window.open() }
        self.shown = true;
        set_shown(true);
        self.cancel_trim();
        self.bring_back();
        self.opened[0] = Opened::now();
        shield();
        tx.after_presented(|s: &mut Carbon, _, _| { shield(); s.opened[0].seen = Some(std::time::Instant::now()) });
        take_keyboard();
        self.opens += 1;
        tx.animated();
        (self.at, self.inspect) = (At::Overlay, None);
        self.name_target();
        if self.sheet_in(At::Overlay).is_none() {
            self.search(At::Overlay, "");
            self.show_tab(At::Overlay, if set.overlay_default_tab == "snippets" && set.show_snippets { Tab::Snippets } else { Tab::Clips });
            self.ahead(At::Overlay);
            tx.focus("query", false);
        }
    }

    /// Runs a row of the menu: opens its page, or closes the menu and does it.
    pub fn choose(&mut self, at: At, action: Action, tx: &mut Tx) {
        // Another page of the same menu takes this one's place, so the menu itself stays.
        if !matches!(action, Action::Formats | Action::More | Action::Collect | Action::Remind) { let p = self.pane_mut(at); (p.menu, p.menu_page) = (None, Menu::Actions) }
        self.act(at, action, tx)
    }
    /// What the pill under the preview does to several clips.
    fn act_on_many(&mut self, at: At, action: Action, tx: &mut Tx) {
        let ids = self.pane(at).picked.clone();
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        let done = match action {
            Action::Queue | Action::Paste => { queue::add(&ids); self.say(format!("Added {} clips to the paste stack", ids.len()), tx); Ok(()) }
            Action::Favorite => {
                // Star them all, unless every one already is.
                let all = ids.iter().all(|id| self.clips(at).iter().any(|c| c.id == *id && c.favorite));
                db.bulk_pin_entries(&ids, !all)
            }
            Action::Collect => { let p = self.pane_mut(at); (p.menu, p.menu_page) = (Some(0), Menu::Collections); return }
            Action::Copy => {
                let texts: Vec<String> = ids.iter().filter_map(|id| self.clips(at).iter().find(|c| c.id == *id)).filter(|c| c.has_text && !c.secret).map(|c| c.body.clone()).collect();
                if texts.is_empty() { return self.say("None of these clips has text".into(), tx) }
                self.say(format!("Copied the text of {}", plural(texts.len(), "clip")), tx);
                paste::write_text_to_clipboard(&texts.join("\n"))
            }
            Action::Delete if !self.pane(at).confirm => { self.pane_mut(at).confirm = true; return }
            Action::Delete => { for id in &ids { queue::remove(id) } db.take_entries(&ids).map(|g| self.remember(g, format!("Deleted {} clips", ids.len()))) }
            _ => return,
        };
        if let Err(why) = done { self.say(why, tx) }
        if !matches!(action, Action::Favorite | Action::Copy) { self.unpick(at) }
        self.reload();
    }
    pub fn act(&mut self, at: At, action: Action, tx: &mut Tx) {
        if action == Action::Undo { return self.undo_delete(at, tx) }
        self.retarget();
        if self.picked(at) > 0 { return self.act_on_many(at, action, tx) }
        if self.pane(at).tab == Tab::Snippets { return self.act_on_snippet(at, action, tx) }
        let Some(c) = self.selected_clip(at) else { return };
        let (id, title, body, app, secret) = (c.id.clone(), c.title.clone(), c.body.clone(), c.app.clone(), c.body.contains("••••••"));
        // These only change what the window shows.
        match action {
            Action::Collect | Action::Formats | Action::More | Action::Remind => {
                let page = match action { Action::Collect => Menu::Collections, Action::Remind => Menu::Remind, Action::More => Menu::More, _ => Menu::Formats };
                let p = self.pane_mut(at);
                (p.menu, p.menu_page, p.picker, p.stack) = (Some(0), page, None, false);
                return;
            }
            Action::ReadText => return self.read_text(at, tx),
            Action::Rename => return self.rename(at, tx),
            Action::Jump => return self.jump(at, tx),
            Action::SaveFile => return self.save_file(at, tx),
            Action::TypeOut => return self.type_out(at, tx),
            Action::Split => return self.split_up(at, tx),
            Action::OpenPage => return self.open_page(at, tx),
            Action::Table => return self.open_table(at, tx),
            Action::RemindAt(_) | Action::RemindPick | Action::RemindNone => return self.remind_by(at, action, tx),
            Action::Inspect => { (self.at, self.inspect_copied) = (at, false); self.inspect = if self.inspecting(at) { None } else { self.selected_clip(at).map(|c| c.id.clone()) }; return }
            Action::OpenLink => {
                let link = body.trim().to_owned();
                if secret || !(link.starts_with("http://") || link.starts_with("https://")) { return self.say("Only web links can be opened".into(), tx) }
                if at == At::Overlay { self.hide_overlay(tx) }
                open_url(&link);
                if let Some(e) = &self.engine && self.reminders.contains_key(&id) { e.db.settle_reminder(&id); self.reload() }
                return;
            }
            Action::CopyRead => { let Some(x) = self.selected_clip(at).and_then(|c| c.ocr.clone()) else { return }; return self.copy(&x, tx) }
            Action::CopyFound => { let Some(x) = self.selected_clip(at).and_then(|c| self.insight(c)) else { return }; return self.copy(&x.copy.1, tx) }
            Action::Edit => {
                if secret || !self.selected_clip(at).is_some_and(|c| c.has_text) { return }
                // The text itself, not its formatted view, is what changes.
                let p = self.pane_mut(at);
                (p.raw, p.writing, p.query.focused) = (true, true, false);
                tx.focus("edit-text", false);
                return;
            }
            _ => {}
        }
        let Some(e) = &self.engine else { return };
        let (db, set) = (e.db.clone(), e.settings.get());
        let row = || db.get_entry_by_id(&id).ok().flatten();
        let done = match action {
            Action::Paste | Action::PlainText | Action::Format(_) | Action::PasteError | Action::Quote | Action::PastePath => {
                let Some(item) = row() else { return self.reload() };
                let part = match action {
                    Action::PasteError => { let Some(x) = self.selected_clip(at).and_then(|c| c.inside().error.clone()) else { return }; Some(x.text) }
                    Action::Quote => { let Some(x) = self.pages.get(&id) else { return }; Some(format!("{}\n\n{x}", item.text_content.as_deref().unwrap_or_default().trim_end())) }
                    _ => None,
                };
                let whole = part.is_none();
                let item = part.map_or(item, |x| paste::build_text_clip_item(&x));
                let target = paste::target_kind();
                let how = if let Action::Format(n) = action { overlay::FORMATS[n as usize].2 } else if action == Action::PastePath { paste::PasteTransform::Path }
                    // A picture has no plain text but where it is; the setting is about words only.
                    else if action == Action::PlainText { if item.content_type == "image" { paste::PasteTransform::Path } else { paste::PasteTransform::PlainText } }
                    else if !whole { paste::PasteTransform::Original }
                    else if set.paste_plain_text && item.content_type != "image" { paste::PasteTransform::PlainText }
                    else { target.as_ref().map_or(paste::PasteTransform::Original, |(exe, class)| paste::fitting(&item, exe, class, set.fit_paste, &set.paste_by_app)) };
                queue::remove(&id);
                if set.move_to_top_on_paste { db.bump_entry(&id).ok(); }
                let blocked = paste::peek_target_hwnd().filter(|t| paste::target_needs_elevation_fallback(*t));
                if let Some(target) = blocked {
                    // Windows ignores our Ctrl+V in apps run as administrator, so say what to do instead.
                    let name = paste::describe_target(target).unwrap_or_else(|| "This app".into());
                    self.say(format!("{name} runs as administrator. Press Ctrl+V to paste."), tx);
                    paste::write_clip_to_clipboard_only(&item, how).map(|_| ())
                } else {
                    self.put_away(at, tx);
                    let sent = paste::paste_item(&item, how, set.paste_deselect_after);
                    if sent.is_ok() && let Some((exe, _)) = &target { db.pasted_into(&id, exe).ok(); }
                    sent
                }
            }
            Action::Copy => {
                let Some(item) = row() else { return self.reload() };
                if set.move_to_top_on_paste { db.bump_entry(&id).ok(); }
                db.settle_reminder(&id);
                if at == At::Overlay { self.hide_overlay(tx) } else { self.say("Copied".into(), tx) }
                paste::write_clip_to_clipboard_only(&item, paste::PasteTransform::Original).map(|_| ())
            }
            Action::Queue => { queue::toggle(&id); Ok(()) }
            Action::Unmerge => db.split_merged(&id).map(|all| {
                carbon_engine::watcher::end_merge();
                queue::became(&id, &all[1..]);
                self.say(format!("Split into {} clips", all.len()), tx);
            }),
            Action::Favorite => db.toggle_pin(&id).map(|_| ()),
            Action::SaveSnippet if secret => { self.say("Secrets can't be saved as snippets.".into(), tx); return }
            Action::SaveSnippet => { let c = self.selected_clip(at); let body = if body.trim().is_empty() || c.is_some_and(|c| c.kind == Kind::Image) { c.and_then(|c| c.ocr.clone().or_else(|| c.qr.clone())).unwrap_or(body) } else { body }; self.open(at, Sheet::Snippet(SnippetDraft::from_clip(&title, &body, &app))); tx.focus("snippet-keyword", false); return }
            Action::Delete => { queue::remove(&id); db.take_entries(std::slice::from_ref(&id)).map(|g| self.remember(g, "Deleted".into())) }
            Action::CopyQr => { let Some(x) = row().and_then(|c| c.qr_content) else { return }; self.say("Copied".into(), tx); paste::write_text_to_clipboard(&x) }
            Action::Reveal => {
                let Some(path) = self.selected_clip(at).and_then(whereabouts) else { return self.say("Carbon doesn’t know where that file is".into(), tx) };
                // Only once it worked, so that there is still a window to say why not in.
                show_in_folder(&path).map(|()| if at == At::Overlay { self.hide_overlay(tx) })
            }
            Action::Uncollect => { let View::Collection(col) = &self.lib.view else { return }; db.remove_clip_from_collection(&id, col) }
            _ => return,
        };
        if let Err(why) = done { self.say(why, tx) }
        self.reload();
    }

    fn act_on_snippet(&mut self, at: At, action: Action, tx: &mut Tx) {
        let Some(x) = self.selected_snip(at) else { return };
        let (id, body) = (x.id.clone(), x.body.clone());
        let Some(e) = &self.engine else { return };
        let db = e.db.clone();
        let done = match action {
            Action::Paste | Action::PlainText | Action::Copy => {
                let copy = action == Action::Copy;
                if copy && at == At::Library { self.say("Copied".into(), tx) } else { self.put_away(at, tx) }
                std::thread::spawn(move || {
                    let (recents, all) = (db.get_recent_clip_texts(20).unwrap_or_default(), db.list_snippets().unwrap_or_default());
                    let selection = paste::get_selected_text_snapshot();
                    let Ok((text, cursor)) = expansion::expand_snippet(&body, &recents, selection.as_deref(), &all, expansion::ask) else { return };
                    let (pre, post) = match cursor { Some(n) => (text.chars().take(n).collect::<String>(), Some(text.chars().skip(n).collect::<String>())), None => (text, None) };
                    let sent = if copy { paste::write_text_to_clipboard(&(pre + post.as_deref().unwrap_or(""))) } else { paste::paste_text_into_target(&pre, post.as_deref()) };
                    match sent { Ok(()) => { db.record_snippet_use(&id).ok(); } Err(e) => paste::log_diag(&format!("[SNIPPET] {e}")) }
                });
                Ok(())
            }
            Action::SaveSnippet | Action::Edit => { let d = SnippetDraft::edit(x); self.open(at, Sheet::Snippet(d)); tx.focus("snippet-name", false); return }
            Action::Delete => db.take_snippet(&id).map(|g| { expansion::on_snippets_changed(); self.remember(g, "Deleted".into()) }),
            Action::TypeOut => return self.type_snippet(at, id, body, tx),
            Action::Duplicate => {
                let (name, tags, icon) = (format!("{} copy", x.name), x.tags.clone(), x.icon_name.clone());
                // Two snippets can't share a keyword, so the copy starts without one.
                db.create_snippet(name, String::new(), body, tags, icon, false).map(|_| expansion::on_snippets_changed())
            }
            _ => return,
        };
        if let Err(why) = done { self.say(why, tx) }
        self.reload();
    }

    pub fn save_snippet(&mut self, tx: &mut Tx) {
        let Sheet::Snippet(d) = &self.sheet else { return };
        let name = d.name.text.trim().to_owned();
        let (keyword, body) = (d.keyword.text.trim().to_owned(), d.body.text.trim_end().to_owned());
        if body.is_empty() { return self.say("Add the text to paste.".into(), tx) }
        let name = if name.is_empty() { body.lines().next().unwrap_or_default().chars().take(40).collect() } else { name };
        if let Some(other) = self.snips.iter().find(|x| !keyword.is_empty() && x.keyword.eq_ignore_ascii_case(&keyword) && Some(&x.id) != d.id.as_ref()) {
            return self.say(format!("{keyword} already inserts {}.", other.name), tx);
        }
        let tags = d.tags.clone();
        let icon = d.icon_name.clone();
        let Some(e) = &self.engine else { return self.close_sheet(tx) };
        let saved = match &d.id {
            Some(id) => {
                // Nothing here changes this flag, so it goes back as it was.
                let asks = e.db.list_snippets().unwrap_or_default().into_iter().find(|x| x.id == *id).is_none_or(|x| x.show_confirmation);
                e.db.update_snippet(id, name, keyword, body, tags, icon, asks)
            }
            None => e.db.create_snippet(name, keyword, body, tags, icon, true),
        };
        match saved {
            Ok(x) => {
                expansion::on_snippets_changed();
                let at = self.sheet_at;
                self.close_sheet(tx);
                if at == At::Library && self.lib.view != View::Snippets { self.go(View::Snippets, tx) }
                self.reload();
                self.show_tab(at, Tab::Snippets);
                let f = self.found(at);
                self.pane_mut(at).sel = f.snips.iter().position(|n| self.snips[*n].id == x.id).unwrap_or(0);
            }
            Err(why) => self.say(why, tx),
        }
    }

    pub fn save_collection(&mut self, tx: &mut Tx) {
        let Sheet::Collection(d) = &self.sheet else { return };
        let (name, color, session) = (d.name.text.trim().to_owned(), d.hex(), d.session.clone());
        if name.is_empty() { return self.say("Name the collection.".into(), tx) }
        let Some(e) = &self.engine else { return self.close_sheet(tx) };
        if let Some(id) = d.id.clone() {
            let done = e.db.rename_collection(&id, &name).and_then(|()| e.db.update_collection_color(&id, Some(color)));
            if let Err(why) = done { return self.say(why, tx) }
            self.close_sheet(tx);
            return self.reload();
        }
        let made = e.db.create_collection(name, Some(color), None);
        match made {
            Ok(c) => {
                if let Some(ids) = session {
                    if let Err(why) = e.db.add_clips_to_collection(&ids, &c.id).and_then(|()| e.db.record_into(Some(&c.id))) { return self.say(why, tx) }
                    self.say(format!("Every copy goes into {}", c.name), tx);
                }
                if let Some(clip) = self.collect.take() { self.add_to(&clip, &c.id, &c.name, tx) } self.close_sheet(tx); self.reload() }
            Err(why) => self.say(why, tx),
        }
    }
    /// Files the selected clip under the collection on row `n` of the menu; the last row makes a new one.
    pub fn collect_into(&mut self, at: At, n: usize, tx: &mut Tx) {
        let p = self.pane_mut(at);
        (p.menu, p.menu_page) = (None, Menu::Actions);
        if self.picked(at) > 0 && let Some((id, name)) = self.collections.get(n).map(|c| (c.id.clone(), c.name.clone())) {
            let ids = std::mem::take(&mut self.pane_mut(at).picked);
            let r = self.engine.as_ref().map(|e| e.db.add_clips_to_collection(&ids, &id));
            self.say(match r { Some(Err(why)) => why, _ => format!("Added {} clips to {name}", ids.len()) }, tx);
            return self.reload();
        }
        let Some(clip) = self.selected_clip(at).map(|c| c.id.clone()) else { return };
        match self.collections.get(n).map(|c| (c.id.clone(), c.name.clone())) {
            Some((id, name)) => { self.add_to(&clip, &id, &name, tx); self.reload() }
            None => { self.collect = Some(clip); self.open(at, Sheet::new_collection()); tx.focus("collection-name", false) }
        }
    }
    pub fn copy(&mut self, text: &str, tx: &mut Tx) {
        let r = paste::write_text_to_clipboard(text);
        self.say(match r { Ok(()) => "Copied".into(), Err(why) => why }, tx)
    }
    /// Copies what was found inside a clip; the button says so itself for a moment.
    pub fn copy_found(&mut self, text: &str, tx: &mut Tx) {
        if let Err(why) = paste::write_text_to_clipboard(text) { return self.say(why, tx) }
        self.inspect_copied = true;
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1600)); window.update(|s, _| s.inspect_copied = false); });
    }
    pub fn reveal(&mut self, at: At) {
        let Some(id) = self.selected_clip(at).map(|c| c.id.clone()) else { return };
        if self.revealed.as_ref().is_some_and(|x| x.0 == id) { self.revealed = None; return }
        let text = self.engine.as_ref().and_then(|e| e.db.get_entry_by_id(&id).ok().flatten()).and_then(|c| c.text_content);
        self.revealed = text.map(|t| (id, t));
    }
    fn add_to(&mut self, clip: &str, id: &str, name: &str, tx: &mut Tx) {
        let Some(e) = &self.engine else { return };
        let r = e.db.add_clip_to_collection(clip, id);
        self.say(match r { Ok(()) => format!("Added to {name}"), Err(why) => why }, tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDateTime { when(s).unwrap() }

    #[test]
    fn dates_read_like_speech() {
        let today = d("2026-12-23 10:00:00").date();
        for (at, says, under) in [
            ("2026-12-23 18:52:00", "Today, 6:52 PM", "Today"), ("2026-12-22 00:05:00", "Yesterday, 12:05 AM", "Yesterday"),
            ("2026-12-17 11:20:00", "Thursday, 11:20 AM", "This week"), ("2026-12-16 11:20:00", "16 Dec, 11:20 AM", "This month"),
            ("2025-12-24 09:05:00", "24 Dec 2025, 9:05 AM", "Older"),
        ] { assert_eq!((ago(d(at), today).as_str(), group(d(at).date(), today)), (says, under)) }
    }
    #[test]
    fn sizes() {
        assert_eq!([bytes(12), bytes(412_300), bytes(3_450_000)], ["12 bytes", "412 KB", "3.5 MB"].map(String::from));
        assert_eq!([plural(1, "line"), plural(1234567, "character")], ["1 line", "1,234,567 characters"].map(String::from));
    }
    #[test]
    fn secrets_are_hidden() {
        assert_eq!(mask("sk-abcdefghijkl3f2a"), "sk-••••••3f2a");
        assert_eq!(mask("hunter2"), "••••••••");
    }
    #[test]
    fn two_fingers_move_less_than_a_wheel_and_nothing_is_lost() {
        let (mut sum, mut left) = (0, 0.0);
        for _ in 0..1000 { let (go, rest) = scaled(-7, true, 100, left); sum += go; left = rest }
        assert!((-2942..=-2938).contains(&sum), "{sum}");
        assert_eq!(scaled(120, false, 100, 0.0).0, 91);
        assert_eq!(scaled(120, true, 200, 0.0).0, 100);
        assert_eq!(scaled(5, true, 100, -0.9).0, 2, "turning round starts afresh");
    }
    #[test]
    fn a_clip_knows_where_it_is() {
        let dir = std::env::temp_dir().join(format!("carbon where {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let here = dir.join("one & two.png"); std::fs::write(&here, "x").unwrap();
        let (here, dir) = (here.display().to_string(), dir.display().to_string());
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        // A folder's path copied as text, as from a terminal.
        let typed = db::ClipItem { content_type: "file".into(), text_content: Some(format!("{}\n", dir.replace('\\', "/"))), ..Default::default() };
        assert_eq!(whereabouts(&clip(&typed, day)).map(|p| shell_path(&p)), Some(dir.clone()));
        // A picture copied as a file, first with the file still there and then without it.
        let mut shot = db::ClipItem { content_type: "image".into(), image_path: Some(r"C:\nowhere\copy.png".into()), file_paths: serde_json::to_string(&[&here]).ok(), ..Default::default() };
        assert_eq!(whereabouts(&clip(&shot, day)), Some(here));
        shot.file_paths = Some("[\"C:\\\\gone\\\\a.png\"]".into());
        assert_eq!(whereabouts(&clip(&shot, day)).as_deref(), Some(r"C:\nowhere\copy.png"));
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn commands_split_into_app_and_words() {
        let two = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(split_command(r#""C:\My Apps\seek.exe" --open "%1""#), two(r"C:\My Apps\seek.exe", r#"--open "%1""#));
        assert_eq!(split_command("notepad.exe %1"), two("notepad.exe", "%1"));
        assert_eq!(split_command(""), None);
        assert_eq!(plain_link("https://a.b/c d\"e"), "https://a.b/c%20d%22e");
        assert_eq!(shell_path(r"\\?\C:/a folder/x.png"), r"C:\a folder\x.png");
        println!("{:?}", browser());
    }
    #[test]
    fn idle_gates_sleep_until_woken_or_stopped() {
        use std::time::{Duration, Instant};
        // A closed gate stays parked until opened, then wakes promptly.
        let gate = Arc::new(Gate::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let g = gate.clone();
        let h = std::thread::spawn(move || { g.wait_while_closed(|| false); tx.send(Instant::now()).ok(); });
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err(), "closed gate must stay asleep");
        let t = Instant::now();
        gate.set(true);
        let woke = rx.recv_timeout(Duration::from_millis(500)).expect("set(true) must wake waiter");
        assert!(woke.saturating_duration_since(t) < Duration::from_millis(200));
        h.join().unwrap();

        // A closed window nudges a parked settle thread so it exits instead of leaking.
        let gate = Arc::new(Gate::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (g, c) = (gate.clone(), closed.clone());
        let h = std::thread::spawn(move || { g.wait_while_closed(|| c.load(Ordering::SeqCst)); tx.send(()).ok(); });
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err());
        closed.store(true, Ordering::SeqCst);
        gate.nudge();
        rx.recv_timeout(Duration::from_millis(500)).expect("nudge() must wake waiter on close");
        h.join().unwrap();

        // watch_outside sleeps while hidden or held, and wakes as soon as shown && !hold.
        set_shown(false);
        set_hold(false);
        let (tx, rx) = std::sync::mpsc::channel();
        let h = std::thread::spawn(move || { wait_outside(); tx.send(()).ok(); });
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err(), "hidden overlay must keep watch_outside asleep");
        set_hold(true);
        set_shown(true);
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err(), "held overlay must stay asleep");
        // Other tests hide their overlay at the same time, which clears the same flag: then once more.
        let woke = (0..20).any(|_| { set_hold(true); set_shown(true); set_hold(false); rx.recv_timeout(Duration::from_millis(250)).is_ok() });
        assert!(woke, "clearing hold while shown must wake watch_outside");
        h.join().unwrap();
        set_shown(false);
    }
    #[test]
    fn clip_builds_exact_folded_hay_and_history_borrows_lib_all() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let ascii = db::ClipItem {
            id: "a".into(), content_type: "text".into(), title: "Hello".into(),
            text_content: Some("Line One\nLine Two".into()), source_app: Some("Code.exe".into()),
            name: Some("Custom Name".into()), ocr_text: Some("OCR".into()), qr_content: Some("QR".into()),
            ..Default::default()
        };
        let c = clip(&ascii, day);
        assert_eq!(c.hay, "custom name\nhello\nline one\nline two\nocr\nqr\ncode.exe");
        assert!(c.facts.iter().any(|(k, v)| *k == "Length" && v == "2 lines, 17 characters"));

        let uni = db::ClipItem {
            id: "u".into(), content_type: "text".into(), title: "Café".into(),
            text_content: Some("Crème brûlée".into()), ..Default::default()
        };
        let cu = clip(&uni, day);
        assert_eq!(cu.hay, "cafe\ncreme brulee\n\n\n");
        assert!(cu.facts.iter().any(|(k, v)| *k == "Length" && v == "12 characters"));

        // Library View::History borrows lib.all directly without duplicating clips into lib.clips.
        let mut s = Carbon::new();
        s.lib.view = View::History;
        s.lib.all = Some(vec![c.clone(), cu.clone()]);
        s.lib.clips = vec![];
        assert_eq!(s.clips(At::Library).len(), 2);
        assert_eq!(s.clips(At::Library)[0].id, "a");
        // Demo/filtered views with populated lib.clips still serve lib.clips.
        s.lib.view = View::Favorites;
        s.lib.clips = vec![cu.clone()];
        assert_eq!(s.clips(At::Library).len(), 1);
        assert_eq!(s.clips(At::Library)[0].id, "u");
    }
}
