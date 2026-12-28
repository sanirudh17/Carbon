//! Types a text out key by key, for places that refuse a paste: remote desktops, virtual machines,
//! some web forms. Letters the keyboard has are pressed as real keys, everything else is sent as the
//! character it is. Esc, a click, or going to another window stops it.
use crate::paste;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// More than this would keep the keyboard busy for minutes.
pub const MOST: usize = 50_000;

/// One thing to press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// A key of this keyboard, with Shift or without.
    Key { vk: u8, shift: bool },
    /// A character no single key has.
    Char(char),
    /// The end of a line. `soft`: with Shift, which chats and web pages take as a new line instead of "send".
    Line { soft: bool },
    Tab,
    /// Leaves a stand-in letter behind the caret. Editors only add a closing bracket or quote of their own
    /// where nothing follows, so with it there they add none.
    Guard,
    /// Takes the stand-in away again.
    Unguard,
    /// Off the word and back: closes a list of suggestions, which the next key would pick from.
    Nudge,
    /// Empties the new line up to the caret: the editor has already indented it.
    Clear,
    /// A bracket or a closing tag that starts a line moves it to where the editor thinks it belongs. So a
    /// letter goes before it, and is taken out again from behind that many letters.
    Shield,
    Unshield(u8),
}
/// How a program wants to be typed into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manner { pub soft: bool, pub spaces: bool, pub slow: bool, /** A code editor, which adds to what is typed. */ pub code: bool }

/// Chats send at Enter, and in a web page there is no telling what Enter does.
pub fn manner(exe: &str) -> Manner {
    let exe = exe.to_lowercase();
    let is = |list: &[&str]| list.contains(&exe.trim_end_matches(".exe"));
    let web = is(&["chrome", "msedge", "firefox", "brave", "opera", "opera_gx", "vivaldi", "arc", "zen", "thorium", "chromium", "librewolf", "waterfox", "dia", "comet"]);
    let chat = is(&["slack", "discord", "teams", "ms-teams", "whatsapp", "whatsapp.root", "telegram", "signal", "messenger", "element", "skype", "zoom", "webex", "wechat", "line", "beeper", "claude", "chatgpt", "perplexity"]);
    let far = is(&["mstsc", "msrdc", "vmware", "vmware-vmx", "vmware-view", "vmconnect", "virtualboxvm", "teamviewer", "anydesk", "parsecd", "rustdesk", "vncviewer", "tvnviewer", "wfica32", "cdviewer"]);
    // In a page Tab goes to the next field, and the rest would be typed there.
    Manner { soft: web || chat, spaces: web || chat, slow: far, code: false }
}
/// Whether a field is a code editor, by the name of its window class or of its part of a page.
pub fn is_editor(class: &str) -> bool {
    let class = class.to_lowercase();
    class == "scintilla" || class.split([' ', '.']).any(|c| matches!(c, "inputarea" | "native-edit-context" | "cm-content" | "ace_text-input") || c.starts_with("monaco-mouse-cursor"))
}
/// The class of the field in a page that has the keyboard: VS Code and its relatives, and editors on websites.
/// The terminal in the same window has another one and is typed into plainly.
fn page_field() -> String {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    // SAFETY: COM calls on a thread of their own.
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut class = String::new();
        if let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
            // A page only describes itself once something asks, which takes it a moment.
            for _ in 0..6 {
                if let Ok(e) = ui.GetFocusedElement() {
                    class = e.CurrentClassName().map(|c| c.to_string()).unwrap_or_default();
                    let kind = e.CurrentControlType().unwrap_or_default();
                    if ![UIA_PaneControlTypeId, UIA_WindowControlTypeId, UIA_DocumentControlTypeId].contains(&kind) || is_editor(&class) { break }
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        if com { CoUninitialize() }
        class
    }
}

/// What to press for a text. `key` knows the keyboard: the key a character is on, and whether with Shift.
pub fn plan(text: &str, how: Manner, key: impl Fn(char) -> Option<(u8, bool)>) -> Vec<Stroke> {
    let text = text.replace("\r\n", "\n");
    // A line break at the very end would only press Enter once more.
    let text = text.trim_end_matches(['\n', '\r', '\u{2028}', '\u{2029}']);
    let mut out = Vec::with_capacity(text.len());
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // Where the line has begun, and whether the last letter was part of a word.
    let (mut fresh, mut in_word, mut shielded) = (false, false, 0);
    if how.code && !text.is_empty() { out.push(Stroke::Guard) }
    for c in text.chars() {
        if how.code {
            if in_word && !word(c) { out.push(Stroke::Nudge) }
            in_word = word(c);
            if shielded > 0 && c.is_whitespace() { out.push(Stroke::Unshield(shielded)); shielded = 0 }
            if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\u{85}') { out.extend([Stroke::Line { soft: false }, Stroke::Clear]); fresh = true; continue }
            if shielded == 1 { shielded = 2 } else if shielded > 1 { out.push(Stroke::Unshield(2)); shielded = 0 }
            if fresh && matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<') { out.push(Stroke::Shield); shielded = 1 }
            if !c.is_whitespace() { fresh = false }
        }
        match c {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\u{85}' => out.push(Stroke::Line { soft: how.soft }),
            '\t' if how.spaces => out.extend([Stroke::Key { vk: VK_SPACE.0 as u8, shift: false }; 4]),
            '\t' => out.push(Stroke::Tab),
            // Backspace, Escape and their like would do something instead of being written.
            c if c.is_control() || matches!(c, '\u{feff}' | '\u{fffc}') => {}
            c => out.push(key(c).map_or(Stroke::Char(c), |(vk, shift)| Stroke::Key { vk, shift })),
        }
    }
    if shielded > 0 { out.push(Stroke::Unshield(shielded)) }
    if how.code && !out.is_empty() { if in_word { out.push(Stroke::Nudge) } out.push(Stroke::Unguard) }
    out
}

/// The key of a plain character on a program's keyboard layout. Keys that need AltGr or only prepare an
/// accent don't count, and neither does any while a language is written with an input method.
fn on_layout(layout: HKL, caps: bool) -> impl Fn(char) -> Option<(u8, bool)> {
    let composed = matches!(layout.0 as usize & 0x3ff, 0x04 | 0x11 | 0x12);
    move |c| {
        if layout.is_invalid() || composed || !(c.is_ascii_graphic() || c == ' ') { return None }
        // SAFETY: plain lookups.
        unsafe {
            let at = VkKeyScanExW(c as u16, layout);
            let (vk, state) = (at as u8, (at >> 8) as u8);
            if at == -1 || state > 1 || MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_CHAR, layout) & 0x8000_0000 != 0 { return None }
            // Shift and the character itself decide; Caps Lock turns letters around.
            Some((vk, (state == 1) != (caps && c.is_ascii_alphabetic())))
        }
    }
}

