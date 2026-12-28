use crate::db::{DbState, Snippet};
use crate::settings::SettingsState;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use crate::{Bus, Event};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern,
    UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, VK_BACK, VK_CONTROL,
    VK_LWIN, VK_RWIN, VK_MENU, VK_SHIFT,
    VK_PACKET, VK_TAB, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT,
    VK_ESCAPE, VK_CAPITAL,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCaretPos, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
    PostThreadMessageW, SendMessageTimeoutW, SetWindowsHookExW, UnhookWindowsHookEx, GUI_CARETBLINKING,
    GUITHREADINFO, HHOOK, KBDLLHOOKSTRUCT, KBDLLHOOKSTRUCT_FLAGS, WH_KEYBOARD_LL, WH_MOUSE_LL,
    SMTO_ABORTIFHUNG, SMTO_BLOCK,
    WM_KEYDOWN, WM_LBUTTONUP, WM_QUIT, WM_SYSKEYDOWN, GetMessageW, TranslateMessage,
    DispatchMessageW, MSG, HC_ACTION,
};

// ---------------------------------------------------------------------------
// Public status for Settings UI
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExpansionStatus {
    Off,
    NotYetActive,
    Active,
}

// ---------------------------------------------------------------------------
// Trie for O(L) longest-suffix lookup
// ---------------------------------------------------------------------------

struct TrieNode {
    children: HashMap<char, usize>,
    terminal: Option<TrieTerminal>,
}

struct TrieTerminal {
    snippet_id: String,
    keyword: String, // original case
}

pub struct KeywordTrie {
    nodes: Vec<TrieNode>,
    // keyword_lower -> snippet_id for quick prefix checks
    keywords: HashMap<String, String>,
}

impl KeywordTrie {
    fn new() -> Self {
        Self {
            nodes: vec![TrieNode {
                children: HashMap::new(),
                terminal: None,
            }],
            keywords: HashMap::new(),
        }
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.nodes.push(TrieNode {
            children: HashMap::new(),
            terminal: None,
        });
        self.keywords.clear();
    }

    fn insert(&mut self, keyword: &str, snippet_id: String) {
        let lower = keyword.to_lowercase();
        if lower.is_empty() {
            return;
        }
        // If duplicate keyword, keep first (do not overwrite)
        if self.keywords.contains_key(&lower) {
            return;
        }
        // Insert reversed keyword into trie
        let rev: Vec<char> = lower.chars().rev().collect();
        let mut idx = 0usize;
        for ch in rev {
            let next = {
                let node = &self.nodes[idx];
                node.children.get(&ch).copied()
            };
            let next_idx = if let Some(n) = next {
                n
            } else {
                let new_idx = self.nodes.len();
                self.nodes.push(TrieNode {
                    children: HashMap::new(),
                    terminal: None,
                });
                self.nodes[idx].children.insert(ch, new_idx);
                new_idx
            };
            idx = next_idx;
        }
        self.nodes[idx].terminal = Some(TrieTerminal {
            snippet_id: snippet_id.clone(),
            keyword: keyword.to_string(),
        });
        self.keywords.insert(lower, snippet_id);
    }

    /// Find longest suffix of `buffer_lower` that equals a keyword.
    /// Returns (keyword_len_chars, snippet_id, keyword_original)
    fn find_longest_suffix(&self, buffer_lower: &str) -> Option<(usize, String, String)> {
        if buffer_lower.is_empty() || self.nodes.len() <= 1 {
            return None;
        }
        let rev: Vec<char> = buffer_lower.chars().rev().collect();
        let mut idx = 0usize;
        let mut best: Option<(usize, String, String)> = None;
        for ch in &rev {
            let next = {
                let node = &self.nodes[idx];
                node.children.get(ch).copied()
            };
            match next {
                Some(n) => {
                    idx = n;
                    if let Some(term) = &self.nodes[idx].terminal {
                        let kw_len = term.keyword.chars().count();
                        best = Some((kw_len, term.snippet_id.clone(), term.keyword.clone()));
                    }
                }
                None => break,
            }
        }
        best
    }

