use crate::db::ClipItem;
use regex::Regex;
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEINPUT, VK_C, VK_CONTROL, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU,
    VK_RIGHT, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, GetAncestor, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, SetCursorPos, SetForegroundWindow, WindowFromPoint, GA_ROOT,
    GWL_EXSTYLE, GW_HWNDNEXT, GetTopWindow, GetWindow, GetWindowLongW, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;


static TARGET_HWND: Mutex<Option<isize>> = Mutex::new(None);
static TARGET_APP_NAME: Mutex<Option<String>> = Mutex::new(None);

/// Text selected in the app the user was in when Carbon opened. Captured
/// once, at window-open time, and consumed by the `{selection}` placeholder.
static SELECTED_TEXT: Mutex<Option<String>> = Mutex::new(None);

pub fn get_selected_text_snapshot() -> Option<String> {
    SELECTED_TEXT.lock().unwrap().take()
}

pub fn set_selected_text_snapshot(text: Option<String>) {
    *SELECTED_TEXT.lock().unwrap() = text;
}

/// Best-effort snapshot of the text currently selected in the foreground app.
/// Runs while the user's app is still focused (before Carbon's window shows):
/// it injects Ctrl+C, parks the result, then puts the previous clipboard
/// content back (marked as our own paste so it is not re-captured).
///
/// Terminals are skipped entirely: there Ctrl+C is SIGINT, not copy — it
/// cancels the in-progress command line / TUI and visually "clears the text"
/// the user just typed or pasted. Snapshotting is a convenience; destroying
/// the user's terminal session for it is not acceptable.
/// Upper bound for the show-time selection snapshot probe (ms). The probe
/// owns the hotkey thread, so it must be a fraction of the first-launch
/// reveal budget: a stalled probe stalls every picker/main open behind it.
const SELECTION_PROBE_TIMEOUT_MS: u64 = 150;

pub fn capture_selection_snapshot() {
    unsafe {
        let fg = GetForegroundWindow();
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid == std::process::id() {
            log_diag("[CAPTURE_SELECTION] Foreground is Carbon itself — keeping the previous snapshot.");
            return;
        }
    }

    // The UIA stack's first cross-process call after process start can stall
    // the caller for many seconds behind COM/provider handshakes — and this
    // probe runs synchronously on the hotkey thread mid-show (on a wedged
    // first open there is no window, no reveal and no log until it returns).
    // A background mouse-hook watcher already maintains fresher snapshots, so
    // only the probe's answer inside the budget is taken; the timed-out tail
    // is left alone and the previous snapshot serves this open. Same outcome
    // as a UIA miss.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::expansion::try_get_uia_selection());
    });
    match rx.recv_timeout(std::time::Duration::from_millis(SELECTION_PROBE_TIMEOUT_MS)) {
        Ok(Some(uia_sel)) => {
            log_diag(&format!(
                "[CAPTURE_SELECTION] Captured {} chars via UIA.",
                uia_sel.chars().count()
            ));
            *SELECTED_TEXT.lock().unwrap() = Some(uia_sel);
        }
        Ok(None) => {
            *SELECTED_TEXT.lock().unwrap() = None;
        }
        Err(_) => {
            log_diag("[CAPTURE_SELECTION] UIA probe timed out — keeping previous snapshot.");
        }
    }
}

/// True when `hwnd` belongs to a terminal emulator / console, by window
/// class name or the owning process's executable name.
#[allow(dead_code)]
fn is_terminal_window(hwnd: HWND) -> bool {
    let mut class_buf = [0u16; 128];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);

    let terminal_classes = [
        "CASCADIA_HOSTING_WINDOW_CLASS", // Windows Terminal
        "TerminalWindowClass",           // Windows Terminal (older builds)
        "ConsoleWindowClass",            // conhost: cmd / PowerShell consoles
        "mintty",                        // Git Bash / mintty
        "PuTTYWindowClass",              // PuTTY
        "ConEmu",                        // ConEmu
        "VirtualConsoleClass",           // ConEmu
        "WezTerm",                       // WezTerm
        "Alacritty",                     // Alacritty
        "kitty",                         // kitty (Windows port)
        "XTerm",                         // X server terminals over SSH
    ];
    for known in terminal_classes {
        if class_name.eq_ignore_ascii_case(known) {
            return true;
        }
    }

    // Exe-name fallback for terminals wrapped in unusual windows.
    if let Some(exe) = get_window_exe_name(hwnd) {
        let exe_lower = exe.to_lowercase();
        let terminal_exes = [
            "windowsterminal.exe",
            "openconsole.exe",
            "conhost.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "wezterm-gui.exe",
            "alacritty.exe",
            "kitty.exe",
            "mintty.exe",
            "putty.exe",
            "conemu64.exe",
            "conemuc64.exe",
            "wsl.exe",
            "pebrel.exe",
            "warp.exe",
            "hyper.exe",
            "tabby.exe",
            "rio.exe",
            "ghostty.exe",
        ];
        if terminal_exes.iter().any(|name| *name == exe_lower) {
            return true;
        }
    }
    false
}

/// Reads the current CF_UNICODETEXT content of the clipboard, if any.
pub fn read_clipboard_text() -> Option<String> {
    unsafe {
        if !open_clipboard_with_retry() {
            return None;
        }
        let mut result = None;
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT) {
                let hglobal = HGLOBAL(handle.0 as *mut _);
                let ptr = GlobalLock(hglobal);
                if !ptr.is_null() {
                    let len = (0..)
                        .take_while(|&i| *(ptr as *const u16).add(i) != 0)
                        .count();
                    let slice = std::slice::from_raw_parts(ptr as *const u16, len);
                    result = Some(String::from_utf16_lossy(slice));
                    GlobalUnlock(hglobal).ok();
                }
            }
        }
        CloseClipboard().ok();
        result
    }
}

pub fn build_text_clip_item(text: &str) -> ClipItem {
    ClipItem {
        id: String::new(),
        content_type: "text".to_string(),
        title: String::new(),
        text_content: Some(text.to_string()),
        rtf_content: None,
        html_content: None,
        image_path: None,
        image_width: None,
        image_height: None,
        file_paths: None,
        is_video: false,
        file_size: 0,
        is_pinned: false,
        source_app: None,
        created_at: String::new(),
        updated_at: String::new(),
        qr_content: None,
        is_sensitive: false,
        expires_at: None,
        ocr_text: None,
        name: None,
    }
}

/// Writes plain text to the clipboard and marks it as Carbon's own paste so
/// the watcher does not re-capture it into history (snippets stay out of the
/// clip history entirely).
pub fn write_text_to_clipboard(text: &str) -> Result<(), String> {
    let item = build_text_clip_item(text);
    write_item_to_clipboard(&item, true)?;
    crate::watcher::mark_paste(&item);
    Ok(())
}

/// Pastes a snippet's resolved text into the saved target window. When `post`
/// is Some (the text after a `{cursor}` marker), it pastes prefix then suffix
/// and walks the caret back over the suffix so it lands at the marker.
pub fn paste_text_into_target(pre: &str, post: Option<&str>) -> Result<(), String> {
    // Single-shot guarantee (same as paste_item): one insert per request.
    if PASTE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        log_diag(
            "[PASTE_GUARD] A paste is already in flight — dropping this duplicate snippet paste (single insert guaranteed).",
        );
        return Ok(());
    }

    let pre_item = build_text_clip_item(pre);
    if let Err(e) = write_item_to_clipboard(&pre_item, true) {
        PASTE_IN_FLIGHT.store(false, Ordering::SeqCst);
        return Err(e);
    }
    crate::watcher::mark_paste(&pre_item);

    if peek_target_hwnd().is_none() { save_target_window() }
    let target_hwnd = TARGET_HWND.lock().unwrap().take();

    log_diag(&format!(
        "[PASTE_SNIPPET] TARGET_HWND resolved: 0x{:X?}",
        target_hwnd
    ));

    let post_owned = post.map(|s| s.to_string());
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));

        if let Some(hwnd_val) = target_hwnd {
            let target = HWND(hwnd_val as *mut _);
            for _attempt in 1..=20 {
                if try_bring_to_foreground(target) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            thread::sleep(Duration::from_millis(40));
        } else {
            thread::sleep(Duration::from_millis(60));
        }

        log_diag("[PASTE_SNIPPET] Injecting Ctrl+V for snippet prefix...");
        inject_text_paste();

        if let Some(post) = post_owned {
            thread::sleep(Duration::from_millis(140));
            let post_item = build_text_clip_item(&post);
            if write_item_to_clipboard(&post_item, true).is_ok() {
                crate::watcher::mark_paste(&post_item);
            }
            thread::sleep(Duration::from_millis(40));
            log_diag("[PASTE_SNIPPET] Injecting Ctrl+V for snippet suffix...");
            inject_text_paste();
            thread::sleep(Duration::from_millis(120));

            let n_left = post.chars().count();
            log_diag(&format!(
                "[PASTE_SNIPPET] Moving caret left {} chars (cursor placement)...",
                n_left
            ));
            if n_left > 0 && n_left <= 20000 {
                inject_left_arrows(n_left);
            }
        }
        log_diag("[PASTE_SNIPPET] Done.");

        // Paste fully carried out — allow the next (legitimate) request.
        PASTE_IN_FLIGHT.store(false, Ordering::SeqCst);
    });

    Ok(())
}

/// Friendly display names for well-known executables, so "Paste to" labels
/// read naturally ("Paste to Word", not "Paste to WINWORD").
fn friendly_app_name(exe: &str) -> String {
    let lower = exe.to_lowercase();
    let known: &[(&str, &str)] = &[
        ("winword.exe", "Word"),
        ("excel.exe", "Excel"),
        ("powerpnt.exe", "PowerPoint"),
        ("outlook.exe", "Outlook"),
        ("onenote.exe", "OneNote"),
        ("notepad.exe", "Notepad"),
        ("code.exe", "VS Code"),
        ("codium.exe", "VS Code"),
        ("chrome.exe", "Chrome"),
        ("msedge.exe", "Edge"),
        ("firefox.exe", "Firefox"),
        ("opera.exe", "Opera"),
        ("explorer.exe", "File Explorer"),
        ("windowsterminal.exe", "Windows Terminal"),
        ("terminal.exe", "Terminal"),
        ("powershell.exe", "PowerShell"),
        ("pwsh.exe", "PowerShell"),
        ("cmd.exe", "Command Prompt"),
        ("slack.exe", "Slack"),
        ("discord.exe", "Discord"),
        ("teams.exe", "Teams"),
        ("zoom.exe", "Zoom"),
        ("obsidian.exe", "Obsidian"),
        ("notion.exe", "Notion"),
        ("drafts.exe", "Drafts"),
        ("spotify.exe", "Spotify"),
        ("vlc.exe", "VLC"),
        ("photoshop.exe", "Photoshop"),
        ("figma.exe", "Figma"),
        ("python.exe", "Python"),
        ("git-bash.exe", "Git Bash"),
        ("wezterm.exe", "WezTerm"),
        ("searchhost.exe", "Windows Search"),
        ("searchapp.exe", "Windows Search"),
        ("searchui.exe", "Windows Search"),
        ("startmenuexperiencehost.exe", "Start Menu"),
    ];
    if let Some((_, name)) = known.iter().find(|(exe_name, _)| *exe_name == lower) {
        return (*name).to_string();
    }

    // Fallback: strip the extension, split separators, title-case each word.
    let stem = exe
        .strip_suffix(".exe")
        .unwrap_or(exe)
        .replace(['_', '-'], " ");
    let mut words = stem.split_whitespace();
    let mut out = String::new();
    for (i, w) in words.by_ref().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut chars = w.chars();
        match chars.next() {
            Some(c) => {
                out.extend(c.to_uppercase());
                out.push_str(&chars.as_str().to_lowercase());
            }
            None => {}
        }
    }
    if out.is_empty() {
        stem
    } else {
        out
    }
}

const IGNORED_SHELL_EXES: &[&str] = &[
    "carbon.exe",
    "glint.exe",
    "typr.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "textinputhost.exe",
    "applicationframehost.exe",
    "taskhostw.exe",
    "dwm.exe",
    "lockapp.exe",
];

pub fn get_window_exe_name(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }

        let process_handle =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        struct HandleGuard(HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let _guard = HandleGuard(process_handle);

        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(
            process_handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
            && len > 0
        {
            let path_str = String::from_utf16_lossy(&buf[..len as usize]);
            let path = PathBuf::from(path_str);
            if let Some(file_name) = path.file_name() {
                crate::icons::remember(&path);
                let name = file_name.to_string_lossy().to_string();
                // Tests let one app stand in for another: `msedge.exe=T3 Code.exe`.
                if cfg!(debug_assertions) && let Ok(v) = std::env::var("CARBON_TEST_EXE") && let Some((a, b)) = v.split_once('=') && name.eq_ignore_ascii_case(a) { return Some(b.to_owned()) }
                return Some(name);
            }
        }
    }
    None
}

use std::fs::OpenOptions;
use std::io::Write;
use std::time::SystemTime;

/// File logging is opt-in via CARBON_DIAG_LOG=1: every hotkey press used to
/// open+append+close focus_diagnostic.log dozens of times (once per
/// save_target_window scan step), adding milliseconds to the show critical
/// path. Stderr logging stays always-on (cheap); the file sink only when set.
static DIAG_FILE_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn log_diag(event: &str) {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let ms = now.as_millis() % 1000;
    let total_secs = now.as_secs();
    let s = total_secs % 60;
    let m = (total_secs / 60) % 60;
    let h = (total_secs / 3600) % 24;
    let line = format!("[{:02}:{:02}:{:02}.{:03}] {}", h, m, s, ms, event);
    eprintln!("{}", line);

    let enabled = DIAG_FILE_LOG.get_or_init(|| {
        std::env::var("CARBON_DIAG_LOG")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    });
    if !enabled {
        return;
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open("focus_diagnostic.log") {
        let _ = writeln!(file, "{}", line);
    }
}

/// Process-global crash hook: log the panic message + backtrace to stderr
/// AND an always-on `carbon_crash.log` before abort, so a future crash
/// records WHICH thread died and where (pair with WER/Event Viewer + the
/// .dmp for attribution). Idempotent — installs once. Called from `run()`
/// before the Tauri builder starts.
pub fn install_crash_hook() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        let bt = std::backtrace::Backtrace::force_capture();
        let line = format!("[CARBON_CRASH] thread='{name}' panic={info}\n{bt}");
        eprintln!("{line}");
        log_diag(&format!("[CARBON_CRASH] thread='{name}' panic={info}"));
        // Backtraces are long — persist the full text to disk (best effort).
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("carbon_crash.log")
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{line}");
        }
        prev(info);
    }));
    log_diag("[CRASH_HOOK] installed (panic -> carbon_crash.log + backtrace)");
}