/// Marks what Carbon types, so its own hook can tell it from a person's keys.
const OURS: usize = 0xCA5E;
fn press(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } } }
}
fn strike(out: &mut Vec<INPUT>, vk: u16, shift: bool, layout: HKL) {
    // SAFETY: a plain lookup.
    let scan = |vk: u16| unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC, layout) } as u16;
    let (s, k) = (scan(VK_SHIFT.0), scan(vk));
    if shift { out.push(press(VK_SHIFT.0, s, KEYBD_EVENT_FLAGS(0))) }
    out.push(press(vk, k, KEYBD_EVENT_FLAGS(0)));
    out.push(press(vk, k, KEYEVENTF_KEYUP));
    if shift { out.push(press(VK_SHIFT.0, s, KEYEVENTF_KEYUP)) }
}
/// Any letter does: it is gone again before anyone reads it.
const STAND_IN: u16 = b'0' as u16;
fn far_key(out: &mut Vec<INPUT>, k: VIRTUAL_KEY, shift: bool) {
    // SAFETY: a plain lookup. These keys are told from those of the number pad by a flag.
    let scan = |k: VIRTUAL_KEY| unsafe { MapVirtualKeyW(u32::from(k.0), MAPVK_VK_TO_VSC) } as u16;
    if shift { out.push(press(VK_SHIFT.0, scan(VK_SHIFT), KEYBD_EVENT_FLAGS(0))) }
    out.push(press(k.0, scan(k), KEYEVENTF_EXTENDEDKEY));
    out.push(press(k.0, scan(k), KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP));
    if shift { out.push(press(VK_SHIFT.0, scan(VK_SHIFT), KEYEVENTF_KEYUP)) }
}
fn events(s: Stroke, layout: HKL, out: &mut Vec<INPUT>) {
    match s {
        Stroke::Guard => { strike(out, STAND_IN, false, layout); far_key(out, VK_LEFT, false) }
        Stroke::Unguard => far_key(out, VK_DELETE, false),
        Stroke::Nudge => { far_key(out, VK_RIGHT, false); far_key(out, VK_LEFT, false) }
        // With a letter first there is always something to take away, or Backspace would join two lines.
        // Home goes to the first letter, and from there to the very start.
        Stroke::Clear => { strike(out, STAND_IN, false, layout); far_key(out, VK_HOME, true); far_key(out, VK_HOME, true); strike(out, VK_BACK.0, false, layout) }
        Stroke::Shield => strike(out, STAND_IN, false, layout),
        Stroke::Unshield(n) => { for _ in 0..n { far_key(out, VK_LEFT, false) } strike(out, VK_BACK.0, false, layout); for _ in 0..n { far_key(out, VK_RIGHT, false) } }
        Stroke::Key { vk, shift } => strike(out, u16::from(vk), shift, layout),
        Stroke::Line { soft } => strike(out, VK_RETURN.0, soft, layout),
        Stroke::Tab => strike(out, VK_TAB.0, false, layout),
        Stroke::Char(c) => for unit in c.encode_utf16(&mut [0; 2]) {
            out.push(press(0, *unit, KEYEVENTF_UNICODE));
            out.push(press(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    /// This many of all.
    At(usize, usize),
    Done,
    /// Stopped by the person after this many of all.
    Stopped(usize, usize),
    Failed(String),
}

const GO: u8 = 0; const STOP: u8 = 1; const BUSY: u8 = 2; const IDLE: u8 = 3;
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static HOOK: AtomicU32 = AtomicU32::new(0);
/// Keys whose press was kept from the program, so their release is as well.
static KEPT: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];
pub fn stop() { STATE.compare_exchange(GO, STOP, Ordering::SeqCst, Ordering::SeqCst).ok(); }
pub fn active() -> bool { STATE.load(Ordering::SeqCst) != IDLE }

/// A person's keys would land between the letters, or turn them into shortcuts: a held Ctrl makes the
/// next "a" select everything. So while Carbon types they go nowhere, but Esc, Alt and the Windows key stop it.
unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = *(l.0 as *const KBDLLHOOKSTRUCT);
        if !crate::system::simulated(&k) {
            let slot = &KEPT[(k.vkCode & 0xff) as usize];
            if matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                match VIRTUAL_KEY(k.vkCode as u16) {
                    VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN => stop(),
                    key => { if key == VK_ESCAPE { stop() } slot.store(1, Ordering::SeqCst); return LRESULT(1) }
                }
            } else if slot.swap(0, Ordering::SeqCst) == 1 { return LRESULT(1) }
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}
/// Watches the keyboard until dropped.
struct Watch;
impl Watch {
    fn start() -> Watch {
        for k in &KEPT { k.store(0, Ordering::SeqCst) }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            HOOK.store(GetCurrentThreadId(), Ordering::SeqCst);
            let module = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0);
            // Makes this thread's message queue, so that the end can be posted to it.
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            tx.send(()).ok();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {}
            if let Ok(h) = hook { let _ = UnhookWindowsHookEx(h); }
        });
        rx.recv_timeout(Duration::from_secs(1)).ok();
        Watch
    }
}
impl Drop for Watch { fn drop(&mut self) { unsafe { let _ = PostThreadMessageW(HOOK.swap(0, Ordering::SeqCst), WM_QUIT, WPARAM(0), LPARAM(0)); } } }