    fn is_prefix_of_longer(&self, keyword_lower: &str) -> bool {
        for kw in self.keywords.keys() {
            if kw.len() > keyword_lower.len() && kw.starts_with(keyword_lower) {
                return true;
            }
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------

struct ExpansionContext {
    db: Arc<DbState>,
    settings: Arc<SettingsState>,
    app_handle: Bus,
}

static EXPANSION_CTX: Mutex<Option<ExpansionContext>> = Mutex::new(None);
static HOOK_HANDLE: Mutex<Option<isize>> = Mutex::new(None);
static MOUSE_HOOK_HANDLE: Mutex<Option<isize>> = Mutex::new(None);
static HOOK_THREAD_ID: Mutex<Option<u32>> = Mutex::new(None);
static TYPING_BUFFER: Mutex<String> = Mutex::new(String::new());
static LAST_HWND: Mutex<Option<isize>> = Mutex::new(None);
static LAST_KEY_TIME: Mutex<Option<Instant>> = Mutex::new(None);
static TRIE: std::sync::LazyLock<RwLock<KeywordTrie>> = std::sync::LazyLock::new(|| RwLock::new(KeywordTrie::new()));
static ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

// For debouncing prefix-overlap matches: generation counter so older pending tasks abort
static PENDING_GEN: Mutex<u64> = Mutex::new(0);

// Our own process id (foreground check) so keys typed inside Carbon windows
// never feed the expansion hook.
static OUR_PID: AtomicU32 = AtomicU32::new(0);
// The hwnd of the app where the keyword was typed (for refocusing the target
// after an argument prompt steals focus).
static LAST_MATCH_HWND: Mutex<Option<isize>> = Mutex::new(None);

/// What was typed after the keyword that is being replaced, so quick typing isn't lost or eaten.
/// `None` once something else happened there: Enter, an arrow or a click moved the caret away.
static SINCE: Mutex<Option<String>> = Mutex::new(None);

/// Lock without panicking on a poisoned mutex: a panic here would take the whole engine down.
fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// Asks the interface for every value at once. `None` when cancelled, or when another question takes
/// its place. Waiting blocks nothing else: other keywords keep working meanwhile.
pub fn ask(asks: Vec<crate::template::Ask>) -> Option<HashMap<String, String>> {
    let bus = lock_recover(&EXPANSION_CTX).as_ref().map(|c| c.app_handle.clone())?;
    let (tx, rx) = std::sync::mpsc::channel();
    bus.send(Event::Ask(asks, tx));
    rx.recv().ok().flatten()
}

// ---------------------------------------------------------------------------
// Init / shutdown / settings sync
// ---------------------------------------------------------------------------

pub fn init_expansion(app_handle: Bus, db: Arc<DbState>, settings: Arc<SettingsState>) {
    // Remember our own process id — keys typed inside Carbon windows are
    // never treated as expansion input.
    OUR_PID.store(std::process::id(), std::sync::atomic::Ordering::SeqCst);
    // Ensure trie starts empty but valid
    {
        let mut trie = TRIE.write().unwrap();
        if trie.nodes.is_empty() {
            *trie = KeywordTrie::new();
        }
    }
    *EXPANSION_CTX.lock().unwrap() = Some(ExpansionContext {
        db: db.clone(),
        settings: settings.clone(),
        app_handle: app_handle.clone(),
    });

    let enabled = settings.get().snippet_expansion_enabled;
    ENABLED.store(enabled, Ordering::SeqCst);
    if enabled {
        // Build trie then install hook
        rebuild_trie();
        install_hook();
    } else {
        uninstall_hook();
    }
}

pub fn on_snippets_changed() {
    if ENABLED.load(Ordering::SeqCst) {
        rebuild_trie();
    }
}

/// Install/uninstall the hook to match `enabled` without touching settings.json.
/// Used when `save_settings` has already persisted the flag.
pub fn set_hook_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    if enabled {
        rebuild_trie();
        install_hook();
    } else {
        uninstall_hook();
        *TYPING_BUFFER.lock().unwrap() = String::new();
        *LAST_HWND.lock().unwrap() = None;
        *LAST_KEY_TIME.lock().unwrap() = None;
    }
}

pub fn get_expansion_status() -> ExpansionStatus {
    if !ENABLED.load(Ordering::SeqCst) {
        return ExpansionStatus::Off;
    }
    if HOOK_INSTALLED.load(Ordering::SeqCst) {
        // Verify hook handle still valid
        let h = HOOK_HANDLE.lock().unwrap();
        if h.is_some() {
            return ExpansionStatus::Active;
        }
    }
    ExpansionStatus::NotYetActive
}

pub fn rebuild_trie() {
    let snippets = {
        let ctx_guard = EXPANSION_CTX.lock().unwrap();
        let Some(ctx) = ctx_guard.as_ref() else { return };
        ctx.db.list_snippets().unwrap_or_default()
    };
    let mut trie = TRIE.write().unwrap();
    trie.clear();
    // Ensure nodes has root
    if trie.nodes.is_empty() {
        trie.nodes.push(TrieNode {
            children: HashMap::new(),
            terminal: None,
        });
    }
    for sn in snippets {
        let kw = sn.keyword.trim();
        if kw.is_empty() {
            continue;
        }
        trie.insert(kw, sn.id.clone());
    }
    crate::paste::log_diag(&format!(
        "[EXPANSION] Rebuilt trie with {} keywords",
        trie.keywords.len()
    ));
}

// ---------------------------------------------------------------------------
// Hook install / uninstall (dedicated thread with message loop)
// ---------------------------------------------------------------------------

fn install_hook() {
    if HOOK_INSTALLED.load(Ordering::SeqCst) {
        let h = HOOK_HANDLE.lock().unwrap();
        if h.is_some() {
            return;
        }
    }
    // Spawn thread that installs hooks and pumps messages
    std::thread::spawn(|| unsafe {
        let hmodule = GetModuleHandleW(None).unwrap_or_default();
        let hinstance = windows::Win32::Foundation::HINSTANCE(hmodule.0);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hinstance, 0);
        // Mouse hook only feeds a non-blocking channel; all UI Automation work
        // runs on the dedicated worker below, never on this hook thread.
        let mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hinstance, 0);
        if let Ok(mh) = mouse_hook {
            *MOUSE_HOOK_HANDLE.lock().unwrap() = Some(mh.0 as isize);
        }
        match hook {
            Ok(h) => {
                crate::paste::log_diag(&format!("[EXPANSION] Keyboard hook installed: {:?}", h));
                *HOOK_HANDLE.lock().unwrap() = Some(h.0 as isize);
                HOOK_INSTALLED.store(true, Ordering::SeqCst);
                // Notify UI
                if let Some(ctx) = EXPANSION_CTX.lock().unwrap().as_ref() {
                    ctx.app_handle.send(Event::ExpansionStatus);
                }
                // Message loop required for LL hooks
                let mut msg = MSG::default();
                let tid = windows::Win32::System::Threading::GetCurrentThreadId();
                *HOOK_THREAD_ID.lock().unwrap() = Some(tid);
                // Windows drops a hook without a word when the PC was once too busy to answer in time.
                // Putting it in anew every minute, while nobody types, brings it back.
                windows::Win32::UI::WindowsAndMessaging::SetTimer(HWND::default(), 0, 60_000, None);
                let mut h = h;
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_TIMER {
                        let idle = LAST_KEY_TIME.lock().map_or(true, |t| t.is_none_or(|t| t.elapsed() > Duration::from_secs(3)));
                        if idle && let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hinstance, 0) {
                            let _ = UnhookWindowsHookEx(h);
                            h = new;
                            *lock_recover(&HOOK_HANDLE) = Some(h.0 as isize);
                            if let Ok(new) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hinstance, 0) {
                                if let Some(old) = lock_recover(&MOUSE_HOOK_HANDLE).replace(new.0 as isize) { let _ = UnhookWindowsHookEx(HHOOK(old as *mut _)); }
                            }
                        }
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                // Cleanup on exit (unhook on the same thread the hooks belong to)
                let _ = UnhookWindowsHookEx(h);
                if let Some(mv) = MOUSE_HOOK_HANDLE.lock().unwrap().take() {
                    let _ = UnhookWindowsHookEx(HHOOK(mv as *mut _));
                }
                HOOK_INSTALLED.store(false, Ordering::SeqCst);
                *HOOK_HANDLE.lock().unwrap() = None;
                *HOOK_THREAD_ID.lock().unwrap() = None;
                crate::paste::log_diag("[EXPANSION] Hook thread message loop exited, hooks removed");
            }
            Err(e) => {
                crate::paste::log_diag(&format!("[EXPANSION] Failed to install keyboard hook: {:?}", e));
                if let Some(mv) = MOUSE_HOOK_HANDLE.lock().unwrap().take() {
                    let _ = UnhookWindowsHookEx(HHOOK(mv as *mut _));
                }
                HOOK_INSTALLED.store(false, Ordering::SeqCst);
                if let Some(ctx) = EXPANSION_CTX.lock().unwrap().as_ref() {
                    ctx.app_handle.send(Event::ExpansionStatus);
                }
            }
        }
    });
}

fn uninstall_hook() {
    let tid_opt = HOOK_THREAD_ID.lock().unwrap().take();
    if let Some(tid) = tid_opt {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        crate::paste::log_diag("[EXPANSION] Sent WM_QUIT to hook thread");
    }
    let hook_opt = HOOK_HANDLE.lock().unwrap().take();
    if let Some(h) = hook_opt {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(h as *mut _));
        }
    }
    let mouse_opt = MOUSE_HOOK_HANDLE.lock().unwrap().take();
    if let Some(h) = mouse_opt {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(h as *mut _));
        }
    }
    HOOK_INSTALLED.store(false, Ordering::SeqCst);
    if let Some(ctx) = EXPANSION_CTX.lock().unwrap().as_ref() {
        ctx.app_handle.send(Event::ExpansionStatus);
    }
}