pub fn get_window_diag_info(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return "HWND(NULL)".to_string();
    }
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return format!("HWND(0x{:X}, INVALID)", hwnd.0 as usize);
        }

        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);

        let mut class_buf = [0u16; 256];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);

        let exe_name = get_window_exe_name(hwnd).unwrap_or_else(|| "Unknown".to_string());

        format!(
            "HWND(0x{:X}, PID={}, TID={}, EXE='{}', CLASS='{}', TITLE='{}')",
            hwnd.0 as usize, pid, tid, exe_name, class_name, title
        )
    }
}

/// The program in front, unless it is Carbon or the desktop.
pub fn front_app() -> Option<String> {
    let h = unsafe { GetForegroundWindow() };
    if is_shell_desktop_class(&get_window_class_name(h)) { return None }
    get_window_exe_name(h).filter(|n| !n.to_lowercase().starts_with("carbon"))
}
pub fn get_target_app_name() -> Option<String> {
    TARGET_APP_NAME.lock().unwrap().clone()
}

fn is_shell_desktop_class(class_name: &str) -> bool {
    let lower = class_name.to_lowercase();
    let known_shell_classes = [
        "shell_traywnd",
        "shell_secondarytraywnd",
        "progman",
        "workerw",
        "shell_lightdismissoverlay",
    ];
    known_shell_classes.iter().any(|c| lower == *c)
}

fn is_utility_window_class(class_name: &str) -> bool {
    let lower = class_name.to_lowercase();
    let known_utility_classes = [
        "msctfime ui",
        "ime",
        "default ime",
        "cicerouiwnframe",
        "cicerouiwndframe",
        "edgeuiinputtopwndclass",
        "focusproxy",
        "gdi+ hook window class",
        "sysshadow",
        "dummydwmlistenerwindow",
    ];
    known_utility_classes
        .iter()
        .any(|c| lower == *c || lower.starts_with("msctfime") || lower.starts_with("cicero"))
}

fn is_utility_title(title: &str) -> bool {
    let lower = title.to_lowercase();
    lower == "msctfime ui" || lower == "default ime" || lower.starts_with("msctfime")
}

fn is_real_visible_window(hwnd: HWND) -> Result<(), String> {
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return Err("IsWindow returned false".to_string());
        }

        if !IsWindowVisible(hwnd).as_bool() {
            return Err("IsWindowVisible returned false (hidden window)".to_string());
        }

        if IsIconic(hwnd).as_bool() {
            return Err("Window is minimized (IsIconic=true)".to_string());
        }

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                return Err(format!("Window has zero dimensions ({}x{})", width, height));
            }
        }

        // Check DWM cloaking (Windows 8+ suspends/cloaks background UWP or inactive shell windows)
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if hr.is_ok() && cloaked != 0 {
            return Err(format!("Window is cloaked by DWM (flags=0x{:X})", cloaked));
        }

        Ok(())
    }
}

/// Whether a paste could be meant for this window. One further back that can't take the keyboard isn't meant.
unsafe fn suits(h: HWND, front: bool) -> Option<String> {
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == 0 || pid == std::process::id() || is_real_visible_window(h).is_err() { return None }
    let still = WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0;
    if !front && GetWindowLongW(h, GWL_EXSTYLE) as u32 & still != 0 { return None }
    let class = get_window_class_name(h);
    if is_shell_desktop_class(&class) || is_utility_window_class(&class) { return None }
    let mut title = [0u16; 256];
    let n = GetWindowTextW(h, &mut title) as usize;
    if is_utility_title(&String::from_utf16_lossy(&title[..n])) { return None }
    let exe = get_window_exe_name(h)?;
    let low = exe.to_lowercase();
    (!IGNORED_SHELL_EXES.iter().any(|x| low.contains(x))).then_some(exe)
}
/// Remembers the window a paste is meant for: the one in front, or the nearest one behind Carbon's.
pub fn save_target_window() {
    unsafe {
        let front = GetForegroundWindow();
        let mut h = if front.0.is_null() { GetTopWindow(None).unwrap_or_default() } else { front };
        let mut found = None;
        // There are hundreds of windows nobody sees, and most are told apart at once.
        for _ in 0..1500 {
            if h.0.is_null() { break }
            if let Some(exe) = suits(h, h == front) { found = Some((h.0 as isize, friendly_app_name(&exe))); break }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
        log_diag(&format!("[SAVE_TARGET] {found:X?}"));
        let (window, name) = found.unzip();
        *TARGET_HWND.lock().unwrap() = window;
        *TARGET_APP_NAME.lock().unwrap() = name;
    }
}
/// Looks again, as windows came, went or closed since. Carbon itself in front, or something of Windows such as the
/// taskbar, changes nothing while the window that was meant is still there.
pub fn refresh_target() {
    if PASTE_IN_FLIGHT.load(Ordering::SeqCst) { return }
    unsafe {
        let front = GetForegroundWindow();
        let stands = peek_target_hwnd().is_some_and(|h| suits(HWND(h as *mut _), true).is_some());
        if stands && suits(front, true).is_none() { return }
    }
    save_target_window();
}

/// Whether a window of Carbon's shows, and the thread that watches the others meanwhile.
static OPEN: AtomicBool = AtomicBool::new(false);
static WATCHER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Windows doesn't always say that another window came to the front. While Carbon shows, it is looked at as well.
pub fn keep_watch(on: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
    if OPEN.swap(on, Ordering::SeqCst) != on && on { unsafe { let _ = PostThreadMessageW(WATCHER.load(Ordering::SeqCst), WM_APP + 1, None, None); } }
}
/// Says when another window came to the front, or the one a paste is meant for went away.
pub fn watch_windows(changed: impl Fn() + Send + 'static) {
    use windows::Win32::{System::Threading::GetCurrentThreadId, UI::{Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent}, WindowsAndMessaging::*}};
    unsafe extern "system" fn came(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) { let _ = PostThreadMessageW(GetCurrentThreadId(), WM_APP, None, None); }
    unsafe extern "system" fn went(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
        if object == 0 && peek_target_hwnd() == Some(h.0 as isize) { let _ = PostThreadMessageW(GetCurrentThreadId(), WM_APP, None, None); }
    }
    thread::spawn(move || unsafe {
        let far = WINEVENT_OUTOFCONTEXT;
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(came), 0, 0, far);
        SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, None, Some(came), 0, 0, far);
        // Closing and hiding is only listened to in the one program that is meant; everywhere it would be a flood.
        let mut near: (u32, Vec<HWINEVENTHOOK>) = (0, vec![]);
        let (mut timer, mut glance, mut last) = (0, 0, 0isize);
        const GLANCE: u32 = WM_APP + 1;
        let mut m = MSG::default();
        // The first look at the messages makes the queue they are posted to.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        WATCHER.store(GetCurrentThreadId(), Ordering::SeqCst);
        if OPEN.load(Ordering::SeqCst) { let _ = PostThreadMessageW(GetCurrentThreadId(), GLANCE, None, None); }
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                // Once now, and once when Windows is done moving things.
                WM_APP => { changed(); if timer != 0 { let _ = KillTimer(None, timer); } timer = SetTimer(None, 0, 160, None); }
                GLANCE => if glance == 0 { glance = SetTimer(None, 0, 250, None) },
                WM_TIMER if m.wParam.0 == glance => {
                    let now = GetForegroundWindow().0 as isize;
                    if !OPEN.load(Ordering::SeqCst) { let _ = KillTimer(None, glance); (glance, last) = (0, 0) }
                    else if now != last { last = now; let _ = PostThreadMessageW(GetCurrentThreadId(), WM_APP, None, None); }
                }
                WM_TIMER => {
                    let _ = KillTimer(None, timer);
                    timer = 0;
                    changed();
                    let mut pid = 0;
                    if let Some(h) = peek_target_hwnd() { GetWindowThreadProcessId(HWND(h as *mut _), Some(&mut pid)); }
                    if pid != near.0 {
                        for h in near.1.drain(..) { let _ = UnhookWinEvent(h); }
                        near.0 = pid;
                        if pid != 0 { near.1 = [(EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY), (EVENT_OBJECT_HIDE, EVENT_OBJECT_HIDE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CLOAKED)].map(|(a, b)| SetWinEventHook(a, b, None, Some(went), pid, 0, far)).into(); }
                    }
                }
                _ => { DispatchMessageW(&m); }
            }
        }
    });
}

const ASFW_ANY: u32 = 0xFFFFFFFF;

/// Peek at the saved paste target without consuming it (lets callers gate
/// on the target — e.g. the elevation check — before paste_item takes it).
pub fn peek_target_hwnd() -> Option<isize> {
    TARGET_HWND.lock().unwrap().clone()
}

/// Friendly label for a saved target HWND (exe display name), if resolvable.
pub fn describe_target(hwnd_val: isize) -> Option<String> {
    let hwnd = HWND(hwnd_val as *mut _);
    get_window_exe_name(hwnd).map(|exe| friendly_app_name(&exe))
}

/// True when injection is impossible: the target runs elevated but Carbon
/// does not. Callers must fall back to clipboard-set + a user-visible hint
/// instead of a dead keypress. Reads no window state beyond the given HWND.
pub fn target_needs_elevation_fallback(hwnd_val: isize) -> bool {
    use std::sync::OnceLock;
    static SELF_ELEVATED: OnceLock<bool> = OnceLock::new();
    let self_elevated = *SELF_ELEVATED.get_or_init(|| process_is_elevated(std::process::id()));
    if self_elevated {
        return false;
    }
    unsafe {
        let hwnd = HWND(hwnd_val as *mut _);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return false;
        }
        process_is_elevated(pid)
    }
}

fn process_is_elevated(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) {
            Ok(h) => h,
            Err(_) => return false,
        };
        struct Closer(windows::Win32::Foundation::HANDLE);
        impl Drop for Closer {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let _proc = Closer(process);
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let _tok = Closer(token);
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned = 0u32;
        if GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .is_err()
        {
            return false;
        }
        elevation.TokenIsElevated != 0
    }
}

/// Clipboard half of a paste (transform + write + watcher mark), WITHOUT
/// injection or the in-flight guard. Used by the elevation fallback, where
/// the content is staged for a manual Ctrl+V and no injection follows.
pub fn write_clip_to_clipboard_only(
    item: &ClipItem,
    transform: PasteTransform,
) -> Result<ClipItem, String> {
    let item_to_paste = transformed_item(item, transform)?;
    let plain_text_only = transform != PasteTransform::Original;
    write_item_to_clipboard(&item_to_paste, plain_text_only)?;
    crate::watcher::mark_paste(&item_to_paste);
    Ok(item_to_paste)
}

/// The window the next paste would go to, which is then no longer remembered.
pub fn take_target() -> Option<isize> { TARGET_HWND.lock().unwrap().take() }
/// Whether two windows belong to one program.
pub fn same_app(a: HWND, b: HWND) -> bool {
    let of = |h: HWND| { let mut p = 0u32; unsafe { GetWindowThreadProcessId(h, Some(&mut p)) }; p };
    of(a) != 0 && of(a) == of(b)
}