fn down(vk: VIRTUAL_KEY) -> bool { unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 } }
/// The shortcut that started this is still under the fingers; its keys come up first.
fn let_go() {
    let held = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN];
    let end = Instant::now() + Duration::from_millis(1500);
    while held.iter().any(|k| down(*k)) && Instant::now() < end { std::thread::sleep(Duration::from_millis(10)) }
    let still: Vec<INPUT> = [VK_LCONTROL, VK_RCONTROL, VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN].into_iter().filter(|k| down(*k)).map(|k| press(k.0, 0, KEYEVENTF_KEYUP)).collect();
    if !still.is_empty() { unsafe { SendInput(&still, size_of::<INPUT>() as i32); } }
}

/// Types `text` into the app Carbon was opened over, on a thread of its own, then goes back over `back`
/// characters. `tell` hears how it goes.
pub fn start(text: String, back: usize, tell: impl Fn(Typed) + Send + 'static) {
    if text.chars().count() > MOST { return tell(Typed::Failed(format!("Too long to type out: more than {MOST} characters"))) }
    if STATE.compare_exchange(IDLE, BUSY, Ordering::SeqCst, Ordering::SeqCst).is_err() { return }
    let target = paste::take_target();
    if crate::paths::quiet() { crate::paths::noted("type", &text); STATE.store(IDLE, Ordering::SeqCst); return tell(Typed::Done) }
    std::thread::spawn(move || {
        let end = run(&text, back, target, &tell);
        STATE.store(IDLE, Ordering::SeqCst);
        paste::log_diag(&format!("[TYPE] {}", match &end { Typed::Done => "done".into(), x => format!("{x:?}") }));
        tell(end);
    });
}
fn run(text: &str, back: usize, target: Option<isize>, tell: &dyn Fn(Typed)) -> Typed {
    // The window that was in front needs a moment to be there again.
    std::thread::sleep(Duration::from_millis(50));
    if let Some(h) = target { paste::refocus_blocking(h) }
    let_go();
    std::thread::sleep(Duration::from_millis(120));
    let (front, mine) = unsafe { let h = GetForegroundWindow(); let mut p = 0; GetWindowThreadProcessId(h, Some(&mut p)); (h, p == std::process::id()) };
    if front.0.is_null() || mine || target.is_some_and(|t| t != front.0 as isize && !paste::same_app(HWND(t as *mut _), front)) { return Typed::Failed("The other window didn’t come back to the front".into()) }
    let exe = paste::get_window_exe_name(front).unwrap_or_default();
    let mut how = manner(&exe);
    let (layout, caps, field) = unsafe {
        let thread = GetWindowThreadProcessId(front, None);
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let field = GetGUIThreadInfo(thread, &mut g).ok().map(|_| g.hwndFocus).filter(|h| !h.0.is_null()).unwrap_or(front);
        (GetKeyboardLayout(GetWindowThreadProcessId(field, None)), GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0, field)
    };
    let class = paste::get_window_class_name(field);
    let page = paste::get_window_class_name(front);
    how.code = !how.slow && (is_editor(&class) || (page.starts_with("Chrome_WidgetWin") || page.starts_with("Mozilla")) && is_editor(&page_field()));
    paste::log_diag(&format!("[TYPE] into {exe} class={class} code={}", how.code));
    let list = plan(text, how, on_layout(layout, caps));
    let all = list.len();
    if all == 0 { return Typed::Failed("There is nothing in this clip to type".into()) }
    let _watch = Watch::start();
    STATE.store(GO, Ordering::SeqCst);
    let (mut at, mut quiet, mut told) = (0, 0, Instant::now());
    let mut keys = Vec::new();
    tell(Typed::At(0, all));
    while at < all {
        if STATE.load(Ordering::SeqCst) == STOP || down(VK_LBUTTON) || down(VK_RBUTTON) || unsafe { GetForegroundWindow() } != front {
            // The stand-in is still behind the caret, unless a click has moved that.
            if how.code && at > 0 && !down(VK_LBUTTON) && !down(VK_RBUTTON) && unsafe { GetForegroundWindow() } == front {
                keys.clear();
                events(Stroke::Unguard, layout, &mut keys);
                unsafe { SendInput(&keys, size_of::<INPUT>() as i32); }
            }
            return Typed::Stopped(at, all)
        }
        keys.clear();
        let from = at;
        // A few letters at a time; a new line or a Tab by itself, as programs do something at those.
        while at < all && at - from < if how.slow { 1 } else { 4 } {
            let alone = matches!(list[at], Stroke::Line { .. } | Stroke::Tab | Stroke::Guard | Stroke::Unguard | Stroke::Clear | Stroke::Unshield(_));
            if alone && at > from { break }
            events(list[at], layout, &mut keys);
            at += 1;
            if alone { break }
        }
        let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) } as usize;
        if sent < keys.len() {
            // Shift must not stay down.
            unsafe { SendInput(&[press(VK_SHIFT.0, 0, KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32); }
            return Typed::Failed(if sent == 0 && from == 0 { "Windows doesn’t let Carbon type there".into() } else { format!("Windows stopped it after {from} of {all} characters") });
        }
        let line = matches!(list[at - 1], Stroke::Line { .. } | Stroke::Tab | Stroke::Guard | Stroke::Clear | Stroke::Unshield(_));
        std::thread::sleep(Duration::from_millis(if how.slow { 14 } else if line { 24 } else { 14 }));
        // A program that is behind gets time to catch up.
        let ok = unsafe { SendMessageTimeoutW(field, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None).0 != 0 };
        quiet = if ok { 0 } else { quiet + 1 };
        if quiet >= 4 { return Typed::Failed(format!("The app stopped answering after {at} of {all} characters")) }
        if told.elapsed().as_millis() > 90 { told = Instant::now(); tell(Typed::At(at, all)) }
    }
    for part in (0..back).collect::<Vec<_>>().chunks(8) {
        keys.clear();
        for _ in part { keys.push(press(VK_LEFT.0, 0x4B, KEYEVENTF_EXTENDEDKEY)); keys.push(press(VK_LEFT.0, 0x4B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP)) }
        unsafe { SendInput(&keys, size_of::<INPUT>() as i32); }
        std::thread::sleep(Duration::from_millis(14));
    }
    Typed::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A US keyboard, as far as these tests need one.
    fn us(c: char) -> Option<(u8, bool)> {
        Some(match c { 'a'..='z' => (c.to_ascii_uppercase() as u8, false), 'A'..='Z' => (c as u8, true), '0'..='9' => (c as u8, false), ' ' => (0x20, false), '!' => (b'1', true), _ => return None })
    }
    fn key(vk: u8, shift: bool) -> Stroke { Stroke::Key { vk, shift } }
    #[test]
    fn letters_are_keys_and_the_rest_is_itself() {
        assert_eq!(plan("aB1!é😀", Manner::default(), us), [key(b'A', false), key(b'B', true), key(b'1', false), key(b'1', true), Stroke::Char('é'), Stroke::Char('😀')]);
        let mut out = vec![];
        events(Stroke::Char('😀'), HKL::default(), &mut out);
        let units: Vec<u16> = out.iter().map(|i| unsafe { i.Anonymous.ki.wScan }).collect();
        assert_eq!(units, [0xD83D, 0xD83D, 0xDE00, 0xDE00], "both halves, each pressed and let go");
    }
    #[test]
    fn lines_never_send_a_message_by_surprise() {
        let (hard, soft) = (Stroke::Line { soft: false }, Stroke::Line { soft: true });
        assert_eq!(plan("a\r\nb\rc\nd\n\r\n", manner("notepad.exe"), us), [key(b'A', false), hard, key(b'B', false), hard, key(b'C', false), hard, key(b'D', false)], "none at the very end");
        for app in ["Slack.exe", "chrome.exe", "Discord.exe", "WhatsApp.Root.exe"] { assert_eq!(plan("a\nb", manner(app), us)[1], soft, "{app}") }
        assert_eq!(plan("a\tb", manner("notepad.exe"), us)[1], Stroke::Tab);
        assert_eq!(plan("a\tb", manner("msedge.exe"), us).len(), 6, "Tab would leave a web field");
        assert!(manner("mstsc.exe").slow);
    }
    /// An editor that indents a new line like the one before and one step more after an opening bracket, closes
    /// brackets where nothing follows, and goes to the first letter at Home, then to the start of the line.
    struct Editor { text: Vec<char>, at: usize, from: usize }
    impl Editor {
        fn start(&self) -> usize { self.text[..self.at].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1) }
        fn put(&mut self, s: &str) { let (a, b) = (self.at.min(self.from), self.at.max(self.from)); self.text.splice(a..b, s.chars()); self.at = a + s.chars().count(); self.from = self.at }
        fn letter(&mut self, c: char) {
            let open = self.text.get(self.at).is_none_or(|n| n.is_whitespace() || ")]}".contains(*n));
            let pair = match c { '(' => ')', '{' => '}', '[' => ']', '"' => '"', _ => '\0' };
            self.put(&c.to_string());
            let line: String = self.text[self.start()..self.at].iter().collect();
            if matches!(line.trim_start(), "{" | "}" | ")" | "]" | "</") { let start = self.start(); self.text.splice(start..start, "      ".chars()); self.at += 6; self.from = self.at }
            if pair != '\0' && open { let at = self.at; self.put(&pair.to_string()); (self.at, self.from) = (at, at) }
        }
        fn press(&mut self, s: Stroke, name: impl Fn(u8, bool) -> char) {
            match s {
                Stroke::Key { vk, shift } => self.letter(name(vk, shift)),
                Stroke::Char(c) => self.letter(c),
                Stroke::Tab => self.put("\t"),
                Stroke::Line { .. } => {
                    let line: String = self.text[self.start()..self.at].iter().collect();
                    let mut new = format!("\n{}", line.chars().take_while(|c| c.is_whitespace()).collect::<String>());
                    if line.trim_end().ends_with(['{', '(', '[']) { new += "    " }
                    self.put(&new)
                }
                Stroke::Guard => { self.letter('0'); self.at -= 1; self.from = self.at }
                Stroke::Unguard => { self.text.remove(self.at); }
                Stroke::Nudge => {}
                Stroke::Clear => {
                    self.letter('0');
                    for _ in 0..2 { let start = self.start(); let first = start + self.text[start..].iter().take_while(|c| c.is_whitespace() && **c != '\n').count(); self.at = if self.at == first { start } else { first } }
                    assert_ne!(self.at, self.from, "Backspace would join two lines");
                    self.put("")
                }
                Stroke::Shield => self.letter('0'),
                Stroke::Unshield(n) => { let at = self.at - n as usize - 1; assert_eq!(self.text.remove(at), '0'); self.at -= 1; self.from = self.at }
            }
        }
    }
    #[test]
    fn an_editor_ends_up_with_exactly_the_text() {
        let keys = "(){}[]\"; =<>/";
        let find = |c: char| us(c).or_else(|| keys.find(c).map(|n| (200 + n as u8, false)));
        let name = |vk: u8, shift: bool| if vk >= 200 { keys.as_bytes()[vk as usize - 200] as char } else if shift { vk as char } else { (vk as char).to_ascii_lowercase() };
        for text in ["fn main() {\n    let a = [1, 2];\n    if a {\n        say(\"hi\");\n    }\n}", "a\n\n    b\n  c", "f(\n(\n[", "a\n<b>\n</b>\n<\n}{\n})\n)\n  {\nb", "if x {\n\tgo(1)\n}", "one line (left open"] {
            for around in ["", "    old\nmore"] {
                let mut e = Editor { text: around.chars().collect(), at: 0, from: 0 };
                for s in plan(text, Manner { code: true, ..Manner::default() }, find) { e.press(s, name) }
                assert_eq!(e.text.iter().collect::<String>(), format!("{text}{around}"));
                assert_eq!(e.at, text.chars().count(), "the caret is behind what was typed");
            }
        }
    }
    #[test]
    fn editors_are_known_by_their_field() {
        for c in ["Scintilla", "inputarea monaco-mouse-cursor-text", "native-edit-context", "cm-content cm-lineWrapping", "ace_text-input"] { assert!(is_editor(c), "{c}") }
        for c in ["xterm-helper-textarea", "Edit", "Chrome_WidgetWin_1", "", "content"] { assert!(!is_editor(c), "{c}") }
        assert!(!plan("a(b\nc", Manner::default(), us).iter().any(|s| matches!(s, Stroke::Guard | Stroke::Clear | Stroke::Nudge | Stroke::Unguard)));
    }
    #[test]
    fn nothing_that_acts_is_typed() { assert_eq!(plan("\u{8}\u{1b}\u{7f}\u{feff}a\0", Manner::default(), us), [key(b'A', false)]); assert!(plan("\n\n", Manner::default(), us).is_empty()) }
    #[test]
    fn this_keyboard_gives_back_what_was_asked() {
        // SAFETY: plain lookups in this thread's own layout.
        unsafe {
            let layout = GetKeyboardLayout(0);
            for caps in [false, true] {
                let find = on_layout(layout, caps);
                for c in (' '..='~').filter(|c| c.is_ascii()) {
                    let Some((vk, shift)) = find(c) else { continue };
                    let (mut state, mut out) = ([0u8; 256], [0u16; 8]);
                    if shift { state[VK_SHIFT.0 as usize] = 0x80 }
                    if caps { state[VK_CAPITAL.0 as usize] = 1 }
                    let n = ToUnicodeEx(u32::from(vk), 0, &state, &mut out, 4, layout);
                    assert_eq!((n, char::from_u32(u32::from(out[0]))), (1, Some(c)), "caps {caps}");
                }
            }
        }
    }
}