// ---------------------------------------------------------------------------
// Low-level hook procs — must be extremely cheap, never block
// ---------------------------------------------------------------------------

/// Foreground-window pid check shared by the mouse hook and its worker:
/// never run UI Automation against our own windows (the WebView2 renderer),
/// which is what used to contend with Carbon's UI thread and stall clicks
/// on the Settings toggle.
fn foreground_window_is_ours() -> bool {
    let my_pid = OUR_PID.load(Ordering::Relaxed);
    if my_pid == 0 {
        return false;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid != my_pid {
            let root = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                fg,
                windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
            );
            if !root.0.is_null() {
                GetWindowThreadProcessId(root, Some(&mut pid));
            }
        }
        pid == my_pid
    }
}

/// Single reusable worker that captures the current text selection after a
/// mouse click — restores `{selection}` support (e.g. the seeded `/select`
/// snippet) without the resource costs that broke it before:
///  • the hook proc does only a non-blocking channel send (no COM, no threads);
///  • the worker blocks on `recv()` while idle → zero CPU outside clicks;
///  • rapid clicks are drained/coalesced into a single pass;
///  • a foreground pid re-check guarantees we never probe our own windows.
static MOUSE_SELECTION_TX: std::sync::LazyLock<Mutex<Option<std::sync::mpsc::Sender<()>>>> =
    std::sync::LazyLock::new(|| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("carbon-selection-worker".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    // Coalesce rapid successive clicks (double-click, drag-select)
                    while rx.try_recv().is_ok() {}
                    // Let the click settle so the target app updates its selection
                    std::thread::sleep(Duration::from_millis(90));
                    if foreground_window_is_ours() {
                        continue;
                    }
                    if let Some(sel) = try_get_uia_selection() {
                        crate::paste::set_selected_text_snapshot(Some(sel));
                    }
                }
            })
            .ok();
        Mutex::new(Some(tx))
    });

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 as u32 == WM_LBUTTONUP {
        // Cheap checks only — no COM, no allocations, never block.
        if !foreground_window_is_ours() {
            // The caret is somewhere else now, so what was typed before no longer stands in front of it.
            moved();
            if let Ok(guard) = MOUSE_SELECTION_TX.try_lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(());
                }
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 {
        return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
    }
    let w = wparam.0 as u32;
    if w != WM_KEYDOWN && w != WM_SYSKEYDOWN {
        return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
    }
    if !ENABLED.load(Ordering::Relaxed) {
        return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
    }
    let kbd = *(lparam.0 as *const KBDLLHOOKSTRUCT);
    // Ignore injected events (our own SendInput)
    if crate::system::simulated(&kbd) {
        return CallNextHookEx(HHOOK::default(), code, wparam, lparam);
    }
    // Quick check: if hook not installed flag, still pass through
    // Handle the key — must be non-blocking and fast
    handle_key_quick(kbd.vkCode, kbd.flags);
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

/// Forgets what was typed: the caret went elsewhere.
fn moved() {
    if let Ok(mut b) = TYPING_BUFFER.try_lock() { b.clear() }
    if let Ok(mut s) = SINCE.try_lock() { *s = None }
}
fn held(vk: u16) -> bool { unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk)) < 0 } }

fn handle_key_quick(vk_code: u32, _flags: KBDLLHOOKSTRUCT_FLAGS) {
    // This runs in hook thread context — must be cheap and not panic.
    // We use try_lock to avoid blocking if contested.
    let now = Instant::now();

    // Check inactivity reset (15s)
    let should_reset_inactivity = {
        if let Ok(last) = LAST_KEY_TIME.try_lock() {
            if let Some(t) = *last {
                now.duration_since(t) > Duration::from_secs(15)
            } else {
                false
            }
        } else {
            false
        }
    };
    if should_reset_inactivity {
        if let Ok(mut buf) = TYPING_BUFFER.try_lock() {
            buf.clear();
        }
    }
    // Update last key time
    if let Ok(mut lt) = LAST_KEY_TIME.try_lock() {
        *lt = Some(now);
    }

    // Check window switch — foreground window
    let fg_hwnd = unsafe { GetForegroundWindow() };
    let fg_isize = fg_hwnd.0 as isize;

    // Keys typed inside Carbon itself never feed the buffer or trigger snippets.
    {
        let my_pid = OUR_PID.load(std::sync::atomic::Ordering::SeqCst);
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(fg_hwnd, Some(&mut pid));
            if pid == 0 || pid != my_pid {
                let root = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                    fg_hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
                );
                if !root.0.is_null() {
                    GetWindowThreadProcessId(root, Some(&mut pid));
                }
            }
        }
        if pid != 0 && pid == my_pid {
            if let Ok(mut buf) = TYPING_BUFFER.try_lock() {
                buf.clear();
            }
            return;
        }
    }

    let window_changed = {
        if let Ok(mut last_hwnd) = LAST_HWND.try_lock() {
            let prev = *last_hwnd;
            if prev != Some(fg_isize) {
                *last_hwnd = Some(fg_isize);
                prev.is_some() // if there was a previous window, it's a switch
            } else {
                false
            }
        } else {
            false
        }
    };
    if window_changed {
        if let Ok(mut buf) = TYPING_BUFFER.try_lock() {
            buf.clear();
        }
    }

    // Keys that move the caret, or leave the field.
    const RESET_VKS: [u32; 12] = [
        VK_LEFT.0 as u32, VK_RIGHT.0 as u32, VK_UP.0 as u32, VK_DOWN.0 as u32, VK_TAB.0 as u32, VK_HOME.0 as u32, VK_END.0 as u32,
        VK_PRIOR.0 as u32, VK_NEXT.0 as u32, VK_ESCAPE.0 as u32, 0x0D, 0x2E, // Enter, Delete
    ];
    if RESET_VKS.contains(&vk_code) { return moved() }

    // The hook's thread never sees key messages, so only the live state of each key can be trusted.
    let (ctrl, alt, win) = (held(VK_CONTROL.0), held(VK_MENU.0), held(VK_LWIN.0) || held(VK_RWIN.0));
    // Ctrl and Alt together are AltGr, which types characters on many keyboards.
    if win || ctrl != alt {
        // The key itself going down is not a combination yet.
        if !matches!(vk_code, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5) { moved() }
        return;
    }

    if vk_code == VK_BACK.0 as u32 {
        if let Ok(mut buf) = TYPING_BUFFER.try_lock() { buf.pop(); }
        // One more than was typed since eats into the keyword itself.
        if let Ok(mut s) = SINCE.try_lock() { if s.as_mut().is_some_and(|s| s.pop().is_none()) { *s = None } }
        return;
    }

    let Some(ch) = typed(vk_code, fg_hwnd, ctrl && alt) else { return };
    if let Ok(mut s) = SINCE.try_lock() { if let Some(s) = s.as_mut() { s.push(ch) } }

    let ch_lower = ch.to_lowercase().next().unwrap_or(ch);
    let matched = {
        let mut buf = lock_recover(&TYPING_BUFFER);
        buf.push(ch_lower);
        // Cap at 256 chars: keep most recent 256
        if buf.chars().count() > 256 {
            let trimmed: String = buf.chars().skip(buf.chars().count() - 256).collect();
            *buf = trimmed;
        }
        // Check for match (blocking read — rebuild holds write for <1ms, must not miss first keystroke)
        let trie = TRIE.read().unwrap_or_else(|e| e.into_inner());
        trie.find_longest_suffix(&buf)
    };

    if let Some((kw_len, snippet_id, keyword)) = matched {
        crate::paste::log_diag(&format!("[EXPANSION] Matched keyword '{}' len {} -> snippet {}", keyword, kw_len, snippet_id));
        // Check if this keyword is prefix of longer keyword -> debounce
        let is_prefix = {
            let trie = TRIE.read().unwrap();
            trie.is_prefix_of_longer(&keyword.to_lowercase())
        };
        let fg_capture = fg_isize;
        *lock_recover(&SINCE) = Some(String::new());
        // Increment generation
        let generation = {
            let mut g = PENDING_GEN.lock().unwrap();
            *g += 1;
            *g
        };
        // Dispatch async off hook
        if is_prefix {
            // Debounce 320ms to allow longer keyword to be typed
            let kw_clone = keyword.clone();
            let sid_clone = snippet_id.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(320));
                // Check if generation still current and buffer still matches same keyword (and no longer match now exists)
                let current_gen = *PENDING_GEN.lock().unwrap();
                if current_gen != generation {
                    return; // newer keystroke already dispatched another match
                }
                // Re-check buffer
                let current_buf = TYPING_BUFFER.lock().unwrap().clone();
                let current_lower = current_buf.to_lowercase();
                let trie_guard = TRIE.read().unwrap();
                if let Some((cur_len, cur_id, _kw)) = trie_guard.find_longest_suffix(&current_lower) {
                    // If current longest is longer than pending, let that pending handle it (it will have its own dispatch)
                    if cur_len > kw_len {
                        return;
                    }
                    // If current no longer matches the pending keyword, abort
                    if cur_id != sid_clone {
                        return;
                    }
                    drop(trie_guard);
                    // Still matches pending — proceed
                    dispatch_expansion(sid_clone, kw_len, fg_capture);
                    // Clear buffer after dispatch (so expanded text not retrigger)
                    TYPING_BUFFER.lock().unwrap().clear();
                } else {
                    // No longer matches — abort
                }
                let _ = kw_clone; // keep
            });
        } else {
            // Immediate dispatch
            dispatch_expansion(snippet_id, kw_len, fg_capture);
            // Clear buffer (keyword consumed)
            if let Ok(mut buf) = TYPING_BUFFER.try_lock() {
                buf.clear();
            }
        }
    }
}