pub fn refocus_blocking(target_isize: isize) {
    if target_isize == 0 {
        return;
    }
    let target = HWND(target_isize as *mut _);
    for _ in 0..10 {
        if try_bring_to_foreground(target) {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
}

pub fn restore_target_window() {
    let hwnd_val = TARGET_HWND.lock().unwrap().take();
    log_diag(&format!("[RESTORE_TARGET] restore_target_window called. Taken TARGET_HWND: 0x{:X?}", hwnd_val));
    let Some(hwnd_val) = hwnd_val else {
        log_diag("[RESTORE_TARGET] TARGET_HWND is None. Nothing to restore.");
        return;
    };
    thread::spawn(move || {
        log_diag(&format!("[RESTORE_THREAD] Spawned for HWND 0x{:X}. Sleeping 30ms initial...", hwnd_val));
        thread::sleep(Duration::from_millis(30));
        let target = HWND(hwnd_val as *mut _);
        let mut succeeded = false;
        for attempt in 1..=8 {
            log_diag(&format!("[RESTORE_THREAD] Attempt {} for HWND: {}", attempt, get_window_diag_info(target)));
            if try_bring_to_foreground(target) {
                log_diag(&format!(
                    "[RESTORE_THREAD] Succeeded on attempt {}! Current FG: {}",
                    attempt,
                    get_window_diag_info(unsafe { GetForegroundWindow() })
                ));
                succeeded = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        if !succeeded {
            // ADDENDUM v36 D2: the OS rejected every attempt — log it
            // explicitly instead of going quiet. Restore still goes ONLY
            // through this thread (no taskbar flash, no activation flicker:
            // no FlashWindow anywhere, cloak-first hide).
            log_diag(&format!(
                "[RESTORE_THREAD] SetForegroundWindow REJECTED for HWND 0x{:X} after 8 attempts. Current FG: {}",
                hwnd_val,
                get_window_diag_info(unsafe { GetForegroundWindow() })
            ));
        }
    });
}

fn try_bring_to_foreground(hwnd: HWND) -> bool {
    unsafe {
        let hwnd_info = get_window_diag_info(hwnd);
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            log_diag(&format!("[TRY_FG] HWND is null or invalid: {}", hwnd_info));
            return false;
        }

        let allow_all = AllowSetForegroundWindow(ASFW_ANY);
        let mut target_pid = 0u32;
        let _target_thread = GetWindowThreadProcessId(hwnd, Some(&mut target_pid));
        let allow_pid = if target_pid != 0 {
            AllowSetForegroundWindow(target_pid).is_ok()
        } else {
            false
        };

        let fg_before = GetForegroundWindow();
        log_diag(&format!(
            "[TRY_FG] Target: {}. FG before: {}. AllowAll: {:?}, AllowPid({}): {}",
            hwnd_info, get_window_diag_info(fg_before), allow_all, target_pid, allow_pid
        ));

        if fg_before == hwnd {
            log_diag("[TRY_FG] Already in foreground! Success.");
            return true;
        }

        let top_res = BringWindowToTop(hwnd);
        let set_fg_res = SetForegroundWindow(hwnd);
        if !set_fg_res.as_bool() {
            // v36 D2: explicit rejection record (caller retries via the
            // restore thread; pid-match below may still count success).
            log_diag(&format!(
                "[TRY_FG] SetForegroundWindow REJECTED for {}. BringTop: {:?}",
                hwnd_info, top_res
            ));
        }

        let fg_after = GetForegroundWindow();
        let is_exact = fg_after == hwnd;
        let mut fg_pid = 0u32;
        if !fg_after.0.is_null() {
            GetWindowThreadProcessId(fg_after, Some(&mut fg_pid));
        }
        let is_pid_match = target_pid != 0 && fg_pid == target_pid;

        log_diag(&format!(
            "[TRY_FG] BringTop: {:?}, SetFG returned: {}. FG after: {} (ExactMatch: {}, PidMatch: {})",
            top_res, set_fg_res.as_bool(), get_window_diag_info(fg_after), is_exact, is_pid_match
        ));

        is_exact || is_pid_match
    }
}

pub fn get_cursor_position() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            (pt.x, pt.y)
        } else {
            (100, 100)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PasteTransform {
    Original,
    PlainText,
    Markdown,
    Json,
    Uppercase,
    Lowercase,
    TitleCase,
    Base64Encode,
    Base64Decode,
    UrlEncode,
    UrlDecode,
    /// Where the picture or the files are.
    Path,
}

/// Terminals and hosts of coding agents, which can use a picture's path but not the picture.
const TERMINALS: &[&str] = &["windowsterminal.exe", "wt.exe", "conhost.exe", "openconsole.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wezterm-gui.exe", "alacritty.exe", "kitty.exe", "mintty.exe", "conemu64.exe", "conemu.exe", "putty.exe", "warp.exe", "hyper.exe", "tabby.exe", "rio.exe", "ghostty.exe", "orca.exe"];
/// Notes kept in Markdown, where formatted text would lose its form.
const NOTES: &[&str] = &["obsidian.exe", "typora.exe", "joplin.exe", "logseq.exe", "zettlr.exe", "marktext.exe"];

/// Editors, where a table made of tabs is only a mess.
const EDITORS: &[&str] = &["code.exe", "code - insiders.exe", "cursor.exe", "windsurf.exe", "zed.exe", "vscodium.exe", "sublime_text.exe", "notepad++.exe", "idea64.exe", "pycharm64.exe", "webstorm64.exe", "rustrover64.exe", "nvim-qt.exe"];
/// A table as the app it goes to can use it: cells for spreadsheets, documents and mail, Markdown for notes, editors and terminals.
pub fn table_item(cells: &crate::table::Cells, exe: &str, class: &str, fit: bool, chosen: &std::collections::BTreeMap<String, String>) -> ClipItem {
    let exe = exe.to_lowercase();
    let words = |md: bool| build_text_clip_item(&if md { crate::table::markdown(cells) } else { crate::table::tsv(cells) });
    match chosen.get(&exe).map(String::as_str) {
        Some("markdown") => return words(true),
        Some("plain") => return words(false),
        Some("original") => {}
        _ if fit && (TERMINALS.contains(&&*exe) || NOTES.contains(&&*exe) || EDITORS.contains(&&*exe) || matches!(class, "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS")) => return words(true),
        _ => {}
    }
    ClipItem { content_type: "rich_text".into(), html_content: Some(crate::table::html(cells)), ..words(false) }
}

/// How a clip should arrive in an app when nobody asked for a format: what was chosen for that app, else what
/// it can use. Anything not known for sure stays as it was copied.
pub fn fitting(item: &ClipItem, exe: &str, class: &str, fit: bool, chosen: &std::collections::BTreeMap<String, String>) -> PasteTransform {
    use PasteTransform as P;
    let exe = exe.to_lowercase();
    let files = item.content_type == "file" || item.content_type == "image" && item.image_path.is_some();
    let words = !files && item.text_content.as_deref().is_some_and(|t| !t.is_empty());
    let how = match chosen.get(&exe).map(String::as_str) {
        Some("original") => return P::Original,
        Some("plain") => P::PlainText,
        Some("markdown") => P::Markdown,
        Some("path") => P::Path,
        _ if !fit => return P::Original,
        _ if TERMINALS.contains(&&*exe) || matches!(class, "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS") => P::Path,
        _ if NOTES.contains(&&*exe) && item.content_type == "rich_text" => P::Markdown,
        _ => return P::Original,
    };
    // A path only for what has one, a format only for words.
    if how == P::Path && files && !paths_of(item).is_empty() || how != P::Path && words { how } else { P::Original }
}
/// The program and window class a paste would go to.
pub fn target_kind() -> Option<(String, String)> {
    let h = HWND(peek_target_hwnd()? as *mut _);
    Some((get_window_exe_name(h)?, get_window_class_name(h)))
}
/// A clip's files that are still there. A picture is where it was copied from, or in Carbon's own folder.
pub fn paths_of(item: &ClipItem) -> Vec<String> {
    let listed: Vec<String> = item.file_paths.as_deref().and_then(|p| serde_json::from_str(p).ok()).unwrap_or_default();
    let there: Vec<String> = listed.into_iter().filter(|p| std::path::Path::new(p).exists()).collect();
    if !there.is_empty() { return there }
    item.image_path.iter().filter(|p| std::path::Path::new(p.as_str()).exists()).cloned().collect()
}

/// Set while a paste request is mid-flight (clipboard write through the final
/// Ctrl+V injection). A second paste request arriving in that window is a
/// duplicate (double key event, repeated hotkey wiring, UI double-fire) and is
/// dropped so the target receives EXACTLY ONE insert. Cleared by the injection
/// thread when it finishes.
static PASTE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// v32-B1: clipboard sequence — bumped on every paste staging so the
/// post-check can tell our content from interference.
static CLIP_SEQ: AtomicU64 = AtomicU64::new(0);

/// v32-B1: hide-complete proxy — paste_clip dismisses surfaces immediately
/// before calling paste_item, so entry time ≈ hide-complete time.
static PASTE_START: Mutex<Option<Instant>> = Mutex::new(None);

fn paste_elapsed_ms() -> u128 {
    PASTE_START
        .lock()
        .map(|g| g.as_ref().map(|t| t.elapsed().as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

pub fn paste_item(item: &ClipItem, transform: PasteTransform, deselect_after: bool) -> Result<(), String> {
    log_diag(&format!(
        "[PASTE_ITEM] paste_item starting for clip id='{}', title='{}', transform={:?}",
        item.id, item.title, transform
    ));

    // Single-shot guarantee: if the previous paste request is still being
    // carried out (write -> focus -> inject), drop this one instead of
    // double-inserting into the target.
    if PASTE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        log_diag(
            "[PASTE_GUARD] A paste is already in flight — dropping this duplicate request (single insert guaranteed).",
        );
        return Ok(());
    }

    let item_to_paste = match transformed_item(item, transform) {
        Ok(v) => v,
        Err(e) => {
            // Failed before any injection — release the guard so future
            // (legitimate) pastes are not blocked.
            PASTE_IN_FLIGHT.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let plain_text_only = transform != PasteTransform::Original;

    // 1. Write item to clipboard
    if let Err(e) = write_item_to_clipboard(&item_to_paste, plain_text_only) {
        PASTE_IN_FLIGHT.store(false, Ordering::SeqCst);
        return Err(e);
    }
    log_diag("[PASTE_ITEM] write_item_to_clipboard complete.");

    // Clipboard now holds this content — mark it so the watcher skips
    // re-capturing our own paste (content-equality based).
    crate::watcher::mark_paste(&item_to_paste);

    // 2. Retrieve saved target HWND
    let target_hwnd = TARGET_HWND.lock().unwrap().take();
    log_diag(&format!("[PASTE_ITEM] Taken TARGET_HWND: 0x{:X?}", target_hwnd));

    // v32-B1: hide-complete proxy + retry material. paste_clip dismisses
    // surfaces immediately before calling, so entry ≈ hide-complete.
    PASTE_START.lock().ok().map(|mut t| *t = Some(Instant::now()));
    let restage_item = item_to_paste.clone();
    let expected_text = restage_item.text_content.clone();
    let restage_plain = plain_text_only;

    // 3. Focus target and inject Ctrl+V on a background thread with confirmation
    thread::spawn(move || {
        log_diag("[PASTE_THREAD] Thread spawned. Sleeping 50ms initial for window hide...");
        thread::sleep(Duration::from_millis(50));

        if let Some(hwnd_val) = target_hwnd {
            let target = HWND(hwnd_val as *mut _);
            log_diag(&format!(
                "[PASTE_THREAD] Target HWND is 0x{:X}: {}",
                hwnd_val,
                get_window_diag_info(target)
            ));

            let mut focus_confirmed = false;
            // C2 budget: 10 x 15ms = 150ms max. A longer loop only delays a
            // paste that was already going to miss its target.
            for attempt in 1..=10 {
                log_diag(&format!("[PASTE_THREAD] Focus confirmation attempt {}...", attempt));
                if try_bring_to_foreground(target) {
                    focus_confirmed = true;
                    log_diag(&format!("[PASTE_THREAD] Focus confirmed on attempt {}!", attempt));
                    break;
                }
                thread::sleep(Duration::from_millis(15));
            }

            // v32-B2: stability frames — FG identical twice in a row.
            let mut last_fg = unsafe { GetForegroundWindow() };
            let mut stable_frames = 0u32;
            for _ in 0..6 {
                thread::sleep(Duration::from_millis(15));
                let fg = unsafe { GetForegroundWindow() };
                stable_frames += 1;
                if fg.0 as usize == last_fg.0 as usize {
                    stable_frames += 1;
                    break;
                }
                last_fg = fg;
            }
            // v32-B2: bounded 80ms focus-settle delay.
            log_diag(&format!(
                "[PASTE_THREAD] target=0x{:X} confirmed={} stable_frames={} settling 80ms before injection (t+{}ms)...",
                hwnd_val, focus_confirmed, stable_frames,
                paste_elapsed_ms()
            ));
            thread::sleep(Duration::from_millis(80));
        } else {
            // v33-D2: same B2 settle without a saved hwnd (no focus loop
            // possible) — an unsettled injection misses SPA composers the
            // same way regardless of how the target was resolved.
            let mut last_fg = unsafe { GetForegroundWindow() };
            let mut stable_frames = 0u32;
            for _ in 0..6 {
                thread::sleep(Duration::from_millis(15));
                let fg = unsafe { GetForegroundWindow() };
                stable_frames += 1;
                if fg.0 as usize == last_fg.0 as usize {
                    stable_frames += 1;
                    break;
                }
                last_fg = fg;
            }
            log_diag(&format!(
                "[PASTE_THREAD] target=none stable_frames={} settling 80ms before injection (t+{}ms)...",
                stable_frames,
                paste_elapsed_ms()
            ));
            thread::sleep(Duration::from_millis(80));
        }

        // 4. Send-time foreground proof: the injected Ctrl+V lands wherever
        // focus REALLY is. A mismatch is a logged violation, never silent.
        let fg_at_send = unsafe { GetForegroundWindow() };
        log_diag(&format!(
            "[PASTE_THREAD] send-time foreground hwnd={:?} (target=0x{:X?})",
            fg_at_send.0 as usize, target_hwnd
        ));
        let mut send_mismatch = false;
        if let Some(want) = target_hwnd {
            if fg_at_send.0 as isize != want {
                send_mismatch = true;
                log_diag(&format!(
                    "[PASTE_THREAD] VIOLATION: foreground mismatch at send time — want 0x{:X?}, have {} (proceeding best-effort)",
                    want,
                    get_window_diag_info(fg_at_send)
                ));
            }
        }
        let is_text_clip = !matches!(restage_item.content_type.as_str(), "image" | "file");
        let chord = if is_text_clip {
            terminal_paste_chord_for_hwnd(fg_at_send)
        } else {
            PasteChord::CtrlV
        };
        inject_paste_chord(chord);
        match chord {
            PasteChord::CtrlV => log_diag(&format!(
                "[PASTE_THREAD] keystrokes sent: Ctrl+V (t+{}ms)",
                paste_elapsed_ms()
            )),
            PasteChord::CtrlShiftV => log_diag(&format!(
                "[PASTE_THREAD] keystrokes sent: Ctrl+Shift+V (t+{}ms)",
                paste_elapsed_ms()
            )),
            PasteChord::ShiftInsert => log_diag(&format!(
                "[PASTE_THREAD] keystrokes sent: Shift+Insert (t+{}ms)",
                paste_elapsed_ms()
            )),
            PasteChord::ConsoleMenu => log_diag("[PASTE_THREAD] console told to paste"),
        }

        // v32-B2 post-check at +250ms: our staged unicode must still own
        // the clipboard. Changed content (or a send-time mismatch) is the
        // single-retry signal; unreadable means the target holds it open
        // (still consuming) — never retry into that.
        thread::sleep(Duration::from_millis(250));
        let post_changed = match &expected_text {
            None => {
                log_diag("[PASTE_THREAD] post-check skipped (no unicode staged).");
                false
            }
            Some(want) => match read_clipboard_text() {
                None => {
                    log_diag("[PASTE_THREAD] post-check unreadable (target holds clipboard) — no retry.");
                    false
                }
                Some(got) if &got == want => {
                    log_diag("[PASTE_THREAD] post-check: clipboard intact — no retry.");
                    false
                }
                Some(got) => {
                    log_diag(&format!(
                        "[PASTE_THREAD] post-check CHANGED (staged {} chars, now {} chars) — retry signal.",
                        want.len(),
                        got.len()
                    ));
                    true
                }
            },
        };
        let mut did_retry = false;
        if send_mismatch || post_changed {
            log_diag("[PASTE_THREAD] retry 1/1: re-staging identical content + re-focusing...");
            if write_item_to_clipboard(&restage_item, restage_plain).is_ok() {
                crate::watcher::mark_paste(&restage_item);
            }
            if let Some(hwnd_val) = target_hwnd {
                let target = HWND(hwnd_val as *mut _);
                for _ in 0..3 {
                    if try_bring_to_foreground(target) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            thread::sleep(Duration::from_millis(150));
            let retry_fg = unsafe { GetForegroundWindow() };
            let retry_chord = if is_text_clip {
                terminal_paste_chord_for_hwnd(retry_fg)
            } else {
                PasteChord::CtrlV
            };
            inject_paste_chord(retry_chord);
            did_retry = true;
            log_diag("[PASTE_THREAD] retry 1/1 injected (same content). No further retries.");
        }

        // Critical section ends here: clipboard content + keystrokes are
        // delivered. Release the guard BEFORE the optional deselect so a
        // fast consecutive paste is never dropped. The caret nudge below
        // aborts the moment focus leaves this target, so it is safe to
        // run unguarded alongside a following paste.
        PASTE_IN_FLIGHT.store(false, Ordering::SeqCst);

        // Give the target browser a brief beat to process the retry Ctrl+V
        // before sending the optional deselect keystroke.
        if did_retry && deselect_after {
            thread::sleep(Duration::from_millis(60));
        }

        // v32-C: optional deselect (setting-gated, web-class only, one
        // Right). Default configuration sends NO post-paste keystroke.
        maybe_deselect_after_paste(deselect_after);
    });

    Ok(())
}

fn transformed_item(item: &ClipItem, transform: PasteTransform) -> Result<ClipItem, String> {
    if transform == PasteTransform::Original {
        return Ok(item.clone());
    }

    let source = item.text_content.as_deref().filter(|s| !s.is_empty()).unwrap_or(&item.title);
    let text = match transform {
        PasteTransform::Path => {
            let p = paths_of(item);
            if p.is_empty() { return Err("The file isn’t there any more".into()) }
            crate::drag::quoted(&p.join("\n"))
        }
        PasteTransform::PlainText => strip_markdown_and_html(source, item.html_content.as_deref()),
        PasteTransform::Markdown => transform_to_markdown(item, source),
        PasteTransform::Json => transform_to_json(source)?,
        PasteTransform::Uppercase => source.to_uppercase(),
        PasteTransform::Lowercase => source.to_lowercase(),
        PasteTransform::TitleCase => transform_to_title_case(source),
        PasteTransform::Base64Encode => transform_to_base64_encode(source),
        PasteTransform::Base64Decode => transform_to_base64_decode(source)?,
        PasteTransform::UrlEncode => transform_to_url_encode(source),
        PasteTransform::UrlDecode => transform_to_url_decode(source)?,
        PasteTransform::Original => unreachable!(),
    };

    let mut transformed = item.clone();
    transformed.content_type = "text".to_string();
    transformed.title = text.lines().next().unwrap_or("Transformed clip").trim().to_string();
    transformed.text_content = Some(text.clone());
    transformed.html_content = None;
    transformed.rtf_content = None;
    (transformed.image_path, transformed.file_paths) = (None, None);
    transformed.file_size = text.len() as u64;
    Ok(transformed)
}

fn transform_to_title_case(input: &str) -> String {
    let mut result = String::new();
    let mut capitalize_next = true;
    for c in input.chars() {
        if c.is_alphabetic() {
            if capitalize_next {
                result.extend(c.to_uppercase());
                capitalize_next = false;
            } else {
                result.extend(c.to_lowercase());
            }
        } else {
            capitalize_next = true;
            result.push(c);
        }
    }
    result
}

fn transform_to_base64_encode(input: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(input.as_bytes())
}

fn try_decode_b64_str(input: &str) -> Option<String> {
    use base64::Engine;
    let clean: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();

    if clean.is_empty() || clean.len() < 2 {
        return None;
    }

    // Check if contains valid base64 chars
    let is_valid_chars = clean.chars().all(|c| {
        c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '-' || c == '_' || c == '='
    });
    if !is_valid_chars {
        return None;
    }

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&clean))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&clean))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&clean))
        .or_else(|_| {
            let pad_needed = (4 - (clean.len() % 4)) % 4;
            let mut padded = clean.clone();
            for _ in 0..pad_needed {
                padded.push('=');
            }
            base64::engine::general_purpose::STANDARD
                .decode(&padded)
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&padded))
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&padded))
        })
        .ok()?;

    if decoded.is_empty() {
        return None;
    }

    match String::from_utf8(decoded.clone()) {
        Ok(s) => Some(s),
        Err(_) => Some(String::from_utf8_lossy(&decoded).to_string()),
    }
}