/// The character a key types in the window in front, on the keyboard layout used there.
fn typed(vk: u32, window: HWND, altgr: bool) -> Option<char> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, ToUnicodeEx};
    let mut keys = [0u8; 256];
    unsafe {
        if held(VK_SHIFT.0) { keys[VK_SHIFT.0 as usize] = 0x80 }
        if altgr { keys[VK_CONTROL.0 as usize] = 0x80; keys[VK_MENU.0 as usize] = 0x80 }
        if GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0 { keys[VK_CAPITAL.0 as usize] = 1 }
        // The numbers beside the keyboard only type while Num Lock is on, and then they come as their own keys.
        keys[0x90] = 1;
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(window, None));
        let mut out = [0u16; 8];
        // 4: look without disturbing an accent that is being typed.
        let n = ToUnicodeEx(vk, MapVirtualKeyW(vk, MAPVK_VK_TO_VSC), &keys, &mut out, 4, layout);
        if n < 1 { return None }
        char::decode_utf16(out[..n as usize].iter().copied()).next()?.ok().filter(|c| !c.is_control())
    }
}

fn dispatch_expansion(snippet_id: String, keyword_len: usize, hwnd_at_match: isize) {
    *LAST_MATCH_HWND.lock().unwrap() = Some(hwnd_at_match);
    // Heavy work off hook thread
    std::thread::spawn(move || {
        if let Err(e) = handle_expansion(snippet_id, keyword_len, hwnd_at_match) {
            crate::paste::log_diag(&format!("[EXPANSION] handle_expansion failed: {}", e));
        }
    });
}

fn handle_expansion(snippet_id: String, keyword_len: usize, hwnd_at_match: isize) -> Result<(), String> {
    // Re-check gates before delete
    if !ENABLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    // Verify target window still same and valid
    let current_fg = unsafe { GetForegroundWindow() };
    if current_fg.0 as isize != hwnd_at_match {
        crate::paste::log_diag("[EXPANSION] Target window changed before delete — abort, leave typed text");
        return Ok(());
    }
    if unsafe { !IsWindow(current_fg).as_bool() } {
        return Ok(());
    }
    // Check password field via UIA (best approximation)
    if is_password_field(current_fg) {
        crate::paste::log_diag("[EXPANSION] Focused control appears to be password field — abort, reset buffer");
        TYPING_BUFFER.lock().unwrap().clear();
        return Ok(());
    }

    // Load snippet
    let snippet = {
        let ctx_guard = EXPANSION_CTX.lock().unwrap();
        let Some(ctx) = ctx_guard.as_ref() else {
            return Err("No expansion context".to_string());
        };
        let snips = ctx.db.list_snippets()?;
        snips.into_iter().find(|s| s.id == snippet_id)
    };
    let Some(snippet) = snippet else {
        return Err("Snippet not found".to_string());
    };

    let before = lock_recover(&SINCE).clone();
    // Resolve placeholder content (heavy) — off the hook thread
    let (final_text, cursor_offset) = match expand_with_cursor(&snippet) {
        Ok(v) => v,
        Err(e) if e == "argument_cancelled" => {
            crate::paste::log_diag("[EXPANSION] Argument prompt cancelled — abort, leave typed text");
            // Prompt was resolved/advanced already; nothing to clean up here.
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let mut pre_text: String = match cursor_offset { Some(off) => final_text.chars().take(off).collect(), None => final_text.clone() };
    let mut post_text = cursor_offset.map(|off| final_text.chars().skip(off).collect::<String>());

    // Gate re-check before delete — restoring activation AFTER the argument
    // sequence, not after every argument: bouncing focus back to the target
    // between prompts (and to the prompt at the next show) was the visible
    // jump on arg-to-arg transitions. Restore it here only when foreground is
    // the prompt window itself (it owned activation for the sequence) or
    // unsettled (just-hidden prompt, fg NULL): if the USER switched away
    // mid-sequence the paste still aborts, exactly as before.
    if !ENABLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut current_fg2 = unsafe { GetForegroundWindow() };
    if current_fg2.0 as isize != hwnd_at_match {
        let fg_is_prompt = foreground_window_is_ours();
        let fg_unsettled = current_fg2.0 as isize == 0;
        if fg_is_prompt || fg_unsettled {
            crate::paste::log_diag(
                "[EXPANSION] restoring target activation after argument sequence",
            );
            crate::paste::refocus_blocking(hwnd_at_match);
            current_fg2 = unsafe { GetForegroundWindow() };
        }
    }
    if current_fg2.0 as isize != hwnd_at_match {
        crate::paste::log_diag("[EXPANSION] Window changed before delete (second check) — abort");
        return Ok(());
    }
    if is_password_field(current_fg2) {
        return Ok(());
    }

    // Let the app take in the keyword's last letter, and count what followed it.
    std::thread::sleep(Duration::from_millis(35));
    let Some(since) = lock_recover(&SINCE).take().zip(before).map(|(now, before)| if now.starts_with(&before) { now } else { before }) else {
        crate::paste::log_diag("[EXPANSION] The caret moved away from the keyword — abort, leave typed text");
        return Ok(());
    };
    match &mut post_text { Some(p) => p.push_str(&since), None => pre_text.push_str(&since) }
    let keyword_typed = format!("{}{since}", snippet.keyword);
    let keyword_len = keyword_len + since.chars().count();
    let use_uia = try_uia_replace(&keyword_typed, keyword_len, &pre_text, post_text.as_deref());
    if use_uia {
        crate::paste::log_diag("[EXPANSION] UIA replacement succeeded");
        post_expansion_success(&snippet, &final_text);
        return Ok(());
    }

    // Fallback: synthetic input
    // Delete keyword
    // Re-check before delete (already did), now delete
    // If delete check fails, we already returned; so delete
    crate::paste::log_diag(&format!("[EXPANSION] Deleting {} chars of keyword", keyword_len));
    // An address bar puts its guess behind the caret, selected; the first Backspace would only take that.
    if guess_behind(&keyword_typed) { send_key(0x2E); std::thread::sleep(Duration::from_millis(15)); }
    send_backspaces(keyword_len);

    // Gate re-check before insert
    if !ENABLED.load(Ordering::SeqCst) {
        // We already deleted — restore keyword to avoid half-deleted mess
        crate::paste::log_diag("[EXPANSION] Disabled before insert — restoring keyword");
        send_text_via_keystrokes(&keyword_typed);
        return Ok(());
    }
    let current_fg3 = unsafe { GetForegroundWindow() };
    if current_fg3.0 as isize != hwnd_at_match {
        crate::paste::log_diag("[EXPANSION] Window changed before insert — restoring keyword");
        send_text_via_keystrokes(&keyword_typed);
        return Ok(());
    }
    if is_password_field(current_fg3) {
        send_text_via_keystrokes(&keyword_typed);
        return Ok(());
    }

    // Choose delivery method based on length and clipboard state
    let is_short_single_line = final_text.chars().count() <= 100 && !final_text.contains('\n') && !final_text.contains('\r');
    if is_short_single_line {
        crate::paste::log_diag("[EXPANSION] Using keystroke path (short single-line)");
        send_text_via_keystrokes(&pre_text);
        if let Some(post) = post_text {
            send_text_via_keystrokes(&post);
            // Move caret back over post
            let n = post.chars().count();
            if n > 0 {
                send_left_arrows(n);
            }
        }
    } else {
        // Longer/multiline: try clipboard paste if restorable
        crate::paste::log_diag("[EXPANSION] Trying clipboard paste fallback");
        let clipboard_ok = try_clipboard_paste(&pre_text, post_text.as_deref(), keyword_len);
        if !clipboard_ok {
            crate::paste::log_diag("[EXPANSION] Clipboard not restorable (image/empty/unreadable) — fallback to keystrokes");
            send_text_via_keystrokes(&pre_text);
            if let Some(post) = post_text {
                send_text_via_keystrokes(&post);
                let n = post.chars().count();
                if n > 0 {
                    send_left_arrows(n);
                }
            }
        }
    }

    post_expansion_success(&snippet, &final_text);
    Ok(())
}

fn post_expansion_success(snippet: &Snippet, expanded_text: &str) {
    let bus = {
        let guard = lock_recover(&EXPANSION_CTX);
        guard.as_ref().map(|ctx| { let _ = ctx.db.record_snippet_use(&snippet.id); ctx.app_handle.clone() })
    };
    if let Some(bus) = bus { bus.send(Event::SnippetsChanged) }
    crate::paste::log_diag(&format!("[EXPANSION] Expanded '{}' -> {} chars", snippet.keyword, expanded_text.chars().count()));
}

/// Text to paste and the characters before `{cursor}`. Asks for arguments first, all together.
fn expand_with_cursor(snippet: &Snippet) -> Result<(String, Option<usize>), String> {
    let (recents, snippets) = {
        let guard = lock_recover(&EXPANSION_CTX);
        let Some(ctx) = guard.as_ref() else { return Ok((snippet.content.clone(), None)) };
        (ctx.db.get_recent_clip_texts(20).unwrap_or_default(), ctx.db.list_snippets().unwrap_or_default())
    };
    let selection = try_get_uia_selection().or_else(crate::paste::get_selected_text_snapshot);
    expand_snippet(&snippet.content, &recents, selection.as_deref(), &snippets, ask)
}

pub fn expand_snippet(content: &str, recents: &[String], selection: Option<&str>, snippets: &[Snippet], ask: impl FnOnce(Vec<crate::template::Ask>) -> Option<HashMap<String, String>>) -> Result<(String, Option<usize>), String> {
    let find = |name: &str| snippets.iter().find(|s| s.name.to_lowercase() == name.to_lowercase()).map(|s| s.content.clone());
    let asks = crate::template::asks(content, &find);
    let args = if asks.is_empty() { HashMap::new() } else { ask(asks).ok_or("argument_cancelled")? };
    let cx = crate::template::Context { now: chrono::Local::now().naive_local(), recents, selection, args: &args, snippet: &find };
    let out = crate::template::expand(content, &cx);
    Ok((out.text(), out.cursor))
}


pub fn try_get_uia_selection() -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: Result<IUIAutomation, _> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
        if let Ok(automation) = automation {
            if let Ok(element) = automation.GetFocusedElement() {
                let pattern: Result<windows::Win32::UI::Accessibility::IUIAutomationTextPattern, _> =
                    element.GetCurrentPatternAs(windows::Win32::UI::Accessibility::UIA_TextPatternId);
                if let Ok(tp) = pattern {
                    if let Ok(selection_array) = tp.GetSelection() {
                        if let Ok(len) = selection_array.Length() {
                            if len > 0 {
                                if let Ok(range) = selection_array.GetElement(0) {
                                    if let Ok(bstr) = range.GetText(-1) {
                                        let s = bstr.to_string();
                                        if !s.trim().is_empty() {
                                            return Some(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Win32 EM_GETSEL fallback for standard Edit / RichEdit controls
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
            if GetGUIThreadInfo(tid, &mut info).is_ok() && !info.hwndFocus.0.is_null() {
                let mut start = 0u32;
                let mut end = 0u32;
                // Bounded send: a plain SendMessageW blocks the shortcut thread
                // until the target app pumps it — a hung/busy target stalled
                // every picker AND main open with no upper bound. On timeout
                // this falls through to None (no selection), same as a UIA miss.
                let mut sm_res = 0usize;
                SendMessageTimeoutW(
                    info.hwndFocus,
                    0x00B0, // EM_GETSEL
                    WPARAM(&mut start as *mut _ as usize),
                    LPARAM(&mut end as *mut _ as isize),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    100,
                    Some(&mut sm_res as *mut usize),
                );
                if end > start && (end - start) < 100_000 {
                    let len = GetWindowTextLengthW(info.hwndFocus);
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        let read = GetWindowTextW(info.hwndFocus, &mut buf);
                        if read > 0 {
                            let text = String::from_utf16_lossy(&buf[..read as usize]);
                            let chars: Vec<char> = text.chars().collect();
                            if (end as usize) <= chars.len() {
                                let sel_slice: String = chars[start as usize..end as usize].iter().collect();
                                if !sel_slice.trim().is_empty() {
                                    return Some(sel_slice);
                                }
                            }
                        }
                    }
                }
            }
        }

        None
    }
}

fn is_password_field(_hwnd: HWND) -> bool {
    // Best approximation via UI Automation where feasible
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: Result<IUIAutomation, _> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
        let Ok(automation) = automation else {
            return false;
        };
        // Try GetFocusedElement (covers focused control inside hwnd)
        let Ok(element) = automation.GetFocusedElement() else {
            return false;
        };
        if let Ok(is_pwd) = element.CurrentIsPassword() {
            if is_pwd.as_bool() {
                return true;
            }
        }
        false
    }
}

/// Extracts the bottom-left screen coordinate `(left, top + height)` from the
/// first bounding rectangle in a UIA `SAFEARRAY` of `f64` quads `[l, t, w, h]`.
unsafe fn extract_first_uia_rect_bottom(sa: *mut windows::Win32::System::Com::SAFEARRAY) -> Option<(i32, i32)> {
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
        SafeArrayUnaccessData,
    };
    if sa.is_null() {
        return None;
    }
    let result = (|| -> Option<(i32, i32)> {
        let lbound = SafeArrayGetLBound(sa, 1).ok()?;
        let ubound = SafeArrayGetUBound(sa, 1).ok()?;
        let count = (ubound - lbound + 1) as usize;
        if count < 4 {
            return None;
        }
        let mut raw_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut raw_ptr).ok()?;
        let slice = std::slice::from_raw_parts(raw_ptr as *const f64, count);
        let left = slice[0];
        let top = slice[1];
        let width = slice[2];
        let height = slice[3];
        let _ = SafeArrayUnaccessData(sa);

        if !left.is_finite() || !top.is_finite() || !width.is_finite() || !height.is_finite() {
            return None;
        }
        if height <= 0.0 || height > 240.0 {
            return None;
        }
        let x = left.round() as i32;
        let y = (top + height).round() as i32;
        if x == 0 && y == 0 {
            return None;
        }
        Some((x, y))
    })();
    let _ = SafeArrayDestroy(sa);
    result
}

/// Probes the active text caret position across both classic Win32 controls and
/// modern Chromium/Electron/VS Code/Office/WinUI apps via Windows UI Automation.
/// Returns `Some(((screen_x, screen_y), source_tag))` at the bottom edge of the
/// caret (or focused text input box), or `None` when no text caret is active.
pub(crate) fn probe_active_caret_with_source() -> Option<((i32, i32), &'static str)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut fg_rect = windows::Win32::Foundation::RECT::default();
        let has_fg_rect = GetWindowRect(fg, &mut fg_rect).is_ok();
        let within_fg = |x: i32, y: i32| -> bool {
            !has_fg_rect
                || (x >= fg_rect.left - 8
                    && x <= fg_rect.right + 8
                    && y >= fg_rect.top - 8
                    && y <= fg_rect.bottom + 8)
        };

        // Tier 1: Classic Win32 caret (instant, <0.1ms)
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(tid, &mut info).is_ok() && !info.hwndCaret.0.is_null() {
            let rc = info.rcCaret;
            if rc.bottom > rc.top || rc.left > 0 || rc.top > 0 || rc.right > 0 {
                let mut pt = POINT {
                    x: rc.left,
                    y: rc.bottom,
                };
                if ClientToScreen(info.hwndCaret, &mut pt).as_bool()
                    && within_fg(pt.x, pt.y)
                    && (pt.x != 0 || pt.y != 0)
                {
                    return Some(((pt.x, pt.y), "win32-caret"));
                }
            }
        }

        // Tier 2: Windows UI Automation (Chrome, Edge, Electron, VS Code, GOAT,
        // modern Notepad, Office, WinUI).
        use windows::Win32::Foundation::BOOL;
        use windows::Win32::UI::Accessibility::{
            IUIAutomationTextPattern, IUIAutomationTextPattern2, UIA_ComboBoxControlTypeId,
            UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_TextPattern2Id,
            UIA_TextPatternId,
        };
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: Result<IUIAutomation, _> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
        if let Ok(automation) = automation {
            if let Ok(element) = automation.GetFocusedElement() {
                // 2a. Exact blinking caret via IUIAutomationTextPattern2::GetCaretRange
                if let Ok(tp2) =
                    element.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
                {
                    let mut is_active = BOOL(0);
                    if let Ok(range) = tp2.GetCaretRange(&mut is_active) {
                        if let Ok(sa) = range.GetBoundingRectangles() {
                            if let Some((x, y)) = extract_first_uia_rect_bottom(sa) {
                                if within_fg(x, y) {
                                    return Some(((x, y), "uia-caret"));
                                }
                            }
                        }
                    }
                }

                // 2b. Active text selection/caret range via IUIAutomationTextPattern::GetSelection
                if let Ok(tp) =
                    element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                {
                    if let Ok(selection) = tp.GetSelection() {
                        if selection.Length().unwrap_or(0) > 0 {
                            if let Ok(range) = selection.GetElement(0) {
                                if let Ok(sa) = range.GetBoundingRectangles() {
                                    if let Some((x, y)) = extract_first_uia_rect_bottom(sa) {
                                        if within_fg(x, y) {
                                            return Some(((x, y), "uia-selection"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 2c. Focused text input / edit box bounding rectangle (when control
                // doesn't publish TextPattern, e.g. search bars, single-line inputs,
                // or tall multiline editors/textareas).
                if let Ok(ctrl_type) = element.CurrentControlType() {
                    let is_text_input = ctrl_type == UIA_EditControlTypeId
                        || ctrl_type == UIA_DocumentControlTypeId
                        || ctrl_type == UIA_ComboBoxControlTypeId;
                    if is_text_input {
                        if let Ok(rect) = element.CurrentBoundingRectangle() {
                            let w = rect.right - rect.left;
                            let h = rect.bottom - rect.top;
                            if w > 0 && h > 0 {
                                if h <= 360 {
                                    let ax = rect.left + 12;
                                    let ay = rect.bottom;
                                    if within_fg(ax, ay) {
                                        return Some(((ax, ay), "uia-focus-input"));
                                    }
                                } else {
                                    let overlaps_fg = !has_fg_rect
                                        || (rect.right > fg_rect.left
                                            && rect.left < fg_rect.right
                                            && rect.bottom > fg_rect.top
                                            && rect.top < fg_rect.bottom);
                                    if overlaps_fg {
                                        let visible_left = if has_fg_rect {
                                            rect.left.max(fg_rect.left)
                                        } else {
                                            rect.left
                                        };
                                        let visible_top = if has_fg_rect {
                                            rect.top.max(fg_rect.top)
                                        } else {
                                            rect.top
                                        };
                                        let ax = visible_left + 16;
                                        let ay = visible_top + 36;
                                        if within_fg(ax, ay) {
                                            return Some(((ax, ay), "uia-focus-editor"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn get_caret_screen_position() -> (i32, i32) {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut info).is_ok()
                && !info.hwndCaret.0.is_null()
                && info.flags.contains(GUI_CARETBLINKING)
            {
                if info.rcCaret.left > 0 || info.rcCaret.top > 0 || info.rcCaret.right > 0 {
                    let mut pt = POINT {
                        x: info.rcCaret.left,
                        y: info.rcCaret.bottom,
                    };
                    if ClientToScreen(info.hwndCaret, &mut pt).as_bool()
                        && pt.x > 0 && pt.y > 0 {
                        return (pt.x, pt.y);
                    }
                }
            }

            // Fallback: GetCaretPos (only accept non-zero client coordinates)
            let mut pt = POINT { x: 0, y: 0 };
            if GetCaretPos(&mut pt).is_ok() && (pt.x > 0 || pt.y > 0) {
                let mut screen_pt = pt;
                if ClientToScreen(fg, &mut screen_pt).as_bool()
                    && screen_pt.x > 0 && screen_pt.y > 0 {
                    return (screen_pt.x, screen_pt.y);
                }
            }

            // Fallback: mouse cursor if within the foreground window bounds
            let mut cur = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut cur).is_ok() {
                let mut rc = windows::Win32::Foundation::RECT::default();
                if GetWindowRect(fg, &mut rc).is_ok() {
                    if cur.x >= rc.left && cur.x <= rc.right && cur.y >= rc.top && cur.y <= rc.bottom {
                        return (cur.x, cur.y);
                    }
                }
            }

            // Fallback: Center of the foreground window
            let mut rc = windows::Win32::Foundation::RECT::default();
            if GetWindowRect(fg, &mut rc).is_ok() {
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w > 100 && h > 100 {
                    let cx = rc.left + w / 2;
                    let cy = rc.bottom - (h / 4).max(60);
                    return (cx, cy);
                }
            }
        }
        (500, 400)
    }
}

/// What a field holds and which part of it is selected.
unsafe fn field(e: &IUIAutomationElement) -> Option<(IUIAutomationValuePattern, String, String)> {
    let value: IUIAutomationValuePattern = e.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
    let now = value.CurrentValue().ok()?.to_string();
    let picked = (|| {
        let text: windows::Win32::UI::Accessibility::IUIAutomationTextPattern = e.GetCurrentPatternAs(windows::Win32::UI::Accessibility::UIA_TextPatternId).ok()?;
        let all = text.GetSelection().ok()?;
        if all.Length().ok()? < 1 { return None }
        Some(all.GetElement(0).ok()?.GetText(4096).ok()?.to_string())
    })();
    Some((value, now, picked.unwrap_or_default()))
}
unsafe fn focused() -> Option<IUIAutomationElement> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
    automation.GetFocusedElement().ok()
}
/// Where in a field's text the typed keyword starts. The field may end in a selected guess that
/// nobody typed; the whole field may also be selected, which is no guess.
fn typed_at(value: &str, picked: &str, typed: &str) -> Option<usize> {
    let ends = |v: &str| {
        let n = typed.chars().count();
        let at = v.char_indices().rev().nth(n.checked_sub(1)?).map(|x| x.0)?;
        (v[at..].to_lowercase() == typed.to_lowercase()).then_some(at)
    };
    ends(value).or_else(|| if picked.is_empty() { None } else { ends(value.strip_suffix(picked)?) })
}
/// Whether a selected guess stands behind the keyword.
fn guess_behind(typed: &str) -> bool {
    unsafe {
        focused().and_then(|e| field(&e)).is_some_and(|(_, value, picked)| !picked.is_empty() && picked != value && value.strip_suffix(&*picked).is_some_and(|v| typed_at(v, "", typed).is_some()))
    }
}

fn try_uia_replace(typed: &str, typed_len: usize, pre: &str, post: Option<&str>) -> bool {
    unsafe {
        let Some(element) = focused() else { return false };
        if element.CurrentIsPassword().is_ok_and(|p| p.as_bool()) { return false }
        // Inside web pages setting a whole field at once would drop its formatting and its undo
        // steps; typing there is what the page expects. A browser's own address bar is no page.
        let web = element.CurrentFrameworkId().is_ok_and(|f| f.to_string() == "Chrome") && !element.CurrentClassName().is_ok_and(|c| c.to_string().contains("Omnibox"));
        if web { return false }
        let Some((pattern, value, picked)) = field(&element) else { return false };
        if pattern.CurrentIsReadOnly().is_ok_and(|r| r.as_bool()) { return false }
        let Some(at) = typed_at(&value, &picked, typed) else {
            crate::paste::log_diag(&format!("[EXPANSION] The field ({} chars, {} selected) doesn't end in the keyword of {typed_len} — typing instead", value.chars().count(), picked.chars().count()));
            return false;
        };
        let new = format!("{}{pre}{}", &value[..at], post.unwrap_or_default());
        if pattern.SetValue(&windows::core::BSTR::from(new.as_str())).is_err() { return false }
        // Some fields say yes and change nothing.
        let same = |a: &str, b: &str| a.replace("\r\n", "\n").replace('\r', "\n") == b.replace("\r\n", "\n").replace('\r', "\n");
        let changed = (0..10).any(|n| { if n > 0 { std::thread::sleep(Duration::from_millis(15)) } pattern.CurrentValue().is_ok_and(|v| !same(&v.to_string(), &value) || same(&new, &value)) });
        if !changed { crate::paste::log_diag("[EXPANSION] The field kept its old text — typing instead"); return false }
        // Setting the text leaves the caret at the start in some fields, at the end in others.
        send_key(0x23);
        if let Some(n) = post.map(|p| p.chars().count()).filter(|n| *n > 0) { std::thread::sleep(Duration::from_millis(30)); send_left_arrows(n) }
        true
    }
}

// ---------------------------------------------------------------------------
// Synthetic input helpers
// ---------------------------------------------------------------------------

/// One press of a key by its number.
fn send_key(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_EXTENDEDKEY, VIRTUAL_KEY};
    let press = |up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16, dwFlags: if up { KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP } else { KEYEVENTF_EXTENDEDKEY }, time: 0, dwExtraInfo: 0 } } };
    unsafe { SendInput(&[press(false), press(true)], std::mem::size_of::<INPUT>() as i32); }
}
fn send_backspaces(count: usize) {
    if count == 0 {
        return;
    }
    unsafe {
        let scan_back = MapVirtualKeyW(0x08, MAPVK_VK_TO_VSC) as u16;
        let mut inputs: Vec<INPUT> = Vec::with_capacity(count * 2);
        for _ in 0..count {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_BACK,
                        wScan: scan_back,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_BACK,
                        wScan: scan_back,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn send_text_via_keystrokes(text: &str) {
    if text.is_empty() {
        return;
    }
    unsafe {
        // Use UTF-16 code units with KEYEVENTF_UNICODE
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // Batch in chunks to avoid huge SendInput
        const CHUNK: usize = 64;
        for chunk in utf16.chunks(CHUNK) {
            let mut inputs: Vec<INPUT> = Vec::with_capacity(chunk.len() * 2);
            for &code in chunk {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_PACKET,
                            wScan: code,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_PACKET,
                            wScan: code,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn send_left_arrows(count: usize) {
    if count == 0 {
        return;
    }
    unsafe {
        let scan_left = MapVirtualKeyW(VK_LEFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let mut inputs: Vec<INPUT> = Vec::with_capacity(count * 2);
        for _ in 0..count {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LEFT,
                        wScan: scan_left,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LEFT,
                        wScan: scan_left,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn try_clipboard_paste(pre: &str, post: Option<&str>, _keyword_len: usize) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
        OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    let full_text = match post {
        Some(p) => format!("{}{}", pre, p),
        None => pre.to_string(),
    };

    unsafe {
        // Check current clipboard: is it restorable plain text?
        let mut restorable_text: Option<String> = None;
        let mut can_restore = false;

        // Try to read clipboard
        let mut opened = false;
        for _ in 0..8 {
            if OpenClipboard(HWND::default()).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if opened {
            // Check for image formats — if present, not restorable
            const CF_DIB: u32 = 8;
            const CF_BITMAP: u32 = 2;
            let has_image = IsClipboardFormatAvailable(CF_DIB).is_ok()
                || IsClipboardFormatAvailable(CF_BITMAP).is_ok()
                || IsClipboardFormatAvailable(17).is_ok(); // CF_DIBV5
            if has_image {
                can_restore = false;
            } else if IsClipboardFormatAvailable(13).is_ok() {
                // CF_UNICODETEXT available
                if let Ok(handle) = GetClipboardData(13) {
                    let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0 as *mut _);
                    let ptr = GlobalLock(hglobal);
                    if !ptr.is_null() {
                        let len = (0..).take_while(|&i| *(ptr as *const u16).add(i) != 0).count();
                        let slice = std::slice::from_raw_parts(ptr as *const u16, len);
                        restorable_text = Some(String::from_utf16_lossy(slice));
                        can_restore = true;
                        let _ = GlobalUnlock(hglobal);
                    }
                }
            } else {
                // Empty or unknown format -> treat as not restorable to avoid overwriting
                // Spec says: if empty or unreadable, skip to keystroke path
                can_restore = false;
            }
            let _ = CloseClipboard();
        } else {
            can_restore = false;
        }

        if !can_restore {
            return false;
        }

        // Write snippet text to clipboard
        let item = crate::paste::build_text_clip_item(&full_text);
        if crate::paste::write_item_to_clipboard(&item, true).is_err() {
            return false;
        }
        crate::watcher::mark_paste(&item);
        std::thread::sleep(Duration::from_millis(20));
        // One write counts as several changes, one for each format, so ours is read back.
        let seq_ours = GetClipboardSequenceNumber();

        crate::paste::log_diag("[EXPANSION] Pasting from the clipboard");
        crate::paste::inject_text_paste();
        std::thread::sleep(Duration::from_millis(40));

        // Handle cursor post part if needed — already full_text contains both, need to move caret
        if let Some(p) = post {
            let n = p.chars().count();
            if n > 0 {
                std::thread::sleep(Duration::from_millis(30));
                send_left_arrows(n);
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        // Restore original clipboard if safe (check sequence number)
        // Slower apps read the clipboard some time after the keys: putting the old text back at once
        // would make them paste that instead.
        std::thread::sleep(Duration::from_millis(350));
        // Unchanged since our write: nobody copied meanwhile, so it is safe to restore.
        if GetClipboardSequenceNumber() == seq_ours {
            if let Some(orig) = restorable_text {
                let restore_item = crate::paste::build_text_clip_item(&orig);
                if crate::paste::write_item_to_clipboard(&restore_item, true).is_ok() {
                    crate::watcher::mark_paste(&restore_item);
                    crate::paste::log_diag("[EXPANSION] Restored original clipboard after paste");
                }
            }
        } else {
            crate::paste::log_diag("[EXPANSION] Clipboard changed mid-operation (seq mismatch) — not restoring");
        }

        true
    }
}

// Ensure CoUninitialize on thread exit? Not needed heavily.

#[cfg(test)]
mod typing {
    use super::*;
    #[test]
    fn the_keyword_is_found_behind_a_guess() {
        assert_eq!(typed_at("hello /inner", "", "/inner"), Some(6));
        assert_eq!(typed_at("/INNER", "", "/inner"), Some(0));
        // The address bar guessed on from what was typed.
        assert_eq!(typed_at("/inner-circle.com", "-circle.com", "/inner"), Some(0));
        // Coming back to the bar selects all of it.
        assert_eq!(typed_at("a /inner", "a /inner", "/inner"), Some(2));
        assert_eq!(typed_at("/inne", "", "/inner"), None);
        assert_eq!(typed_at("é", "", "/inner"), None);
        assert_eq!(typed_at("", "", "/inner"), None);
        // Letters typed after it before it was replaced.
        assert_eq!(typed_at("x /inner ab", "", "/inner ab"), Some(2));
    }
    #[test]
    fn a_question_left_open_does_not_stop_the_next() {
        // Nobody listens on the first; replacing it lets go of its sender, which is a "no".
        let (tx, rx) = std::sync::mpsc::channel::<Option<HashMap<String, String>>>();
        let mut open = Some(tx);
        let wait = std::thread::spawn(move || rx.recv().ok().flatten());
        let (next, _keep) = std::sync::mpsc::channel();
        open.replace(next);
        assert!(wait.join().unwrap().is_none());
    }
}