fn transform_to_base64_decode(input: &str) -> Result<String, String> {
    let mut raw = input.trim().to_string();

    // 1. Strip surrounding quotes / backticks / brackets / parentheses
    raw = raw
        .trim_matches(|c: char| {
            c == '"'
                || c == '\''
                || c == '`'
                || c == '('
                || c == ')'
                || c == '['
                || c == ']'
                || c == '{'
                || c == '}'
        })
        .trim()
        .to_string();

    // 2. Strip data URI prefix if present
    if let Some(idx) = raw.find(";base64,") {
        raw = raw[idx + 8..].trim().to_string();
    } else if let Some(idx) = raw.find("base64,") {
        raw = raw[idx + 7..].trim().to_string();
    }

    // 3. Strip auth prefixes (Basic, Bearer, Token)
    let lower = raw.to_lowercase();
    if lower.starts_with("basic ") {
        raw = raw[6..].trim().to_string();
    } else if lower.starts_with("bearer ") {
        raw = raw[7..].trim().to_string();
    } else if lower.starts_with("token ") {
        raw = raw[6..].trim().to_string();
    }

    // 4. Try direct decode
    if let Some(res) = try_decode_b64_str(&raw) {
        return Ok(res);
    }

    // 5. If input contains percent-encoding (e.g. %3D for =), url-decode first then try
    if raw.contains('%') {
        if let Ok(urldecoded) = transform_to_url_decode(&raw) {
            if let Some(res) = try_decode_b64_str(&urldecoded) {
                return Ok(res);
            }
        }
    }

    // 6. Try word-by-word token extraction (e.g. if embedded in a sentence or key-value pair)
    for word in raw.split_whitespace() {
        let clean_word = word.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric()
                && c != '+'
                && c != '/'
                && c != '-'
                && c != '_'
                && c != '='
        });
        if clean_word.len() >= 4 {
            if let Some(res) = try_decode_b64_str(clean_word) {
                return Ok(res);
            }
        }
    }

    // 7. Fallback: return raw text if decoding was not possible so paste never fails
    Ok(raw)
}

fn transform_to_url_encode(input: &str) -> String {
    let mut encoded = String::new();
    for b in input.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(b as char);
            }
            _ => {
                encoded.push_str(&format!("%{:02X}", b));
            }
        }
    }
    encoded
}

fn transform_to_url_decode(input: &str) -> Result<String, String> {
    let input_bytes = input.as_bytes();
    let mut bytes = Vec::with_capacity(input_bytes.len());
    let mut i = 0;

    while i < input_bytes.len() {
        if input_bytes[i] == b'%' && i + 2 < input_bytes.len() {
            let hex_slice = &input_bytes[i + 1..i + 3];
            if let Ok(hex_str) = std::str::from_utf8(hex_slice) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    bytes.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if input_bytes[i] == b'+' {
            bytes.push(b' ');
            i += 1;
            continue;
        }

        bytes.push(input_bytes[i]);
        i += 1;
    }

    match String::from_utf8(bytes.clone()) {
        Ok(s) => Ok(s),
        Err(_) => Ok(String::from_utf8_lossy(&bytes).to_string()),
    }
}

fn strip_markdown_and_html(text: &str, html: Option<&str>) -> String {
    let source_text = if !text.trim().is_empty() {
        text.to_string()
    } else if let Some(html_str) = html {
        let fragment = extract_html_fragment(html_str);
        if let Ok(re_html) = Regex::new(r"<[^>]*>") {
            let cleaned = re_html.replace_all(fragment, "");
            if !cleaned.trim().is_empty() {
                cleaned.to_string()
            } else {
                text.to_string()
            }
        } else {
            text.to_string()
        }
    } else {
        text.to_string()
    };

    strip_markdown_syntax(&source_text)
}

fn strip_markdown_syntax(input: &str) -> String {
    let mut s = input.to_string();

    if let Ok(re_code_block) = Regex::new(r"(?m)^```\w*\n?|```$") {
        s = re_code_block.replace_all(&s, "").to_string();
    }
    if let Ok(re_headers) = Regex::new(r"(?m)^#{1,6}\s+") {
        s = re_headers.replace_all(&s, "").to_string();
    }
    if let Ok(re_quote) = Regex::new(r"(?m)^>\s+") {
        s = re_quote.replace_all(&s, "").to_string();
    }
    if let Ok(re_list) = Regex::new(r"(?m)^[\s]*[-*+]\s+") {
        s = re_list.replace_all(&s, "").to_string();
    }
    if let Ok(re_bold_italic) = Regex::new(r"\*{1,3}(.*?)\*{1,3}|_{1,3}(.*?)_{1,3}") {
        s = re_bold_italic.replace_all(&s, "$1$2").to_string();
    }
    if let Ok(re_strike) = Regex::new(r"~~(.*?)~~") {
        s = re_strike.replace_all(&s, "$1").to_string();
    }
    if let Ok(re_inline_code) = Regex::new(r"`([^`]+)`") {
        s = re_inline_code.replace_all(&s, "$1").to_string();
    }
    if let Ok(re_link) = Regex::new(r"\[([^\]]+)\]\([^)]+\)") {
        s = re_link.replace_all(&s, "$1").to_string();
    }
    if let Ok(re_img) = Regex::new(r"!\[([^\]]*)\]\([^)]+\)") {
        s = re_img.replace_all(&s, "$1").to_string();
    }

    s.trim().to_string()
}

fn transform_to_markdown(item: &ClipItem, fallback_text: &str) -> String {
    let Some(html) = item.html_content.as_deref() else {
        return fallback_text.to_string();
    };

    let fragment = extract_html_fragment(html);
    let markdown = html2md::parse_html(fragment);
    if markdown.trim().is_empty() {
        fallback_text.to_string()
    } else {
        markdown.trim().to_string()
    }
}

/// Copied web or document text as Markdown, for showing it formatted.
pub fn html_to_markdown(html: &str) -> String { html2md::parse_html(extract_html_fragment(html)).trim().to_owned() }

pub fn extract_html_fragment(html: &str) -> &str {
    let start_marker = "<!--StartFragment-->";
    let end_marker = "<!--EndFragment-->";
    if let (Some(s), Some(e)) = (html.find(start_marker), html.find(end_marker)) {
        if e > s + start_marker.len() {
            return html[s + start_marker.len()..e].trim_matches('\0').trim();
        }
    }

    let offset = |name: &str| {
        html.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|value| value.trim().parse::<usize>().ok())
    };
    if let (Some(start), Some(end)) = (offset("StartFragment:"), offset("EndFragment:")) {
        if end > start && end <= html.len() {
            if let Some(slice) = html.get(start..end) {
                let trimmed = slice.trim_matches('\0').trim();
                if !trimmed.is_empty() {
                    return trimmed;
                }
            }
        }
    }

    if html.starts_with("Version:") {
        if let Some(body_pos) = html.find("<body") {
            if let Some(tag_end) = html[body_pos..].find('>') {
                let content_start = body_pos + tag_end + 1;
                let content_end = html.find("</body>").unwrap_or(html.len());
                if content_end > content_start {
                    return html[content_start..content_end].trim_matches('\0').trim();
                }
            }
        }
    }

    html.trim_matches('\0').trim()
}

pub fn wrap_in_cf_html(html_fragment: &str) -> String {
    let header_template = "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000280\r\nStartFragment:0000000140\r\nEndFragment:0000000240\r\n";
    let prefix = "<html><body>\r\n<!--StartFragment-->";
    let suffix = "<!--EndFragment-->\r\n</body></html>\0";

    let start_html = header_template.len();
    let start_fragment = start_html + prefix.len();
    let end_fragment = start_fragment + html_fragment.as_bytes().len();
    let end_html = end_fragment + suffix.len() - 1; // excluding \0

    let header = format!(
        "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        start_html, end_html, start_fragment, end_fragment
    );

    format!("{}{}{}{}", header, prefix, html_fragment, suffix)
}

fn transform_to_json(text: &str) -> Result<String, String> {
    let input = text.trim();
    if input.is_empty() {
        return Err("Paste as JSON needs text content".to_string());
    }

    if let Ok(value) = serde_json::from_str::<Value>(input) {
        if let Ok(pretty) = serde_json::to_string_pretty(&value) {
            return Ok(pretty);
        }
    }

    if let Some(value) = parse_xmlish_object(input) {
        if let Ok(pretty) = serde_json::to_string_pretty(&Value::Object(value)) {
            return Ok(pretty);
        }
    }

    if let Some(value) = parse_key_value_object(input) {
        if let Ok(pretty) = serde_json::to_string_pretty(&Value::Object(value)) {
            return Ok(pretty);
        }
    }

    // Fallback for plain text: format into a JSON object so Paste as JSON never fails
    let mut map = Map::new();
    map.insert("text".to_string(), Value::String(input.to_string()));
    serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())
}

fn parse_xmlish_object(input: &str) -> Option<Map<String, Value>> {
    let expression = Regex::new(r"(?s)<([A-Za-z_][A-Za-z0-9_.-]*)\b[^>]*>([^<]*)</[A-Za-z_][A-Za-z0-9_.-]*>").ok()?;
    let mut object = Map::new();

    for captures in expression.captures_iter(input) {
        let key = captures.get(1)?.as_str().to_string();
        let value = captures.get(2)?.as_str().trim();
        if !key.is_empty() {
            object.insert(key, json_scalar(value));
        }
    }

    (!object.is_empty()).then_some(object)
}

fn parse_key_value_object(input: &str) -> Option<Map<String, Value>> {
    let lines = input.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>();
    if lines.is_empty() {
        return None;
    }

    let mut object = Map::new();
    for line in lines {
        let (key, value) = line.split_once(':').or_else(|| line.split_once('='))?;
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() || value.is_empty() {
            return None;
        }
        object.insert(key.to_string(), json_scalar(value));
    }

    (!object.is_empty()).then_some(object)
}

fn json_scalar(value: &str) -> Value {
    serde_json::from_str::<Value>(value)
        .ok()
        .filter(|parsed| parsed.is_boolean() || parsed.is_number() || parsed.is_null())
        .unwrap_or_else(|| Value::String(value.trim_matches('"').to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_flat_key_value_lines_to_json() {
        let output = transform_to_json("name: Carbon\nversion: 1.1\nenabled: true").unwrap();
        let parsed = serde_json::from_str::<Value>(&output).unwrap();

        assert_eq!(parsed["name"], "Carbon");
        assert_eq!(parsed["version"], 1.1);
        assert_eq!(parsed["enabled"], true);
    }

    #[test]
    fn converts_flat_xml_style_text_to_json() {
        let output = transform_to_json("<name>Carbon</name><count>3</count>").unwrap();
        let parsed = serde_json::from_str::<Value>(&output).unwrap();

        assert_eq!(parsed["name"], "Carbon");
        assert_eq!(parsed["count"], 3);
    }

    #[test]
    fn strips_markdown_syntax_for_plain_text_paste() {
        let md = "# Heading 1\nThis is **bold** and *italic* with `code` and [link](https://carbon.app).\n- Item 1\n- Item 2";
        let stripped = strip_markdown_syntax(md);
        assert!(!stripped.contains('#'));
        assert!(!stripped.contains("**"));
        assert!(!stripped.contains('`'));
        assert!(stripped.contains("Heading 1"));
        assert!(stripped.contains("bold"));
        assert!(stripped.contains("Item 1"));
    }

    #[test]
    fn uses_html_for_markdown_when_available() {
        let item = ClipItem {
            id: "test".to_string(),
            content_type: "rich_text".to_string(),
            title: "Carbon".to_string(),
            text_content: Some("Carbon".to_string()),
            rtf_content: None,
            html_content: Some("<h1>Carbon</h1><p>Local clipboard manager</p>".to_string()),
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 0,
            is_pinned: false,
            source_app: None,
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };

        let markdown = transform_to_markdown(&item, "Carbon");
        assert!(markdown.contains("Carbon"));
        assert!(markdown.contains("Local clipboard manager"));
        // html2md renders <h1> as a Setext heading (underlined), not "# "
        assert!(markdown.contains('='));
    }

    #[test]
    fn transformed_item_converts_markdown_and_json() {
        let rich_item = ClipItem {
            id: "rich".to_string(),
            content_type: "rich_text".to_string(),
            title: "Title".to_string(),
            text_content: Some("name: Carbon".to_string()),
            rtf_content: None,
            html_content: Some("<h1>Carbon</h1><p>Local clipboard manager</p>".to_string()),
            image_path: None,
            image_width: None,
            image_height: None,
            file_paths: None,
            is_video: false,
            file_size: 0,
            is_pinned: false,
            source_app: None,
            created_at: String::new(),
            updated_at: String::new(),
            qr_content: None,
            is_sensitive: false,
            expires_at: None,
            ocr_text: None,
            name: None,
        };

        let markdown = transformed_item(&rich_item, PasteTransform::Markdown).unwrap();
        assert_eq!(markdown.content_type, "text");
        assert!(markdown.text_content.unwrap().contains("Local clipboard manager"));
        assert!(markdown.html_content.is_none());

        let json = transformed_item(&rich_item, PasteTransform::Json).unwrap();
        assert_eq!(json.content_type, "text");
        let parsed = serde_json::from_str::<Value>(json.text_content.unwrap().as_str()).unwrap();
        assert_eq!(parsed["name"], "Carbon");
        assert!(json.rtf_content.is_none());

        let plain = transformed_item(&rich_item, PasteTransform::PlainText).unwrap();
        assert_eq!(plain.text_content.as_deref(), Some("name: Carbon"));

        let upper = transformed_item(&rich_item, PasteTransform::Uppercase).unwrap();
        assert_eq!(upper.text_content.as_deref(), Some("NAME: CARBON"));

        let lower = transformed_item(&rich_item, PasteTransform::Lowercase).unwrap();
        assert_eq!(lower.text_content.as_deref(), Some("name: carbon"));

        let title = transformed_item(&rich_item, PasteTransform::TitleCase).unwrap();
        assert_eq!(title.text_content.as_deref(), Some("Name: Carbon"));

        let b64_enc = transformed_item(&rich_item, PasteTransform::Base64Encode).unwrap();
        assert_eq!(b64_enc.text_content.as_deref(), Some("bmFtZTogQ2FyYm9u"));

        let mut b64_item = rich_item.clone();
        b64_item.text_content = Some("bmFtZTogQ2FyYm9u".to_string());
        let b64_dec = transformed_item(&b64_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_dec.text_content.as_deref(), Some("name: Carbon"));

        let url_enc = transformed_item(&rich_item, PasteTransform::UrlEncode).unwrap();
        assert_eq!(url_enc.text_content.as_deref(), Some("name%3A%20Carbon"));

        let mut url_item = rich_item.clone();
        url_item.text_content = Some("name%3A%20Carbon".to_string());
        let url_dec = transformed_item(&url_item, PasteTransform::UrlDecode).unwrap();
        assert_eq!(url_dec.text_content.as_deref(), Some("name: Carbon"));

        // Edge case tests for Base64 Decoder
        let mut b64_newline_item = rich_item.clone();
        b64_newline_item.text_content = Some("bmFt\r\nZTog\nQ2Fy\r\nYm9u\n".to_string());
        let b64_nl_dec = transformed_item(&b64_newline_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_nl_dec.text_content.as_deref(), Some("name: Carbon"));

        let mut b64_unpadded_item = rich_item.clone();
        b64_unpadded_item.text_content = Some("SGVsbG8gV29ybGQ".to_string()); // Missing '='
        let b64_unpad_dec = transformed_item(&b64_unpadded_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_unpad_dec.text_content.as_deref(), Some("Hello World"));

        let mut b64_data_uri_item = rich_item.clone();
        b64_data_uri_item.text_content = Some("data:text/plain;base64,SGVsbG8gV29ybGQ=".to_string());
        let b64_uri_dec = transformed_item(&b64_data_uri_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_uri_dec.text_content.as_deref(), Some("Hello World"));

        let mut b64_auth_item = rich_item.clone();
        b64_auth_item.text_content = Some("Basic SGVsbG8gV29ybGQ=".to_string());
        let b64_auth_dec = transformed_item(&b64_auth_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_auth_dec.text_content.as_deref(), Some("Hello World"));

        let mut b64_paren_item = rich_item.clone();
        b64_paren_item.text_content = Some("(SGVsbG8=)".to_string());
        let b64_paren_dec = transformed_item(&b64_paren_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_paren_dec.text_content.as_deref(), Some("Hello"));

        let mut b64_urlenc_item = rich_item.clone();
        b64_urlenc_item.text_content = Some("SGVsbG8%3D".to_string());
        let b64_urlenc_dec = transformed_item(&b64_urlenc_item, PasteTransform::Base64Decode).unwrap();
        assert_eq!(b64_urlenc_dec.text_content.as_deref(), Some("Hello"));

        // Edge case tests for URL Decoder
        let mut url_query_item = rich_item.clone();
        url_query_item.text_content = Some("https://example.com/search?q=hello+world&lang=en%20US".to_string());
        let url_query_dec = transformed_item(&url_query_item, PasteTransform::UrlDecode).unwrap();
        assert_eq!(url_query_dec.text_content.as_deref(), Some("https://example.com/search?q=hello world&lang=en US"));

        let mut url_utf8_item = rich_item.clone();
        url_utf8_item.text_content = Some("%E4%BD%A0%E5%A5%BD%2C%20%F0%9F%8C%8D".to_string()); // "你好, 🌍"
        let url_utf8_dec = transformed_item(&url_utf8_item, PasteTransform::UrlDecode).unwrap();
        assert_eq!(url_utf8_dec.text_content.as_deref(), Some("你好, 🌍"));

        // Original returns the item untouched.
        let original = transformed_item(&rich_item, PasteTransform::Original).unwrap();
        assert_eq!(original.content_type, "rich_text");
        assert!(original.html_content.is_some());
    }

    #[test]
    fn wraps_and_extracts_cf_html() {
        let frag = "<h1>Heading</h1><p>Paragraph with <b>bold</b></p>";
        let cf_html = wrap_in_cf_html(frag);
        assert!(cf_html.starts_with("Version:0.9\r\nStartHTML:"));
        assert!(cf_html.contains("<!--StartFragment-->"));
        assert!(cf_html.contains("<!--EndFragment-->"));

        let extracted = extract_html_fragment(&cf_html);
        assert_eq!(extracted, frag);
    }

    #[test]
    fn web_deselect_window_class_matches_browsers_and_rejects_native_apps() {
        assert!(is_web_deselect_window_class("Chrome_WidgetWin_1"));
        assert!(is_web_deselect_window_class("Chrome_WidgetWin_0"));
        assert!(is_web_deselect_window_class("MozillaWindowClass"));
        assert!(is_web_deselect_window_class("MozillaDialogClass"));
        assert!(is_web_deselect_window_class("ApplicationFrameWindow"));

        assert!(!is_web_deselect_window_class("Notepad"));
        assert!(!is_web_deselect_window_class("CASCADIA_HOSTING_WINDOW_CLASS"));
        assert!(!is_web_deselect_window_class("OpusApp"));
        assert!(!is_web_deselect_window_class(""));
    }

    #[test]
    fn only_a_dropped_path_is_let_go_of() {
        let one = "C:\\Users\\a b\\Temp\\img.png";
        assert!(is_dropped(one, one));
        assert!(is_dropped(&format!("cats {one}"), one));
        assert!(is_dropped("C:\\a.png C:\\b.png", "C:\\a.png\r\nC:\\b.png"), "a field of one line");
        assert!(!is_dropped("something the person marked", one));
        assert!(!is_dropped("", one));
        assert!(!is_dropped("x", ""));
    }
    #[test]
    fn maybe_deselect_after_drop_noops_when_disabled_or_nontext_or_zero_hwnd() {
        maybe_deselect_after_drop(false, 0x1234, true);
        maybe_deselect_after_drop(true, 0x1234, false);
        maybe_deselect_after_drop(true, 0, true);
    }

    #[test]
    fn terminal_paste_chord_picks_safe_chord_per_terminal_family() {
        // Windows Terminal binds Terminal.PasteFromClipboard to Ctrl+V (which
        // sends bracketed paste universally to Claude Code, OpenCode, Codex, etc.).
        assert_eq!(
            terminal_paste_chord_for_class("CASCADIA_HOSTING_WINDOW_CLASS", Some("WindowsTerminal.exe")),
            PasteChord::CtrlV
        );
        assert_eq!(
            terminal_paste_chord_for_class("Alacritty", Some("alacritty.exe")),
            PasteChord::CtrlShiftV
        );
        assert_eq!(
            terminal_paste_chord_for_class("WezTerm", Some("wezterm-gui.exe")),
            PasteChord::CtrlShiftV
        );
        assert_eq!(
            terminal_paste_chord_for_class("mintty", Some("mintty.exe")),
            PasteChord::ShiftInsert
        );
        assert_eq!(
            terminal_paste_chord_for_class("PuTTYWindowClass", Some("putty.exe")),
            PasteChord::ShiftInsert
        );
        assert_eq!(
            terminal_paste_chord_for_class("VirtualConsoleClass", Some("ConEmu64.exe")),
            PasteChord::ShiftInsert
        );
        assert_eq!(
            terminal_paste_chord_for_class("ConsoleWindowClass", Some("cmd.exe")),
            PasteChord::ConsoleMenu
        );
        assert_eq!(
            terminal_paste_chord_for_class("Chrome_WidgetWin_1", Some("chrome.exe")),
            PasteChord::CtrlV
        );
        assert_eq!(
            terminal_paste_chord_for_class("Notepad", Some("notepad.exe")),
            PasteChord::CtrlV
        );
    }

    #[test]
    fn external_drop_fallback_class_blocks_desktop_and_taskbar_but_allows_apps() {
        assert!(!is_external_drop_fallback_class(""));
        assert!(!is_external_drop_fallback_class("Progman"));
        assert!(!is_external_drop_fallback_class("WorkerW"));
        assert!(!is_external_drop_fallback_class("Shell_TrayWnd"));
        assert!(!is_external_drop_fallback_class("Shell_SecondaryTrayWnd"));
        assert!(!is_external_drop_fallback_class("Windows.UI.Core.CoreWindow"));

        assert!(is_external_drop_fallback_class("CASCADIA_HOSTING_WINDOW_CLASS"));
        assert!(is_external_drop_fallback_class("ConsoleWindowClass"));
        assert!(is_external_drop_fallback_class("Chrome_WidgetWin_1"));
        assert!(is_external_drop_fallback_class("Zed::Window"));
        assert!(is_external_drop_fallback_class("Notepad"));
    }

    #[test]
    fn gpui_window_class_matches_zed_and_pebrel_family() {
        assert!(is_gpui_window_class("Zed::Window"));
        assert!(is_gpui_window_class("zed::window"));
        assert!(!is_gpui_window_class("Chrome_WidgetWin_1"));
        assert!(!is_gpui_window_class("CASCADIA_HOSTING_WINDOW_CLASS"));
        assert_eq!(
            terminal_paste_chord_for_class("Zed::Window", Some("pebrel.exe")),
            PasteChord::CtrlV
        );
        assert_eq!(
            terminal_paste_chord_for_class("Chrome_WidgetWin_1", Some("Orca.exe")),
            PasteChord::CtrlV
        );
    }

    #[test]
    fn known_web_browser_exe_covers_modern_browsers_only() {
        assert!(is_known_web_browser_exe("chrome.exe"));
        assert!(is_known_web_browser_exe("Comet.exe"));
        assert!(is_known_web_browser_exe("Dia.exe"));
        assert!(is_known_web_browser_exe("zen.exe"));
        assert!(is_known_web_browser_exe("Arc.exe"));
        assert!(!is_known_web_browser_exe("WindowsTerminal.exe"));
        assert!(!is_known_web_browser_exe("pebrel.exe"));
        assert!(!is_known_web_browser_exe("Orca.exe"));
        assert!(!is_known_web_browser_exe("notepad.exe"));
    }
}

fn open_clipboard_with_retry() -> bool {
    unsafe {
        for _ in 0..10 {
            if OpenClipboard(HWND::default()).is_ok() {
                return true;
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
    false
}

pub fn write_item_to_clipboard(item: &ClipItem, plain_text_only: bool) -> Result<(), String> {
    // Tests on a hidden desktop share the clipboard with the person at the computer.
    if cfg!(debug_assertions) && std::env::var_os("CARBON_QUIET").is_some() {
        // What would have been on it, for them to read.
        let line = serde_json::json!({"type": item.content_type, "text": item.text_content, "html": item.html_content, "image": item.image_path, "files": item.file_paths, "plain": plain_text_only});
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(crate::paths::data().join("clipboard.jsonl")) { let _ = writeln!(f, "{line}"); }
        return Ok(())
    }
    unsafe {
        if !open_clipboard_with_retry() {
            return Err("Could not open clipboard".to_string());
        }

        EmptyClipboard().map_err(|e| e.to_string())?;

        // v32-B1: sequence + staged-format inventory for the post-check.
        let seq = CLIP_SEQ.fetch_add(1, Ordering::SeqCst);
        log_diag(&format!(
            "[CLIP_SEQ #{seq}] staging type='{}' plain_only={} unicode={} html={} image={} files={}",
            item.content_type,
            plain_text_only,
            item.text_content.is_some(),
            item.html_content.is_some(),
            item.image_path.is_some(),
            item.file_paths.is_some(),
        ));

        let html_format = RegisterClipboardFormatW(
            PCWSTR("HTML Format\0".encode_utf16().collect::<Vec<u16>>().as_ptr()),
        );

        if !plain_text_only {
            // A. Image
            if item.content_type == "image" {
                if let Some(ref img_path_str) = item.image_path {
                    let path = PathBuf::from(img_path_str);
                    if let Ok(img) = image::open(&path) {
                        let rgba = img.to_rgba8();
                        let (width, height) = rgba.dimensions();
                        if let Some(dib_data) = rgba_to_dib(&rgba, width, height) {
                            if let Ok(h_mem) = GlobalAlloc(GMEM_MOVEABLE, dib_data.len()) {
                                let ptr = GlobalLock(h_mem);
                                if !ptr.is_null() {
                                    std::ptr::copy_nonoverlapping(
                                        dib_data.as_ptr(),
                                        ptr as *mut u8,
                                        dib_data.len(),
                                    );
                                    GlobalUnlock(h_mem).ok();
                                    let _ = SetClipboardData(CF_DIB, HANDLE(h_mem.0));
                                }
                            }
                        }
                    }
                }
            }
            // B. Files
            else if item.content_type == "file" {
                if let Some(ref file_paths_json) = item.file_paths {
                    if let Ok(paths) = serde_json::from_str::<Vec<String>>(file_paths_json) {
                        if !paths.is_empty() {
                            set_clipboard_hdrop(&paths);
                        }
                    }
                }
            }
            // C. Rich text HTML / RTF
            else if item.content_type == "rich_text" || item.html_content.is_some() || item.rtf_content.is_some() {
                if let Some(ref html) = item.html_content {
                    let cf_html = if html.starts_with("Version:") {
                        html.clone()
                    } else {
                        wrap_in_cf_html(html)
                    };
                    set_clipboard_raw_bytes(html_format, cf_html.as_bytes());
                }
                // NOTE: RTF is deliberately NOT written for pastes. When both
                // text/html and text/rtf are present, rich web editors (e.g.
                // ChatGPT's composer) can import both formats and insert the
                // content TWICE. HTML + plain text is unambiguous everywhere;
                // the stored rtf_content is still available for future use.
            }
        }

        // Always set plain text as fallback or primary text
        if let Some(ref text) = item.text_content {
            let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes_len = utf16.len() * 2;
            if let Ok(h_mem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes_len) {
                let ptr = GlobalLock(h_mem);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(utf16.as_ptr() as *const u8, ptr as *mut u8, bytes_len);
                    GlobalUnlock(h_mem).ok();
                    let _ = SetClipboardData(CF_UNICODETEXT, HANDLE(h_mem.0));
                }
            }
        }

        CloseClipboard().ok();
    }

    Ok(())
}

fn set_clipboard_raw_bytes(format: u32, bytes: &[u8]) {
    if format == 0 {
        return;
    }
    unsafe {
        if let Ok(h_mem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len() + 1) {
            let ptr = GlobalLock(h_mem);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
                *(ptr as *mut u8).add(bytes.len()) = 0;
                GlobalUnlock(h_mem).ok();
                let _ = SetClipboardData(format, HANDLE(h_mem.0));
            }
        }
    }
}

fn set_clipboard_hdrop(paths: &[String]) {
    use windows::Win32::UI::Shell::DROPFILES;

    let mut buffer: Vec<u16> = Vec::new();
    for p in paths {
        buffer.extend(p.encode_utf16());
        buffer.push(0);
    }
    buffer.push(0); // Double null terminator

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_size = header_size + (buffer.len() * 2);

    unsafe {
        if let Ok(h_mem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_size) {
            let ptr = GlobalLock(h_mem);
            if !ptr.is_null() {
                let df = ptr as *mut DROPFILES;
                (*df).pFiles = header_size as u32;
                (*df).fWide = windows::Win32::Foundation::BOOL(1);

                let dest = (ptr as *mut u8).add(header_size) as *mut u16;
                std::ptr::copy_nonoverlapping(buffer.as_ptr(), dest, buffer.len());

                GlobalUnlock(h_mem).ok();
                let _ = SetClipboardData(CF_HDROP, HANDLE(h_mem.0));
            }
        }
    }
}

fn rgba_to_dib(rgba: &image::RgbaImage, width: u32, height: u32) -> Option<Vec<u8>> {
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let bytes_per_pixel = 4;
    let row_stride = width as usize * bytes_per_pixel;
    let pixel_bytes_size = row_stride * height as usize;
    let total_size = header_size + pixel_bytes_size;

    let mut dib = vec![0u8; total_size];

    let header = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: width as i32,
        biHeight: height as i32, // positive for bottom-up DIB
        biPlanes: 1,
        biBitCount: 32,
        biCompression: 0, // BI_RGB
        biSizeImage: pixel_bytes_size as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    unsafe {
        std::ptr::copy_nonoverlapping(
            &header as *const _ as *const u8,
            dib.as_mut_ptr(),
            header_size,
        );
    }

    let pixel_buf = &mut dib[header_size..];

    for y in 0..height {
        let src_y = height - 1 - y; // Bottom-up
        for x in 0..width {
            let p = rgba.get_pixel(x, src_y);
            let dst_idx = (y as usize * row_stride) + (x as usize * 4);
            pixel_buf[dst_idx] = p[2];     // B
            pixel_buf[dst_idx + 1] = p[1]; // G
            pixel_buf[dst_idx + 2] = p[0]; // R
            pixel_buf[dst_idx + 3] = p[3]; // A
        }
    }

    Some(dib)
}

fn inject_ctrl_v() {
    unsafe {
        let fg = GetForegroundWindow();
        log_diag(&format!(
            "[INJECT_CTRL_V] Starting injection. Current Foreground Window: {}",
            get_window_diag_info(fg)
        ));

        let scan_ctrl = MapVirtualKeyW(VK_CONTROL.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_v = MapVirtualKeyW(VK_V.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_shift = MapVirtualKeyW(VK_SHIFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_alt = MapVirtualKeyW(VK_MENU.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_lwin = MapVirtualKeyW(VK_LWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_rwin = MapVirtualKeyW(VK_RWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;

        // 1. Release physical modifier keys if held (Win, Shift, Alt, Ctrl)
        let release_modifiers = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: scan_lwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RWIN,
                        wScan: scan_rwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_MENU,
                        wScan: scan_alt,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let rel_res = SendInput(&release_modifiers, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[INJECT_CTRL_V] Step 1: Released modifiers (SendInput returned {})", rel_res));

        thread::sleep(Duration::from_millis(20));

        // 2. Press Ctrl DOWN
        let ctrl_down = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let c_down_res = SendInput(&ctrl_down, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[INJECT_CTRL_V] Step 2: Sent Ctrl DOWN (SendInput returned {})", c_down_res));

        thread::sleep(Duration::from_millis(15));

        // 3. Press V DOWN
        let v_down = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        wScan: scan_v,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let v_down_res = SendInput(&v_down, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[INJECT_CTRL_V] Step 3: Sent V DOWN (SendInput returned {})", v_down_res));

        thread::sleep(Duration::from_millis(25));

        // 4. Release V UP
        let v_up = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        wScan: scan_v,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let v_up_res = SendInput(&v_up, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[INJECT_CTRL_V] Step 4: Sent V UP (SendInput returned {})", v_up_res));

        thread::sleep(Duration::from_millis(15));

        // 5. Release Ctrl UP
        let ctrl_up = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let c_up_res = SendInput(&ctrl_up, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[INJECT_CTRL_V] Step 5: Sent Ctrl UP (SendInput returned {})", c_up_res));

        let fg_end = GetForegroundWindow();
        log_diag(&format!(
            "[INJECT_CTRL_V] Finished. Final Foreground Window: {}",
            get_window_diag_info(fg_end)
        ));
    }
}

/// Injects Ctrl+C into the currently focused window (releases held modifiers
/// first, mirroring inject_ctrl_v). Used to snapshot `{selection}`.
#[allow(dead_code)]
fn inject_ctrl_c() {
    unsafe {
        let scan_ctrl = MapVirtualKeyW(VK_CONTROL.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_c = MapVirtualKeyW(VK_C.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_shift = MapVirtualKeyW(VK_SHIFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_alt = MapVirtualKeyW(VK_MENU.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_lwin = MapVirtualKeyW(VK_LWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_rwin = MapVirtualKeyW(VK_RWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;

        let release_modifiers = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: scan_lwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RWIN,
                        wScan: scan_rwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_MENU,
                        wScan: scan_alt,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(&release_modifiers, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(20));

        let ctrl_down = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    wScan: scan_ctrl,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&ctrl_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let c_down = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_C,
                    wScan: scan_c,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&c_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(25));

        let c_up = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_C,
                    wScan: scan_c,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&c_up, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let ctrl_up = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    wScan: scan_ctrl,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&ctrl_up, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Sends a single Right-arrow press (down+up, batched into one SendInput).
/// Collapses a post-paste/post-drop selection to its end so inserted text lands
/// unhighlighted. Includes `KEYEVENTF_EXTENDEDKEY` so Windows/Chromium treats
/// scan code 0x4D as the dedicated Right Arrow rather than Numpad 6.
/// At an unselected caret it is at most a one-char nudge — hence browser-gated
/// by definition, never unconditional.
fn inject_right_arrow() {
    unsafe {
        let scan_right = MapVirtualKeyW(VK_RIGHT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let events = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RIGHT,
                        wScan: scan_right,
                        dwFlags: KEYEVENTF_EXTENDEDKEY,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RIGHT,
                        wScan: scan_right,
                        dwFlags: KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let sent = SendInput(&events, std::mem::size_of::<INPUT>() as i32);
        log_diag(&format!("[DESELECT] Right-arrow sent (SendInput returned {sent})"));
    }
}

/// Paste shortcut chord selected for a target window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteChord {
    /// Standard Windows paste (`Ctrl+V`).
    CtrlV,
    /// Modern terminal host paste (`Ctrl+Shift+V`) — bypasses TUI apps like
    /// Claude Code that intercept `Ctrl+V` for image paste or raw control input.
    CtrlShiftV,
    /// Universal terminal/X11/Chromium paste (`Shift+Insert`) — native in
    /// mintty, PuTTY, ConEmu, and xterm.js without triggering editor chords.
    ShiftInsert,
    /// The classic console window: full-screen programs in it get `Ctrl+V` as a plain key, so the
    /// window itself is told to paste.
    ConsoleMenu,
}

/// Pure classifier selecting the safest text-paste chord for a window class
/// and optional lowercase executable name (e.g. `"wezterm-gui.exe"`).
///
/// - Windows Terminal (`CASCADIA_HOSTING_WINDOW_CLASS`) uses `Ctrl+V` (its default &
///   user-configured `Terminal.PasteFromClipboard` binding, which delivers
///   bracketed paste universally to Claude Code, OpenCode, Codex, PowerShell,
///   and WSL).
/// - Conhost (`ConsoleWindowClass`) pastes from its window menu.
/// - Non-Ctrl+V GPU/Unix terminals (WezTerm, Alacritty, Kitty, Hyper, Tabby,
///   Rio, Ghostty, XTerm) use `Ctrl+Shift+V`.
/// - Classic Unix-on-Windows terminals (Mintty, PuTTY, ConEmu) use `Shift+Insert`.
/// - Electron / Chromium / Win32 apps use `Ctrl+V`.
pub(crate) fn terminal_paste_chord_for_class(class: &str, exe_name: Option<&str>) -> PasteChord {
    let exe_lower = exe_name.unwrap_or("").to_lowercase();
    if class.eq_ignore_ascii_case("WezTerm")
        || class.eq_ignore_ascii_case("Alacritty")
        || class.eq_ignore_ascii_case("kitty")
        || class.eq_ignore_ascii_case("XTerm")
        || matches!(
            exe_lower.as_str(),
            "wezterm-gui.exe"
                | "alacritty.exe"
                | "kitty.exe"
                | "hyper.exe"
                | "tabby.exe"
                | "rio.exe"
                | "ghostty.exe"
        )
    {
        return PasteChord::CtrlShiftV;
    }

    if class.eq_ignore_ascii_case("mintty")
        || class.eq_ignore_ascii_case("PuTTYWindowClass")
        || class.eq_ignore_ascii_case("ConEmu")
        || class.eq_ignore_ascii_case("VirtualConsoleClass")
        || matches!(
            exe_lower.as_str(),
            "mintty.exe" | "putty.exe" | "conemu64.exe" | "conemuc64.exe"
        )
    {
        return PasteChord::ShiftInsert;
    }

    if class.eq_ignore_ascii_case("ConsoleWindowClass") { return PasteChord::ConsoleMenu }
    PasteChord::CtrlV
}

fn terminal_paste_chord_for_hwnd(hwnd: HWND) -> PasteChord {
    if hwnd.0.is_null() {
        return PasteChord::CtrlV;
    }
    let class = get_window_class_name(hwnd);
    let exe = get_window_exe_name(hwnd);
    terminal_paste_chord_for_class(&class, exe.as_deref())
}

/// Selects the paste chord for a universal drop-fallback (where the target
/// window REJECTED native OLE `CF_UNICODETEXT` with `DROPEFFECT_NONE`).
/// Uses the same target-native chord as direct paste (`Ctrl+V` for Windows
/// Terminal, Conhost, and Electron/Chromium apps like GOAT, VS Code, Cursor,
/// OpenCode, and Codex; `Ctrl+Shift+V` for WezTerm/Alacritty/Kitty; and
/// `Shift+Insert` for Mintty/PuTTY/ConEmu).
fn drop_fallback_paste_chord_for_hwnd(hwnd: HWND) -> PasteChord {
    terminal_paste_chord_for_hwnd(hwnd)
}

fn inject_paste_chord(chord: PasteChord) {
    match chord {
        PasteChord::CtrlV => inject_ctrl_v(),
        PasteChord::CtrlShiftV => inject_ctrl_shift_v(),
        PasteChord::ShiftInsert => inject_shift_insert(),
        PasteChord::ConsoleMenu => unsafe {
            // Paste in the console window's own menu. Its number has been the same since Windows 2000.
            use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::{PostMessageW, WM_COMMAND}};
            PostMessageW(GetForegroundWindow(), WM_COMMAND, WPARAM(0xFFF1), LPARAM(0)).ok();
        },
    }
}
/// Pastes the text on the clipboard the way the app in front takes it.
pub(crate) fn inject_text_paste() { inject_paste_chord(terminal_paste_chord_for_hwnd(unsafe { GetForegroundWindow() })) }

/// Sends `Ctrl+Shift+V` (releasing stuck modifiers first) for modern terminals
/// like Windows Terminal running TUI coding agents (e.g. Claude Code).
fn inject_ctrl_shift_v() {
    unsafe {
        let scan_ctrl = MapVirtualKeyW(VK_CONTROL.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_shift = MapVirtualKeyW(VK_SHIFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_v = MapVirtualKeyW(VK_V.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_alt = MapVirtualKeyW(VK_MENU.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_lwin = MapVirtualKeyW(VK_LWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_rwin = MapVirtualKeyW(VK_RWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;

        let release_modifiers = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: scan_lwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RWIN,
                        wScan: scan_rwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_MENU,
                        wScan: scan_alt,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(&release_modifiers, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(20));

        let mods_down = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(&mods_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let v_down = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    wScan: scan_v,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&v_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(25));

        let v_up = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    wScan: scan_v,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&v_up, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let mods_up = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(&mods_up, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Sends `Shift+Insert` (with `KEYEVENTF_EXTENDEDKEY` on `VK_INSERT` so Windows
/// treats scan code 0x52 as dedicated Insert rather than Numpad 0).
fn inject_shift_insert() {
    unsafe {
        let scan_shift = MapVirtualKeyW(VK_SHIFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_ins = MapVirtualKeyW(VK_INSERT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_ctrl = MapVirtualKeyW(VK_CONTROL.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_alt = MapVirtualKeyW(VK_MENU.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_lwin = MapVirtualKeyW(VK_LWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let scan_rwin = MapVirtualKeyW(VK_RWIN.0 as u32, MAPVK_VK_TO_VSC) as u16;

        let release_modifiers = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: scan_lwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_RWIN,
                        wScan: scan_rwin,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_MENU,
                        wScan: scan_alt,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        wScan: scan_ctrl,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_SHIFT,
                        wScan: scan_shift,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(&release_modifiers, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(20));

        let shift_down = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_SHIFT,
                    wScan: scan_shift,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&shift_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let ins_down = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_INSERT,
                    wScan: scan_ins,
                    dwFlags: KEYEVENTF_EXTENDEDKEY,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&ins_down, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(25));

        let ins_up = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_INSERT,
                    wScan: scan_ins,
                    dwFlags: KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&ins_up, std::mem::size_of::<INPUT>() as i32);
        thread::sleep(Duration::from_millis(15));

        let shift_up = [INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_SHIFT,
                    wScan: scan_shift,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }];
        SendInput(&shift_up, std::mem::size_of::<INPUT>() as i32);
    }
}

/// True when the top-level window class belongs to a web/browser/UWP web host
/// whose input controls can leave pasted or dropped text selected.
pub(crate) fn is_web_deselect_window_class(class: &str) -> bool {
    class.starts_with("Chrome_WidgetWin_")
        || class.contains("Mozilla")
        || class == "ApplicationFrameWindow"
}

fn is_known_web_browser_exe(exe_name: &str) -> bool {
    let lower = exe_name.to_lowercase();
    matches!(
        lower.as_str(),
        "chrome.exe"
            | "msedge.exe"
            | "brave.exe"
            | "firefox.exe"
            | "zen.exe"
            | "arc.exe"
            | "comet.exe"
            | "dia.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "floorp.exe"
            | "waterfox.exe"
            | "thorium.exe"
            | "chromium.exe"
            | "helium.exe"
    )
}

fn is_web_deselect_target(hwnd: HWND) -> (bool, String) {
    let class = get_window_class_name(hwnd);
    if is_web_deselect_window_class(&class) {
        return (true, class);
    }
    if let Some(exe) = get_window_exe_name(hwnd) {
        if is_known_web_browser_exe(&exe) {
            return (true, format!("{class} ({exe})"));
        }
    }
    (false, class)
}

/// Probes Windows UI Automation to check whether the currently focused control
/// still holds a non-empty text selection. Used after post-drop deselect so
/// slow/re-selecting search bars (such as YouTube's watch-page search input)
/// receive a confirming Right Arrow ONLY when text is genuinely still selected.
fn focused_element_has_nonempty_selection() -> bool {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_TextPatternId,
    };
    struct ComUninitGuard(bool);
    impl Drop for ComUninitGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    unsafe {
        let _com = ComUninitGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());
        let Ok(automation) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let Ok(focused) = automation.GetFocusedElement() else {
            return false;
        };
        let Ok(tp) = focused.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        else {
            return false;
        };
        let Ok(selection) = tp.GetSelection() else {
            return false;
        };
        let count = selection.Length().unwrap_or(0);
        for idx in 0..count.min(4) {
            if let Ok(range) = selection.GetElement(idx) {
                if let Ok(text) = range.GetText(1) {
                    if !text.is_empty() {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// v32-C: optional post-paste deselect (setting-gated, default OFF per
/// C2 — the default configuration sends NO post-paste keystroke). When the
/// `paste_deselect_after` setting is on AND the foreground window is a
/// web-class target (Chromium Widget / Mozilla / ApplicationFrameWindow),
/// send ONE VK_RIGHT to collapse a selection the paste left behind.
fn maybe_deselect_after_paste(enabled: bool) {
    if !enabled {
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let (is_web, class) = is_web_deselect_target(fg);
    log_diag(&format!(
        "[DESELECT] setting on: fg class='{class}' web={is_web}"
    ));
    if is_web {
        inject_right_arrow();
    }
}

/// Optional post-drop deselect for native OLE text drags into web/browser
/// inputs (e.g. YouTube search bar). Mirrors `maybe_deselect_after_paste`:
/// strictly opt-in (`paste_deselect_after`), text-payload only, web-target
/// scoped, never targets Carbon's own windows, verifies foreground focus,
/// and uses UIA selection verification so slow/re-selecting search bars like
/// YouTube never stay highlighted in blue.
pub(crate) fn maybe_deselect_after_drop(
    enabled: bool,
    target_hwnd_raw: isize,
    is_text_payload: bool,
) {
    if !enabled || !is_text_payload || target_hwnd_raw == 0 {
        return;
    }
    let root_raw = unsafe {
        let raw_hwnd = HWND(target_hwnd_raw as *mut _);
        if raw_hwnd.0.is_null() || !IsWindow(raw_hwnd).as_bool() {
            return;
        }
        let root = GetAncestor(raw_hwnd, GA_ROOT);
        let top = if root.0.is_null() { raw_hwnd } else { root };
        if !IsWindow(top).as_bool() {
            return;
        }
        let mut target_pid = 0u32;
        GetWindowThreadProcessId(top, Some(&mut target_pid));
        if target_pid == 0 || target_pid == std::process::id() {
            return;
        }
        let (is_web, class) = is_web_deselect_target(top);
        log_diag(&format!(
            "[DESELECT_DROP] drop target hwnd=0x{:X} class='{}' web={}",
            top.0 as usize, class, is_web
        ));
        if !is_web {
            return;
        }
        top.0 as isize
    };

    thread::spawn(move || {
        // Wait for the browser's OLE drop handler to insert & highlight text.
        thread::sleep(Duration::from_millis(110));
        let target = HWND(root_raw as *mut _);
        if unsafe { !IsWindow(target).as_bool() } {
            return;
        }
        let is_target_foreground = |hwnd: HWND| -> bool {
            unsafe {
                let fg = GetForegroundWindow();
                if fg.0.is_null() {
                    return false;
                }
                if fg == hwnd {
                    return true;
                }
                let fg_root = GetAncestor(fg, GA_ROOT);
                fg_root == hwnd
            }
        };
        if !is_target_foreground(target) {
            if try_bring_to_foreground(target) {
                // Allow Chromium IPC + SPA focus handlers (e.g. YouTube search
                // bar on a live video page) to settle before sending VK_RIGHT.
                thread::sleep(Duration::from_millis(120));
            }
        }
        if is_target_foreground(target) {
            log_diag(&format!(
                "[DESELECT_DROP] foreground confirmed for 0x{:X} — sending Right Arrow",
                root_raw as usize
            ));
            inject_right_arrow();

            // UIA verification pass (up to 2 checks at +120ms and +160ms): if a
            // heavy SPA search box (like YouTube during video decode) re-selected
            // on focus or finished dropping late, send at most ONE confirming
            // Right Arrow ONLY when UIA proves selection is still non-empty.
            for wait_ms in [120u64, 160u64] {
                thread::sleep(Duration::from_millis(wait_ms));
                if !is_target_foreground(target) {
                    break;
                }
                if focused_element_has_nonempty_selection() {
                    log_diag(&format!(
                        "[DESELECT_DROP] UIA confirmed selection still active in 0x{:X} (+{}ms) — sending confirming Right Arrow",
                        root_raw as usize, wait_ms
                    ));
                    inject_right_arrow();
                    break;
                }
            }
        } else {
            log_diag(&format!(
                "[DESELECT_DROP] skipped Right Arrow: target 0x{:X} not foreground",
                root_raw as usize
            ));
        }
    });
}

/// What is highlighted in the field that has the keyboard.
#[derive(Debug, PartialEq)]
enum Marked { Text(String), Nothing, /** A text field that doesn't say. */ Unsaid }
fn marked() -> Marked {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_EditControlTypeId, UIA_TextPatternId};
    unsafe {
        let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return Marked::Nothing };
        let Ok(e) = ui.GetFocusedElement() else { return Marked::Nothing };
        let said = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).and_then(|p| p.GetSelection()).ok().map(|all| {
            (0..all.Length().unwrap_or(0).min(4)).filter_map(|n| Some(all.GetElement(n).ok()?.GetText(4096).ok()?.to_string())).collect::<String>()
        });
        match said {
            Some(t) if !t.is_empty() => Marked::Text(t),
            None if e.CurrentControlType() == Ok(UIA_EditControlTypeId) => Marked::Unsaid,
            _ => Marked::Nothing,
        }
    }
}
/// Whether the highlight is what was just dropped. Fields of one line leave line breaks out.
fn is_dropped(marked: &str, paths: &str) -> bool {
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let (m, p) = (bare(marked), bare(paths));
    !p.is_empty() && m.contains(&p)
}
/// A picture or a file dropped into a text field of a page leaves its path there, highlighted. The caret
/// then goes to its end. An upload box takes the file itself and shows no path: nothing is pressed there,
/// where an arrow key could turn a page or skip in a video.
pub(crate) fn let_go_of_paths(target: isize, paths: String) {
    let root = unsafe { GetAncestor(HWND(target as *mut _), GA_ROOT) };
    if paths.is_empty() || root.0.is_null() || !is_web_deselect_target(root).0 { return }
    let root = root.0 as isize;
    thread::spawn(move || {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let began = std::time::Instant::now();
        let mut pressed = 0;
        // Pages take the drop in their own time, and some highlight it again.
        while began.elapsed() < Duration::from_millis(3000) && pressed < 3 {
            thread::sleep(Duration::from_millis(120));
            let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }.0 as isize;
            if front != root { continue }
            let go = match marked() { Marked::Text(t) => is_dropped(&t, &paths), Marked::Unsaid => pressed == 0 && began.elapsed() > Duration::from_millis(500), Marked::Nothing => false };
            if go { inject_right_arrow(); pressed += 1; log_diag(&format!("[DESELECT_DROP] let go of a dropped path after {} ms", began.elapsed().as_millis())); }
        }
        if com { unsafe { CoUninitialize() } }
    });
}

/// Pure classifier rejecting Windows desktop/taskbar/shell chrome surfaces so
/// universal text drop-fallback never pastes onto empty desktop or taskbar.
pub(crate) fn is_external_drop_fallback_class(class: &str) -> bool {
    let lower = class.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    !matches!(
        lower.as_str(),
        "progman"
            | "workerw"
            | "shell_traywnd"
            | "shell_secondarytraywnd"
            | "notifyiconoverflowwindow"
            | "toplevelwindowforoverflowxamlisland"
            | "shell_lightdismissoverlay"
            | "windows.ui.core.corewindow"
    )
}

/// True when `hwnd` is a valid, visible, non-minimized external application
/// window (not Carbon itself, not Desktop/Taskbar) eligible for universal
/// text drop-fallback when its OLE `IDropTarget` rejects `CF_UNICODETEXT`.
pub(crate) fn is_external_drop_fallback_window(hwnd: HWND) -> bool {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let top = if root.0.is_null() { hwnd } else { root };
        if !IsWindow(top).as_bool()
            || !IsWindowVisible(top).as_bool()
            || IsIconic(top).as_bool()
        {
            return false;
        }
        let mut target_pid = 0u32;
        GetWindowThreadProcessId(top, Some(&mut target_pid));
        if target_pid == 0 || target_pid == std::process::id() {
            return false;
        }
        let class = get_window_class_name(top);
        is_external_drop_fallback_class(&class)
    }
}

/// True when the top-level window class belongs to a GPUI application on
/// Windows (e.g. Pebrel, Zed, and peer GPUI apps, which all register
/// `Zed::Window`).
pub(crate) fn is_gpui_window_class(class: &str) -> bool {
    class.eq_ignore_ascii_case("Zed::Window")
}

pub(crate) fn is_gpui_window(hwnd: HWND) -> bool {
    is_gpui_window_class(&get_window_class_name(hwnd))
}

/// Best-effort synchronous foreground transfer (intended for the main STA
/// thread immediately after `DoDragDrop` returns, while the thread still owns
/// the `WM_LBUTTONUP` input event and before parking the Quick Overlay).
pub(crate) fn try_focus_hwnd_immediate(target_hwnd_raw: isize) -> bool {
    if target_hwnd_raw == 0 {
        return false;
    }
    let target = HWND(target_hwnd_raw as *mut _);
    if !is_external_drop_fallback_window(target) {
        return false;
    }
    try_bring_to_foreground(target)
}

/// True when `deliver_text_drop_fallback` should click at the drop coordinates
/// inside the target body before sending the paste chord, ensuring the exact
/// terminal split pane, GPUI pane/input (Pebrel, Zed), or multi-pane CLI/agent
/// host (Orca, VS Code, Cursor, GOAT, OpenCode, Codex) under the cursor owns
/// keyboard focus and foreground activation.
fn should_click_drop_point_for_fallback(hwnd: HWND) -> bool {
    is_terminal_or_agent_host_window(hwnd)
}

/// True when `hwnd` is a terminal emulator or coding-agent / IDE host where
/// `GiveFeedback` should replace OLE's 🚫 no-drop circle with a clean pointer
/// during text drags (while leaving image-only browser drop zones untouched).
pub(crate) fn is_terminal_or_agent_host_window(hwnd: HWND) -> bool {
    if !is_external_drop_fallback_window(hwnd) {
        return false;
    }
    let root = unsafe {
        let r = GetAncestor(hwnd, GA_ROOT);
        if r.0.is_null() { hwnd } else { r }
    };
    if is_terminal_window(root) || is_gpui_window(root) {
        return true;
    }
    if let Some(exe) = get_window_exe_name(root) {
        let lower = exe.to_lowercase();
        return matches!(
            lower.as_str(),
            "code.exe"
                | "code - insiders.exe"
                | "cursor.exe"
                | "windsurf.exe"
                | "zed.exe"
                | "pebrel.exe"
                | "orca.exe"
                | "warp.exe"
                | "hyper.exe"
                | "tabby.exe"
                | "rio.exe"
                | "ghostty.exe"
                | "opencode.exe"
                | "codex.exe"
        ) || lower.starts_with("goat");
    }
    false
}

/// True when `hwnd` should use Carbon's universal text drop-fallback after OLE
/// `DoDragDrop` returns `DROPEFFECT_NONE` or a phantom `DROPEFFECT_COPY`:
/// - All terminal emulators, GPUI windows (`Zed::Window`), & coding-agent / IDE hosts
/// - Non-browser Win32/desktop applications whose text controls lack an OLE drop target
/// Excludes standalone web browsers (Chrome, Edge, Firefox, Zen, Arc, Comet, Dia, etc.),
/// where every real `<input>`/`<textarea>`/`contenteditable` already accepts native OLE
/// `CF_UNICODETEXT` (`DROPEFFECT_COPY`) and `DROPEFFECT_NONE` means non-text / image-only area.
pub(crate) fn should_use_text_drop_fallback(hwnd: HWND) -> bool {
    if !is_external_drop_fallback_window(hwnd) {
        return false;
    }
    let root = unsafe {
        let r = GetAncestor(hwnd, GA_ROOT);
        if r.0.is_null() { hwnd } else { r }
    };
    if is_gpui_window(root) {
        return true;
    }
    if let Some(exe) = get_window_exe_name(root) {
        if is_known_web_browser_exe(&exe) {
            return false;
        }
    }
    true
}

/// Sends a single clean, spaced mouse left-click at `(dx, dy)` ONLY if that
/// screen point still hits `target` (or a child of `target`) strictly inside
/// its window body. Returns `true` when the click was sent.
fn click_point_inside_target(target: HWND, dx: i32, dy: i32, top_margin: i32) -> bool {
    let mut rect = RECT::default();
    let point_still_hits_target = unsafe {
        let hit = WindowFromPoint(POINT { x: dx, y: dy });
        if hit.0.is_null() {
            false
        } else {
            let root = GetAncestor(hit, GA_ROOT);
            hit == target || root == target
        }
    };
    if !point_still_hits_target {
        return false;
    }
    if unsafe { GetWindowRect(target, &mut rect) }.is_err()
        || dx <= rect.left + 8
        || dx >= rect.right - 8
        || dy <= rect.top + top_margin
        || dy >= rect.bottom - 12
    {
        return false;
    }
    unsafe {
        let _ = SetCursorPos(dx, dy);
    }
    thread::sleep(Duration::from_millis(10));
    unsafe {
        let down = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_LEFTDOWN,
                    ..Default::default()
                },
            },
        }];
        SendInput(&down, std::mem::size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(15));
    unsafe {
        let up = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_LEFTUP,
                    ..Default::default()
                },
            },
        }];
        SendInput(&up, std::mem::size_of::<INPUT>() as i32);
    }
    true
}

/// Brings an external drop target window to foreground asynchronously after a
/// native OLE drop (such as dropping an image or file onto GPUI apps like
/// Pebrel, Seek, or Zed, whose `IDropTarget::Drop` does not call
/// `SetForegroundWindow`). When Windows rejects `SetForegroundWindow` (leaving
/// Carbon's parked overlay owning focus), falls back to a genuine click at the
/// drop point for GPUI windows so subsequent typing/Backspace lands in the app.
pub(crate) fn focus_external_window_async(target_hwnd_raw: isize, drop_pt: Option<(i32, i32)>) {
    if target_hwnd_raw == 0 {
        return;
    }
    let target = HWND(target_hwnd_raw as *mut _);
    if !is_external_drop_fallback_window(target) {
        return;
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(35));
        let target = HWND(target_hwnd_raw as *mut _);
        if unsafe { !IsWindow(target).as_bool() } {
            return;
        }
        let target_owns_fg = || unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return false;
            }
            if fg == target || GetAncestor(fg, GA_ROOT) == target {
                return true;
            }
            let mut t_pid = 0u32;
            let mut f_pid = 0u32;
            GetWindowThreadProcessId(target, Some(&mut t_pid));
            GetWindowThreadProcessId(fg, Some(&mut f_pid));
            t_pid != 0 && t_pid == f_pid
        };
        if target_owns_fg() {
            return;
        }
        for _ in 0..3 {
            if try_bring_to_foreground(target) || target_owns_fg() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // Windows foreground lock rejected SetForegroundWindow (often after
        // parking the overlay); for GPUI windows, a clean click at the drop
        // point hands foreground focus to the app so typing never goes into
        // the hidden parked overlay.
        if !target_owns_fg() && is_gpui_window(target) {
            if let Some((dx, dy)) = drop_pt {
                let clicked = click_point_inside_target(target, dx, dy, 28);
                log_diag(&format!(
                    "[FOCUS_DROP] SetForegroundWindow rejected for GPUI 0x{:X}; click-to-activate at ({dx},{dy}) -> {clicked}",
                    target_hwnd_raw as usize
                ));
            }
        }
    });
}

/// Universal drop-fallback for text clips released over external apps whose
/// OLE `IDropTarget` rejects `CF_UNICODETEXT` (such as Windows Terminal,
/// PowerShell/cmd, Mintty, WezTerm, Alacritty, and coding-agent TUIs like
/// Claude Code, OpenCode, and Codex). Stages the clip text cleanly, brings the
/// drop target to foreground (clicking the dropped terminal viewport if needed
/// so multi-pane terminals focus the right pane), and sends the target's
/// native paste chord.
pub(crate) fn deliver_text_drop_fallback(
    item: ClipItem,
    target_hwnd_raw: isize,
    drop_pt: Option<(i32, i32)>,
    deselect_after: bool,
) {
    if target_hwnd_raw == 0 {
        return;
    }
    let target = HWND(target_hwnd_raw as *mut _);
    if !is_external_drop_fallback_window(target) {
        return;
    }
    let text = item
        .text_content
        .clone()
        .unwrap_or_else(|| item.title.clone());
    if text.is_empty() {
        return;
    }

    thread::spawn(move || {
        let target = HWND(target_hwnd_raw as *mut _);
        if unsafe { !IsWindow(target).as_bool() } {
            return;
        }
        // Stage text onto the clipboard and mark as our own paste (including
        // clipboard sequence number so Carbon's watcher skips OpenClipboard
        // entirely, avoiding contention with GPUI's zero-retry OpenClipboard).
        if let Err(e) = write_text_to_clipboard(&text) {
            log_diag(&format!("[DROP_FALLBACK] failed to stage text: {e}"));
            return;
        }
        crate::watcher::mark_paste(&item);

        // Give any dismissing Quick Overlay a brief beat to cloak/park cleanly
        // before activating the external target.
        thread::sleep(Duration::from_millis(45));

        let is_gpui = is_gpui_window(target);

        // Focus the drop target window cleanly.
        let mut confirmed = false;
        for _ in 0..4 {
            if try_bring_to_foreground(target) {
                confirmed = true;
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        // GPUI processes WM_ACTIVATE asynchronously via its foreground executor;
        // let activation settle before clicking the target pane when already active.
        thread::sleep(Duration::from_millis(if confirmed {
            if is_gpui { 90 } else { 60 }
        } else {
            15
        }));

        // Pages inside an app frame (T3 Code, Orca, VS Code, Cursor): put the caret in the box
        // that was meant, without pressing a button that happens to be under the pointer.
        let web = get_window_class_name(target).starts_with("Chrome_WidgetWin");
        if web { crate::aim::at(target, drop_pt, |x, y, top| click_point_inside_target(target, x, y, top)) }

        // For terminals, GPUI windows (Pebrel, Seek, Zed), and multi-pane CLI/agent
        // hosts (Orca, VS Code, Cursor, GOAT, OpenCode, Codex), click the exact
        // drop point strictly inside the body (away from title/tabs) when that
        // screen point still hits `target`. This both guarantees OS foreground
        // activation (even when SetForegroundWindow hit the foreground lock) and
        // focuses the exact pane/xterm/search input under the cursor.
        if !web && should_click_drop_point_for_fallback(target) {
            if let Some((dx, dy)) = drop_pt {
                // Compact GPUI apps like Seek place their search field near the
                // top of the client area; use a 28px caption margin for GPUI.
                let top_margin = if is_gpui { 28 } else { 48 };
                if click_point_inside_target(target, dx, dy, top_margin) {
                    // GPUI needs a full frame after MouseDown (and async
                    // WM_ACTIVATE if the click itself activated the window) for
                    // FocusHandle and KEY_CONTEXT to become active for Ctrl+V.
                    let settle_ms = if is_gpui {
                        if confirmed { 110 } else { 145 }
                    } else if confirmed {
                        80
                    } else {
                        95
                    };
                    thread::sleep(Duration::from_millis(settle_ms));
                }
            }
        }

        let fg = unsafe { GetForegroundWindow() };
        let fg_root = unsafe { GetAncestor(fg, GA_ROOT) };
        let mut target_pid = 0u32;
        let mut fg_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(target, Some(&mut target_pid));
            if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            }
        }
        let owns_fg = fg == target || fg_root == target || (target_pid != 0 && fg_pid == target_pid);
        if !confirmed && !owns_fg {
            log_diag(&format!(
                "[DROP_FALLBACK] aborted: target 0x{:X} did not take foreground",
                target_hwnd_raw as usize
            ));
            return;
        }

        let chord = drop_fallback_paste_chord_for_hwnd(target);
        log_diag(&format!(
            "[DROP_FALLBACK] delivering {} chars to 0x{:X} ({}) via {:?}",
            text.len(),
            target_hwnd_raw as usize,
            get_window_class_name(target),
            chord
        ));
        inject_paste_chord(chord);

        if deselect_after && !is_terminal_window(target) {
            let (is_web, _) = is_web_deselect_target(target);
            if is_web {
                thread::sleep(Duration::from_millis(120));
                if unsafe {
                    let cur_fg = GetForegroundWindow();
                    cur_fg == target || GetAncestor(cur_fg, GA_ROOT) == target
                } {
                    inject_right_arrow();
                }
            }
        }
    });
}

/// Window class name (empty when unreadable).
pub(crate) fn get_window_class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut buf);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())])
    }
}


/// Sends `count` Left-arrow presses (batched into a single SendInput call).
/// Used to move the caret back over a snippet's suffix for `{cursor}`.
fn inject_left_arrows(count: usize) {
    unsafe {
        let scan_left = MapVirtualKeyW(VK_LEFT.0 as u32, MAPVK_VK_TO_VSC) as u16;
        let mut events: Vec<INPUT> = Vec::with_capacity(count * 2);
        for _ in 0..count {
            events.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LEFT,
                        wScan: scan_left,
                        dwFlags: KEYEVENTF_EXTENDEDKEY,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            events.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LEFT,
                        wScan: scan_left,
                        dwFlags: KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        SendInput(&events, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;
    use PasteTransform as P;
    #[test]
    fn a_clip_arrives_as_the_app_can_use_it() {
        let dir = std::env::temp_dir().join(format!("carbon fit {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.png"); std::fs::write(&file, b"x").unwrap();
        let words = build_text_clip_item("hello");
        let mut picture = words.clone(); (picture.content_type, picture.text_content, picture.image_path) = ("image".into(), None, Some(file.display().to_string()));
        let mut rich = words.clone(); (rich.content_type, rich.html_content) = ("rich_text".into(), Some("<b>hello</b>".into()));
        let none = Default::default();
        let auto = |c: &ClipItem, exe: &str, class: &str| fitting(c, exe, class, true, &none);
        assert_eq!(auto(&picture, "WindowsTerminal.exe", ""), P::Path);
        assert_eq!(auto(&picture, "python.exe", "ConsoleWindowClass"), P::Path);
        for exe in ["slack.exe", "chrome.exe", "WINWORD.EXE", "Obsidian.exe", "code.exe"] { assert_eq!(auto(&picture, exe, "Chrome_WidgetWin_1"), P::Original, "{exe}") }
        assert_eq!((auto(&words, "WindowsTerminal.exe", ""), auto(&rich, "Obsidian.exe", ""), auto(&rich, "WINWORD.EXE", "")), (P::Original, P::Markdown, P::Original));
        assert_eq!(fitting(&picture, "WindowsTerminal.exe", "", false, &none), P::Original, "switched off");
        let mine: std::collections::BTreeMap<String, String> = [("windowsterminal.exe", "original"), ("slack.exe", "plain"), ("code.exe", "path")].map(|(a, b)| (a.into(), b.into())).into();
        let own = |c: &ClipItem, exe: &str| fitting(c, exe, "", false, &mine);
        assert_eq!((own(&picture, "WindowsTerminal.exe"), own(&rich, "Slack.exe"), own(&picture, "slack.exe"), own(&picture, "Code.exe"), own(&words, "Code.exe")), (P::Original, P::PlainText, P::Original, P::Path, P::Original));
        // A path with a space can go straight into a command, and nothing of the picture comes along.
        let sent = transformed_item(&picture, P::Path).unwrap();
        assert_eq!((sent.text_content.unwrap(), sent.image_path, sent.content_type.as_str()), (format!("\"{}\"", file.display()), None, "text"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(auto(&picture, "WindowsTerminal.exe", ""), P::Original, "no path to a file that is gone");
        assert!(transformed_item(&picture, P::Path).is_err());
    }
    #[test]
    fn a_table_suits_the_app() {
        let cells = vec![vec!["A".to_string(), "B".into()], vec!["01".into(), "x\ty".into()]];
        let none = Default::default();
        let sheet = table_item(&cells, "EXCEL.EXE", "XLMAIN", true, &none);
        assert!(sheet.html_content.as_deref().is_some_and(|h| h.contains("<td") && h.contains("mso-number-format")) && sheet.text_content.as_deref() == Some("A\tB\r\n01\t\"x\ty\""), "{sheet:?}");
        for exe in ["Obsidian.exe", "Code.exe", "WindowsTerminal.exe"] { let x = table_item(&cells, exe, "", true, &none); assert!(x.html_content.is_none() && x.text_content.unwrap().starts_with("| A "), "{exe}") }
        assert!(table_item(&cells, "Obsidian.exe", "", false, &none).html_content.is_some(), "fitting is off");
        let mine = [("excel.exe", "markdown"), ("code.exe", "plain")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        assert!(table_item(&cells, "EXCEL.EXE", "", true, &mine).text_content.unwrap().starts_with("| A ") && table_item(&cells, "code.exe", "", true, &mine).text_content.unwrap().starts_with("A\tB"));
    }
}
