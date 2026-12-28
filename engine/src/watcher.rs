use crate::db::{ClipItem, DbState};
use crate::settings::SettingsState;
use crate::titles::format_clean_title;
use image::{ImageBuffer, Rgba};
use regex::Regex;
// Classification runs for every capture and during history repair. Compile
// fixed expressions once instead of stalling captures on regex compilation.
macro_rules! cached_regex {
    ($pattern:literal) => {{
        static VALUE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        VALUE.get_or_init(|| Regex::new($pattern).expect("valid built-in capture pattern"))
    }};
}

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use crate::{Bus, Event};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::ProcessStatus::K32GetModuleFileNameExW;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::Shell::DragQueryFileW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId,
    RegisterClassExW, MSG, WM_CLIPBOARDUPDATE, WM_DESTROY, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

#[derive(serde::Serialize, Clone, Debug)]
pub struct PauseStatus {
    pub paused: bool,
    pub resume_at_ms: Option<u64>,
}

pub struct ClipboardWatcher {
    pub paused: Arc<AtomicBool>,
    pub pause_until_ms: Arc<AtomicU64>,
    pub pause_gen: Arc<AtomicU64>,
}

/// The clip the last copy went to, for ClipMerge. `old`: it was in the history before, so words copied
/// after it make a new clip with it instead of changing the one that is there.
#[derive(Clone)]
struct Last { id: String, at: u64, kind: String, old: bool }
static LAST_CAPTURED_CLIP: Mutex<Option<Last>> = Mutex::new(None);
/// Whatever is copied next is a clip of its own.
pub fn end_merge() { *LAST_CAPTURED_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = None }
static RETRY_STATE: Mutex<(u64, u32)> = Mutex::new((0, 0));
/// (content hash, last-processed timestamp) of the most recent capture. Used to
/// collapse the burst of identical WM_CLIPBOARDUPDATE notifications that a single
/// clipboard write generates (each SetClipboardData can bump the sequence number),
/// so one external copy is captured exactly once. A genuinely later re-copy of the
/// same text falls outside the burst window and is processed normally.
static LAST_PROCESSED_HASH: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// Identical clipboard notifications closer together than this are treated as one
/// logical copy (the burst from a single clipboard write can span a second when a
/// lazy clipboard owner supplies formats over time). A genuine human re-copy of the
/// same text is always far slower, so it still reaches ClipMerge / fresh-copy.
const CLIP_BURST_MS: u64 = 1000;

/// Kinds of clip that quick copies in a row can add to: everything that is words.
fn merges(kind: &str) -> bool { matches!(kind, "text" | "code" | "link" | "rich_text" | "email" | "color") }

/// Pure predicate: should an identical-content notification arriving at `now`
/// (last identical one handled at `last_ts`) be suppressed as the same logical
/// clipboard write? True when it falls within `window_ms`.
fn should_suppress_burst(now: u64, last_ts: u64, window_ms: u64) -> bool {
    now.saturating_sub(last_ts) <= window_ms
}

pub fn strip_url_tracking_parameters(input: &str) -> String {
    let trimmed = input.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return input.to_string();
    }
    if let Ok(mut url) = url::Url::parse(trimmed) {
        let tracking_keys: std::collections::HashSet<&str> = [
            "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "utm_id",
            "fbclid", "gclid", "gclsrc", "dclid", "msclkid", "zanpid", "mc_cid", "mc_eid",
            "igshid", "si", "ref_src", "ref_url", "_ga", "_gl", "yclid", "_hsenc", "_hsmi"
        ].into_iter().collect();

        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(k, _)| !tracking_keys.contains(k.as_ref()))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        if pairs.is_empty() {
            url.set_query(None);
        } else {
            let mut new_query = String::new();
            for (i, (k, v)) in pairs.iter().enumerate() {
                if i > 0 {
                    new_query.push('&');
                }
                new_query.push_str(k);
                if !v.is_empty() {
                    new_query.push('=');
                    new_query.push_str(v);
                }
            }
            url.set_query(Some(&new_query));
        }
        return url.to_string();
    }
    input.to_string()
}

/// Content snapshot of the most recent paste performed by Carbon itself.
/// Used to suppress re-capturing our own clipboard writes (content-equality
/// based, so it also covers re-encoded images and plain-text pastes).
pub struct PasteRecord {
    ts_ms: u64,
    content_type: String,
    text_content: Option<String>,
    file_paths: Option<String>,
    image_width: Option<u32>,
    image_height: Option<u32>,
}

static LAST_PASTE: Mutex<Option<PasteRecord>> = Mutex::new(None);
/// (clipboard sequence number, timestamp ms) recorded right after Carbon writes
/// to the clipboard for a paste / drop-fallback. Lets the watcher skip its own
/// `WM_CLIPBOARDUPDATE` WITHOUT ever calling `OpenClipboard()` — critical for
/// GPUI targets (Pebrel, Zed) whose `OpenClipboard(None)` has zero retries.
static LAST_PASTE_SEQ: Mutex<Option<(u32, u64)>> = Mutex::new(None);

pub fn mark_paste(item: &ClipItem) {
    let ts = now_ms();
    let seq = unsafe { GetClipboardSequenceNumber() };
    let rec = PasteRecord {
        ts_ms: ts,
        content_type: item.content_type.clone(),
        text_content: item.text_content.clone(),
        file_paths: item.file_paths.clone(),
        image_width: item.image_width,
        image_height: item.image_height,
    };
    if let Ok(mut guard) = LAST_PASTE.lock() {
        *guard = Some(rec);
    }
    if seq != 0 {
        if let Ok(mut guard) = LAST_PASTE_SEQ.lock() {
            *guard = Some((seq, ts));
        }
    }
}

fn is_own_paste_sequence_at(recorded: Option<(u32, u64)>, seq: u32, now: u64) -> bool {
    let Some((rec_seq, ts_ms)) = recorded else {
        return false;
    };
    seq != 0 && rec_seq == seq && now.saturating_sub(ts_ms) <= 2500
}

fn is_own_paste_sequence(seq: u32) -> bool {
    let recorded = LAST_PASTE_SEQ.lock().ok().and_then(|g| *g);
    is_own_paste_sequence_at(recorded, seq, now_ms())
}

/// True when `item` (just read from the clipboard) matches what Carbon itself
/// pasted within the last few seconds — such writes must not be re-captured.
fn is_own_paste(item: &ClipItem) -> bool {
    let guard = LAST_PASTE.lock().unwrap();
    let Some(rec) = guard.as_ref() else { return false };
    if now_ms().saturating_sub(rec.ts_ms) > 2500 {
        return false;
    }
    match item.content_type.as_str() {
        "image" => {
            rec.content_type == "image"
                && item.image_width == rec.image_width
                && item.image_height == rec.image_height
        }
        "file" => {
            item.file_paths.is_some()
                && item.file_paths.as_deref() == rec.file_paths.as_deref()
        }
        _ => {
            let t = item.text_content.as_deref().unwrap_or("");
            let rt = rec.text_content.as_deref().unwrap_or("");
            !t.is_empty() && t == rt
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl ClipboardWatcher {
    pub fn start(
        app_handle: Bus,
        db_state: Arc<DbState>,
        settings_state: Arc<SettingsState>,
        media_dir: PathBuf,
    ) -> Arc<Self> {
        let paused = Arc::new(AtomicBool::new(false));
        let pause_until_ms = Arc::new(AtomicU64::new(0));
        let pause_gen = Arc::new(AtomicU64::new(0));
        let watcher = Arc::new(ClipboardWatcher {
            paused: paused.clone(),
            pause_until_ms: pause_until_ms.clone(),
            pause_gen: pause_gen.clone(),
        });

        crate::page::start(db_state.clone(), app_handle.clone());
        let watcher_clone = watcher.clone();

        thread::spawn(move || {
            unsafe {
                let instance = GetModuleHandleW(None).unwrap_or_default();
                let class_name: Vec<u16> = "CarbonClipboardWatcherClass\0".encode_utf16().collect();

                let wnd_class = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: instance.into(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };

                RegisterClassExW(&wnd_class);

                if let Ok(hwnd) = CreateWindowExW(
                    Default::default(),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR("CarbonClipboardWatcherWindow\0".encode_utf16().collect::<Vec<u16>>().as_ptr()),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    0,
                    0,
                    HWND::default(),
                    None,
                    instance,
                    None,
                ) {
                    if !hwnd.0.is_null() {
                        AddClipboardFormatListener(hwnd).ok();

                        let mut last_seq = 0u32;
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                            if msg.message == WM_CLIPBOARDUPDATE {
                                if !watcher_clone.is_paused() {
                                    let seq = GetClipboardSequenceNumber();
                                    if seq != last_seq {
                                        last_seq = seq;
                                        if is_own_paste_sequence(seq) {
                                            continue;
                                        }
                                        let captured = process_clipboard_change(
                                            &app_handle,
                                            &db_state,
                                            &settings_state,
                                            &media_dir,
                                        );
                                        if !captured {
                                            schedule_deferred_retry(
                                                &app_handle,
                                                &db_state,
                                                &settings_state,
                                                &media_dir,
                                            );
                                        }
                                    }
                                }
                            }
                            DispatchMessageW(&msg);
                        }

                        RemoveClipboardFormatListener(hwnd).ok();
                    }
                }
            }
        });

        watcher
    }

    pub fn is_paused(&self) -> bool {
        if !self.paused.load(Ordering::SeqCst) {
            return false;
        }
        let until = self.pause_until_ms.load(Ordering::SeqCst);
        if until > 0 && now_ms() >= until {
            self.paused.store(false, Ordering::SeqCst);
            self.pause_until_ms.store(0, Ordering::SeqCst);
            return false;
        }
        true
    }

    pub fn status(&self) -> PauseStatus {
        let paused = self.is_paused();
        let until = if paused {
            let v = self.pause_until_ms.load(Ordering::SeqCst);
            if v > 0 { Some(v) } else { None }
        } else {
            None
        };
        PauseStatus {
            paused,
            resume_at_ms: until,
        }
    }

    pub fn resume(&self) {
        self.pause_gen.fetch_add(1, Ordering::SeqCst);
        self.pause_until_ms.store(0, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn pause_for_minutes<F>(&self, minutes: Option<u64>, on_auto_resume: F) -> PauseStatus
    where
        F: FnOnce() + Send + 'static,
    {
        let generation = self.pause_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.paused.store(true, Ordering::SeqCst);
        match minutes {
            Some(mins) if mins > 0 => {
                let dur_ms = mins.saturating_mul(60_000);
                let until = now_ms().saturating_add(dur_ms);
                self.pause_until_ms.store(until, Ordering::SeqCst);
                let paused_ref = self.paused.clone();
                let until_ref = self.pause_until_ms.clone();
                let gen_ref = self.pause_gen.clone();
                thread::spawn(move || {
                    thread::sleep(std::time::Duration::from_millis(dur_ms));
                    if gen_ref.load(Ordering::SeqCst) == generation {
                        paused_ref.store(false, Ordering::SeqCst);
                        until_ref.store(0, Ordering::SeqCst);
                        on_auto_resume();
                    }
                });
            }
            _ => {
                self.pause_until_ms.store(0, Ordering::SeqCst);
            }
        }
        self.status()
    }

    pub fn toggle_pause(&self) -> bool {
        if self.is_paused() {
            self.resume();
            false
        } else {
            self.pause_gen.fetch_add(1, Ordering::SeqCst);
            self.pause_until_ms.store(0, Ordering::SeqCst);
            self.paused.store(true, Ordering::SeqCst);
            true
        }
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_DESTROY => {
                RemoveClipboardFormatListener(hwnd).ok();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// If a clipboard change couldn't be read (transient lock, slow owner, delayed
/// rendering), retry a few times in the background instead of silently losing
/// the capture.
fn schedule_deferred_retry(
    app_handle: &Bus,
    db_state: &Arc<DbState>,
    settings_state: &Arc<SettingsState>,
    media_dir: &PathBuf,
) {
    let now = now_ms();
    let mut state = RETRY_STATE.lock().unwrap();
    if now.saturating_sub(state.0) > 3000 {
        state.1 = 0;
    }
    if state.1 >= 3 {
        return;
    }
    state.1 += 1;
    state.0 = now;
    drop(state);

    let app = app_handle.clone();
    let db = db_state.clone();
    let settings = settings_state.clone();
    let media = media_dir.clone();
    thread::spawn(move || {
        thread::sleep(std::time::Duration::from_millis(300));
        let _ = process_clipboard_change(&app, &db, &settings, &media);
    });
}

/// Checks standard Windows clipboard privacy formats set by password managers,
/// incognito browsers, and secure credential fields. Must be called while the
/// clipboard is open.
unsafe fn is_clipboard_excluded_by_privacy_formats() -> bool {
    fn reg_fmt(name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
    }

    static EXCLUDE_MONITOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    static VIEWER_IGNORE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    static CAN_INCLUDE_HISTORY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

    let exclude_fmt = *EXCLUDE_MONITOR
        .get_or_init(|| reg_fmt("ExcludeClipboardContentFromMonitorProcessing"));
    if exclude_fmt != 0 && IsClipboardFormatAvailable(exclude_fmt).is_ok() {
        return true;
    }

    let ignore_fmt = *VIEWER_IGNORE.get_or_init(|| reg_fmt("Clipboard Viewer Ignore"));
    if ignore_fmt != 0 && IsClipboardFormatAvailable(ignore_fmt).is_ok() {
        return true;
    }

    let history_fmt = *CAN_INCLUDE_HISTORY
        .get_or_init(|| reg_fmt("CanIncludeInClipboardHistory"));
    if history_fmt != 0 && IsClipboardFormatAvailable(history_fmt).is_ok() {
        if let Ok(handle) = GetClipboardData(history_fmt) {
            let hglobal = HGLOBAL(handle.0 as *mut _);
            let ptr = GlobalLock(hglobal);
            if !ptr.is_null() {
                let size = GlobalSize(hglobal);
                let allowed = if size >= 4 {
                    *(ptr as *const u32) != 0
                } else if size >= 1 {
                    *(ptr as *const u8) != 0
                } else {
                    false
                };
                GlobalUnlock(hglobal).ok();
                if !allowed {
                    return true;
                }
            }
        }
    }

    false
}

const MAX_IMAGE_FILE_PIXELS: u64 = 40_000_000;

pub(crate) fn is_image_file_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
            )
        })
        .unwrap_or(false)
}

fn is_file_manager_app(source_app: Option<&str>) -> bool {
    match source_app {
        Some(app) => {
            let lower = app.to_ascii_lowercase();
            matches!(
                lower.as_str(),
                "explorer.exe"
                    | "files.exe"
                    | "totalcmd.exe"
                    | "totalcmd64.exe"
                    | "dopus.exe"
                    | "onecommander.exe"
                    | "q-dir.exe"
            )
        }
        None => false,
    }
}

/// Decides whether a `CF_HDROP` clipboard payload should be captured as a real
/// `image` clip instead of a plain `file` reference.
///
/// Screenshot tools and chat/capture apps (like Glint, ShareX, Snipping Tool,
/// Discord, GOAT, etc.) often place a single `.png` attachment path in
/// `CF_HDROP` (with or without a companion `CF_DIB`/`CF_DIBV5`). When the user
/// copies a single image file from a non-file-manager app — or when the
/// clipboard also provides `CF_DIB`/`CF_DIBV5`, or the path is inside an app's
/// attachments/screenshots/temp folder — Carbon captures it as a full `image`
/// clip (thumbnail, preview, zoom, OCR, QR) while keeping Explorer file copies,
/// multi-file selections, and non-image files as `file` entries.
fn should_capture_hdrop_as_image(
    paths: &[String],
    has_dib: bool,
    source_app: Option<&str>,
) -> bool {
    if paths.len() != 1 {
        return false;
    }
    let path = Path::new(&paths[0]);
    if !is_image_file_ext(path) {
        return false;
    }
    if has_dib {
        return true;
    }
    if source_app.is_some() && !is_file_manager_app(source_app) {
        return true;
    }
    let path_lower = paths[0].to_ascii_lowercase();
    path_lower.contains("\\attachments\\")
        || path_lower.contains("\\temp\\")
        || path_lower.contains("\\screenshots\\")
        || path_lower.contains("com.glint.app")
}

fn build_file_clip_item(
    paths: Vec<String>,
    total_size: u64,
    is_video: bool,
    source_app: Option<String>,
) -> ClipItem {
    let title = if paths.len() == 1 {
        PathBuf::from(&paths[0])
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| paths[0].clone())
    } else {
        format!("{} files", paths.len())
    };
    let file_paths_json = serde_json::to_string(&paths).unwrap_or_default();
    let id = uuid_v4();
    ClipItem {
        id,
        content_type: "file".to_string(),
        title,
        text_content: Some(paths.join("\n")),
        rtf_content: None,
        html_content: None,
        image_path: None,
        image_width: None,
        image_height: None,
        file_paths: Some(file_paths_json),
        is_video,
        file_size: total_size,
        is_pinned: false,
        source_app,
        created_at: String::new(),
        updated_at: String::new(),
        qr_content: None,
        is_sensitive: false,
        expires_at: None,
        ocr_text: None,
        name: None,
    }
}

pub(crate) fn capture_image_from_file(
    source_path: &Path,
    media_dir: &Path,
    image_size_limit_mb: u32,
    source_app: Option<String>,
    scan_qr: bool,
) -> Option<ClipItem> {
    let meta = fs::metadata(source_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let max_bytes = (image_size_limit_mb as u64) * 1024 * 1024;
    if image_size_limit_mb > 0 && meta.len() > max_bytes {
        return None;
    }

    let reader = image::ImageReader::open(source_path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_IMAGE_FILE_PIXELS {
        return None;
    }

    fs::create_dir_all(media_dir).ok();
    let id = uuid_v4();
    let img_filename = format!("img_{}.png", id);
    let img_full_path = media_dir.join(&img_filename);

    let qr_content = if format == image::ImageFormat::Png {
        // Fast lossless file copy: avoids slow PNG re-encoding (especially in dev/debug builds).
        fs::copy(source_path, &img_full_path).ok()?;
        if scan_qr {
            image::open(source_path)
                .ok()
                .and_then(|img| decode_qr_content(&img.to_rgba8()))
        } else {
            None
        }
    } else {
        let img_buf = image::open(source_path).ok()?.to_rgba8();
        img_buf.save(&img_full_path).ok()?;
        if scan_qr {
            decode_qr_content(&img_buf)
        } else {
            None
        }
    };

    let file_size = fs::metadata(&img_full_path)
        .map(|m| m.len())
        .unwrap_or_else(|_| meta.len());

    Some(ClipItem {
        id,
        content_type: "image".to_string(),
        title: "Image".to_string(),
        text_content: None,
        rtf_content: None,
        html_content: None,
        image_path: Some(img_full_path.to_string_lossy().to_string()),
        image_width: Some(width),
        image_height: Some(height),
        // Where it came from, so it can be shown there and not only in Carbon's own folder.
        file_paths: serde_json::to_string(&[source_path.to_string_lossy()]).ok(),
        is_video: false,
        file_size,
        is_pinned: false,
        source_app,
        created_at: String::new(),
        updated_at: String::new(),
        qr_content,
        is_sensitive: false,
        expires_at: None,
        ocr_text: None,
        name: None,
    })
}

fn process_clipboard_change(
    app_handle: &Bus,
    db_state: &DbState,
    settings_state: &SettingsState,
    media_dir: &PathBuf,
) -> bool {
    // Tests on a hidden desktop share the clipboard with the person at the computer: what they copy is none of a test's business.
    if cfg!(debug_assertions) && std::env::var_os("CARBON_QUIET").is_some() { return true }
    let settings = settings_state.get();

    // 1. Get foreground window process name
    let (source_app, source_window) = get_foreground_app().map_or((None, 0), |(a, h)| (Some(a), h));
    if let Some(ref app_name) = source_app {
        let app_lower = app_name.to_lowercase();
        for ignored in &settings.ignore_apps {
            let trimmed = ignored.trim();
            if !trimmed.is_empty() && app_lower.contains(&trimmed.to_lowercase()) {
                return true; // Intentionally skipped (do not schedule deferred retries)
            }
        }
    }

    unsafe {
        let mut opened = false;
        for _ in 0..25 {
            if OpenClipboard(HWND::default()).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }

        if !opened {
            return false;
        }

        // Respect Windows clipboard privacy formats (password managers, incognito, etc.)
        if is_clipboard_excluded_by_privacy_formats() {
            CloseClipboard().ok();
            return true;
        }

        let html_format = RegisterClipboardFormatW(
            PCWSTR("HTML Format\0".encode_utf16().collect::<Vec<u16>>().as_ptr()),
        );
        let rtf_format = RegisterClipboardFormatW(
            PCWSTR("Rich Text Format\0".encode_utf16().collect::<Vec<u16>>().as_ptr()),
        );

        let mut item: Option<ClipItem> = None;
        let mut hdrop_image_fallback: Option<(Vec<String>, u64, bool)> = None;
        let has_hdrop = IsClipboardFormatAvailable(CF_HDROP).is_ok();
        let has_dib = IsClipboardFormatAvailable(CF_DIB).is_ok()
            || IsClipboardFormatAvailable(CF_DIBV5).is_ok();

        // A. CF_HDROP Files (and single-image screenshot/attachment drops like Glint)
        let mut defer_to_image = false;
        if has_hdrop {
            if let Ok(handle) = GetClipboardData(CF_HDROP) {
                let hdrop = windows::Win32::UI::Shell::HDROP(handle.0 as *mut _);
                let file_count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
                let mut paths = Vec::new();
                let mut total_size = 0u64;
                let mut is_video = false;

                for i in 0..file_count {
                    let len = DragQueryFileW(hdrop, i, None);
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        DragQueryFileW(hdrop, i, Some(&mut buf));
                        let path_str = String::from_utf16_lossy(&buf[..len as usize]);
                        let path = PathBuf::from(&path_str);
                        if let Ok(meta) = fs::metadata(&path) {
                            total_size += meta.len();
                        }

                        if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                            let ext_lower = ext.to_lowercase();
                            if matches!(
                                ext_lower.as_str(),
                                "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "flv"
                            ) {
                                is_video = true;
                            }
                        }

                        paths.push(path_str);
                    }
                }

                if !paths.is_empty() {
                    if should_capture_hdrop_as_image(&paths, has_dib, source_app.as_deref()) {
                        defer_to_image = true;
                        hdrop_image_fallback = Some((paths, total_size, is_video));
                    } else {
                        item = Some(build_file_clip_item(
                            paths,
                            total_size,
                            is_video,
                            source_app.clone(),
                        ));
                    }
                }
            }
        }
        // B. Image CF_DIB or CF_DIBV5 (also runs when CF_HDROP was a screenshot/image attachment)
        if item.is_none() && (!has_hdrop || defer_to_image) && has_dib {
            let format = if IsClipboardFormatAvailable(CF_DIBV5).is_ok() {
                CF_DIBV5
            } else {
                CF_DIB
            };

            if let Ok(handle) = GetClipboardData(format) {
                let hglobal = HGLOBAL(handle.0 as *mut _);
                let ptr = GlobalLock(hglobal);
                if !ptr.is_null() {
                    let size = GlobalSize(hglobal);
                    let max_bytes = (settings.image_size_limit_mb as u64) * 1024 * 1024;

                    if (settings.image_size_limit_mb == 0 || (size as u64) <= max_bytes)
                        && size > std::mem::size_of::<BITMAPINFOHEADER>()
                    {
                        let header_ptr = ptr as *const BITMAPINFOHEADER;
                        let header = *header_ptr;

                        let width = header.biWidth.abs() as u32;
                        let height = header.biHeight.abs() as u32;

                        if width > 0 && height > 0 {
                            let data_slice =
                                std::slice::from_raw_parts(ptr as *const u8, size as usize);
                            if let Some(img_buf) = parse_dib_to_image(data_slice, width, height) {
                                fs::create_dir_all(media_dir).ok();
                                let id = uuid_v4();
                                let img_filename = format!("img_{}.png", id);
                                let img_full_path = media_dir.join(&img_filename);

                                if img_buf.save(&img_full_path).is_ok() {
                                    let file_size = fs::metadata(&img_full_path)
                                        .map(|m| m.len())
                                        .unwrap_or(size as u64);

                                    let title = "Image".to_string();
                                    let qr_content = decode_qr_content(&img_buf);

                                    item = Some(ClipItem {
                                        id,
                                        content_type: "image".to_string(),
                                        title,
                                        text_content: None,
                                        rtf_content: None,
                                        html_content: None,
                                        image_path: Some(img_full_path.to_string_lossy().to_string()),
                                        image_width: Some(width),
                                        image_height: Some(height),
                                        file_paths: None,
                                        is_video: false,
                                        file_size,
                                        is_pinned: false,
                                        source_app: source_app.clone(),
                                        created_at: String::new(),
                                        updated_at: String::new(),
                                        qr_content,
                                        is_sensitive: false,
                                        expires_at: None,
                                        ocr_text: None,
                                        name: None,
                                    });
                                }
                            }
                        }
                    }
                    GlobalUnlock(hglobal).ok();
                }
            }
        }
        // C. CF_UNICODETEXT Text / Link / Email / Color / Code / RichText
        if item.is_none()
            && !has_hdrop
            && !has_dib
            && IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok()
        {
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT) {
                let hglobal = HGLOBAL(handle.0 as *mut _);
                let ptr = GlobalLock(hglobal);
                if !ptr.is_null() {
                    let len = (0..).take_while(|&i| *(ptr as *const u16).add(i) != 0).count();
                    let slice = std::slice::from_raw_parts(ptr as *const u16, len);
                    let mut text = String::from_utf16_lossy(slice);
                    GlobalUnlock(hglobal).ok();

                    if !text.trim().is_empty() {
                        // 1. Capture-time URL tracking parameter stripping
                        if settings.strip_tracking_params {
                            text = strip_url_tracking_parameters(&text);
                        }

                        // 2. User-defined find/replace capture rules
                        for rule in &settings.capture_rules {
                            if rule.enabled && !rule.pattern.is_empty() {
                                if rule.is_regex {
                                    if let Ok(re) = Regex::new(&rule.pattern) {
                                        text = re.replace_all(&text, &rule.replacement).to_string();
                                    }
                                } else {
                                    text = text.replace(&rule.pattern, &rule.replacement);
                                }
                            }
                        }

                        let mut html_content: Option<String> = None;
                        let mut rtf_content: Option<String> = None;
                        let mut html_fallback_image: Option<(String, u32, u32)> = None;

                        if html_format != 0 && IsClipboardFormatAvailable(html_format).is_ok() {
                            if let Ok(h_handle) = GetClipboardData(html_format) {
                                let h_hglobal = HGLOBAL(h_handle.0 as *mut _);
                                let h_ptr = GlobalLock(h_hglobal);
                                if !h_ptr.is_null() {
                                    let h_size = GlobalSize(h_hglobal);
                                    let h_slice =
                                        std::slice::from_raw_parts(h_ptr as *const u8, h_size);
                                    let real_len = h_slice.iter().position(|&b| b == 0).unwrap_or(h_size);
                                    let raw_html = String::from_utf8_lossy(&h_slice[..real_len]).to_string();
                                    if !raw_html.trim().is_empty() {
                                        // Make relative image URLs absolute using SourceURL from the CF_HTML header
                                        // so they render correctly in the preview (file:// context). Blob: URLs are left as-is
                                        // but will be handled gracefully in the frontend sanitizer.
                                        let fixed_html = absolutize_html_image_urls(&raw_html);
                                        html_content = Some(fixed_html);
                                    }
                                    GlobalUnlock(h_hglobal).ok();
                                }
                            }
                        }

                        // If the HTML contains an <img> (often blob: or auth-gated https:),
                        // try to capture the DIB rendering of the selection as a
                        // fallback so the preview can show pixels even when the
                        // original src is not resolvable in file://. This is why
                        // rec215.examly.io's 5 images were "not available" while
                        // Edge/Bing News (public https:) rendered.
                        if let Some(ref html) = html_content {
                            if html.to_lowercase().contains("<img") {
                                if IsClipboardFormatAvailable(CF_DIB).is_ok() || IsClipboardFormatAvailable(CF_DIBV5).is_ok() {
                                    let dib_format = if IsClipboardFormatAvailable(CF_DIBV5).is_ok() { CF_DIBV5 } else { CF_DIB };
                                    if let Ok(handle) = GetClipboardData(dib_format) {
                                        let hglobal = HGLOBAL(handle.0 as *mut _);
                                        let ptr = GlobalLock(hglobal);
                                        if !ptr.is_null() {
                                            let size = GlobalSize(hglobal);
                                            if size > std::mem::size_of::<BITMAPINFOHEADER>() {
                                                let header_ptr = ptr as *const BITMAPINFOHEADER;
                                                let header = *header_ptr;
                                                let width = header.biWidth.abs() as u32;
                                                let height = header.biHeight.abs() as u32;
                                                if width > 0 && height > 0 {
                                                    let data_slice = std::slice::from_raw_parts(ptr as *const u8, size as usize);
                                                    if let Some(img_buf) = parse_dib_to_image(data_slice, width, height) {
                                                        let _ = std::fs::create_dir_all(media_dir);
                                                        let img_id = uuid_v4();
                                                        let img_filename = format!("html_img_{}.png", img_id);
                                                        let img_full_path = media_dir.join(&img_filename);
                                                        if img_buf.save(&img_full_path).is_ok() {
                                                            html_fallback_image = Some((
                                                                img_full_path.to_string_lossy().to_string(),
                                                                width,
                                                                height,
                                                            ));
                                                            crate::paste::log_diag(&format!("[HTML_IMG_FALLBACK] Captured DIB for HTML <img>, saved to {:?} ({}x{})", img_full_path, width, height));
                                                        }
                                                    }
                                                }
                                            }
                                            GlobalUnlock(hglobal).ok();
                                        }
                                    }
                                }
                            }
                        }

                        if rtf_format != 0 && IsClipboardFormatAvailable(rtf_format).is_ok() {
                            if let Ok(r_handle) = GetClipboardData(rtf_format) {
                                let r_hglobal = HGLOBAL(r_handle.0 as *mut _);
                                let r_ptr = GlobalLock(r_hglobal);
                                if !r_ptr.is_null() {
                                    let r_size = GlobalSize(r_hglobal);
                                    let r_slice =
                                        std::slice::from_raw_parts(r_ptr as *const u8, r_size);
                                    let real_len = r_slice.iter().position(|&b| b == 0).unwrap_or(r_size);
                                    let raw_rtf = String::from_utf8_lossy(&r_slice[..real_len]).to_string();
                                    if !raw_rtf.trim().is_empty() {
                                        rtf_content = Some(raw_rtf);
                                    }
                                    GlobalUnlock(r_hglobal).ok();
                                }
                            }
                        }

                        let content_type = classify_text_content(
                            &text,
                            html_content.as_deref(),
                            rtf_content.as_deref(),
                            source_app.as_deref(),
                        );

                        let title_final = format_clean_title(&text, &content_type);

                        let (is_sensitive, expires_at) = if settings.detect_sensitive_data
                            && crate::sensitive::is_sensitive_text(&text)
                        {
                            let expires = (chrono::Local::now() + chrono::Duration::minutes(5))
                                .format("%Y-%m-%d %H:%M:%S")
                                .to_string();
                            (true, Some(expires))
                        } else {
                            (false, None)
                        };

                        let file_size = text.len() as u64;
                        let id = uuid_v4();
                        let (fallback_path, fallback_w, fallback_h) = match &html_fallback_image {
                            Some((p, w, h)) => (Some(p.clone()), Some(*w), Some(*h)),
                            None => (None, None, None),
                        };

                        item = Some(ClipItem {
                            id,
                            content_type,
                            title: title_final,
                            text_content: Some(text),
                            rtf_content,
                            html_content,
                            image_path: fallback_path,
                            image_width: fallback_w,
                            image_height: fallback_h,
                            file_paths: None,
                            is_video: false,
                            file_size,
                            is_pinned: false,
                            source_app: source_app.clone(),
                            created_at: String::new(),
                            updated_at: String::new(),
                            qr_content: None,
                            is_sensitive,
                            expires_at,
                            ocr_text: None,
                            name: None,
                        });
                    }
                }
            }
        }

        // Browsers say which page a copy is from, for words and for pictures.
        let page = clipboard_page(html_format).filter(|_| settings.keep_pages && !crate::page::is_private_window(source_window));
        // Not with a picture or plain words, and never where on the page: that is what its window is asked.
        let ask = settings.keep_pages && source_app.as_deref().is_some_and(crate::page::is_browser);
        CloseClipboard().ok();

        // If CF_HDROP held a single screenshot/image attachment (e.g. Glint) and
        // no CF_DIB bitmap was captured, decode the image file off the clipboard
        // lock so it enters history as a first-class image clip (with fallback
        // to a file clip if unreadable or over size limit).
        if item.is_none() {
            if let Some((paths, total_size, is_video)) = hdrop_image_fallback {
                let first_path = PathBuf::from(&paths[0]);
                item = capture_image_from_file(
                    &first_path,
                    media_dir,
                    settings.image_size_limit_mb,
                    source_app.clone(),
                    true,
                )
                .or_else(|| {
                    Some(build_file_clip_item(
                        paths,
                        total_size,
                        is_video,
                        source_app.clone(),
                    ))
                });
            }
        }

        // D. Insert into DB if new & not a duplicate (or our own paste)
        if let Some(mut new_item) = item {
            let own_paste = is_own_paste(&new_item);
            if own_paste {
                // Carbon's own clipboard write: acknowledge it, don't re-capture.
            } else {
                // External repeats may bump an existing capture; they must never
                // concatenate identical text into that capture.

                // A single clipboard write can fire a BURST of identical
                // WM_CLIPBOARDUPDATE notifications (each SetClipboardData can bump
                // the sequence number). Deduplicate by content, sliding the window
                // on each suppressed event so slowly-dripping identical notifications
                // still collapse into exactly one capture.
                let now = now_ms();
                let new_hash = compute_item_hash(&new_item);
                {
                    let mut last_proc = LAST_PROCESSED_HASH.lock().unwrap();
                    if let Some((last_hash, last_ts)) = *last_proc {
                        if last_hash == new_hash && should_suppress_burst(now, last_ts, CLIP_BURST_MS) {
                            *last_proc = Some((new_hash, now)); // slide the burst window
                            return true;
                        }
                    }
                    *last_proc = Some((new_hash, now));
                }

                let mut handled = false;

                // Copies in a row become one clip, whatever kind of words they are: most apps, browsers
                // above all, put formatted text on the clipboard. A copy that has been made before counts
                // too, or trying the same words twice would look as if merging were off. append_to_clip
                // leaves out what the clip already holds.
                let last_cap = LAST_CAPTURED_CLIP.lock().unwrap().clone();
                if settings.clip_merge_enabled
                    && merges(&new_item.content_type)
                    && !new_item.is_sensitive
                    && let Some(last) = last_cap
                    && merges(&last.kind)
                    && now.saturating_sub(last.at) <= settings.clip_merge_window_ms
                    && let Some(new_txt) = new_item.text_content.as_deref().filter(|t| !t.is_empty())
                    && let Ok(merged_item) = if last.old { db_state.merge_into_new(&last.id, &mut new_item.clone(), new_txt) } else { db_state.append_to_clip(&last.id, new_txt) }
                {
                    let old = last.old && merged_item.id == last.id;
                    *LAST_CAPTURED_CLIP.lock().unwrap() = Some(Last { id: merged_item.id.clone(), at: now, kind: merged_item.content_type.clone(), old });
                    db_state.captured(&merged_item.id, None).ok();
                    app_handle.send(Event::Clip(merged_item));
                    let _ = db_state.trim_history(&settings.limits());
                    handled = true;
                }

                // Something copied before comes back to the top instead of being kept twice.
                if settings.clip_merge_enabled && !handled {
                    if let Ok(Some(existing_bumped)) = db_state.find_and_bump_duplicate(&new_item) {
                        if let (Some(new_p), Some(exist_p)) = (&new_item.image_path, &existing_bumped.image_path) {
                            if new_p != exist_p {
                                let _ = fs::remove_file(new_p);
                            }
                        }
                        let _ = db_state.trim_history(&settings.limits());
                        *LAST_CAPTURED_CLIP.lock().unwrap() =
                            Some(Last { id: existing_bumped.id.clone(), at: now, kind: existing_bumped.content_type.clone(), old: true });
                        db_state.captured(&existing_bumped.id, page.as_deref()).ok();
                        if ask && !existing_bumped.is_sensitive { crate::page::look_up(asking(&existing_bumped, source_window, page.clone())) }
                        app_handle.send(Event::Clip(existing_bumped.clone()));
                        handled = true;
                    }
                }

                // 3. Otherwise insert a new clip at the top (fresh copy).
                if !handled {
                    if db_state.insert_entry(&mut new_item).is_ok() {
                        let _ = db_state.trim_history(&settings.limits());
                        *LAST_CAPTURED_CLIP.lock().unwrap() =
                            // Nothing may join a secret: it would be masked and deleted with it.
                            (!new_item.is_sensitive).then(|| Last { id: new_item.id.clone(), at: now, kind: new_item.content_type.clone(), old: false });
                        db_state.captured(&new_item.id, page.as_deref()).ok();
                        if ask && !new_item.is_sensitive { crate::page::look_up(asking(&new_item, source_window, page.clone())) }
                        app_handle.send(Event::Clip(new_item.clone()));
                    }
                }
                crate::paste::set_selected_text_snapshot(None);
            }
            true
        } else {
            false
        }
    }
}

/// Decode the first QR code in an image while its pixels are already in memory.
/// The payload is stored with the clip, so previews never rescan an image.
fn decode_qr_content(image: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> Option<String> {
    let (width, height) = image.dimensions();
    let grayscale = image
        .pixels()
        .map(|pixel| {
            let [red, green, blue, _] = pixel.0;
            ((u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114)
                / 1000) as u8
        })
        .collect::<Vec<_>>();

    let mut decoder = quircs::Quirc::default();
    for code in decoder.identify(width as usize, height as usize, &grayscale) {
        let Ok(code) = code else { continue };
        let Ok(decoded) = code.decode() else { continue };
        let payload = String::from_utf8_lossy(&decoded.payload).trim().to_string();
        if !payload.is_empty() {
            return Some(payload);
        }
    }

    None
}

fn compute_item_hash(item: &ClipItem) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    item.content_type.hash(&mut hasher);
    item.title.hash(&mut hasher);
    if let Some(ref txt) = item.text_content {
        txt.hash(&mut hasher);
    }
    if let Some(ref fps) = item.file_paths {
        fps.hash(&mut hasher);
    }
    item.file_size.hash(&mut hasher);
    if let Some(w) = item.image_width {
        w.hash(&mut hasher);
    }
    if let Some(h) = item.image_height {
        h.hash(&mut hasher);
    }
    hasher.finish()
}

/// Whether formatted text from an app without HTML holds formatting. Colours don't count: every
/// app writes the one its text happens to have.
pub fn is_rich_rtf(rtf: &str) -> bool {
    ["\\b ", "\\b1", "\\i ", "\\i1", "\\ul ", "\\ul1", "\\strike", "\\highlight", "\\bullet", "\\trowd", "\\pict"].iter().any(|k| rtf.contains(k))
}

/// The page the clipboard's contents came from. The clipboard is open already.
unsafe fn clipboard_page(html: u32) -> Option<String> {
    if html == 0 || IsClipboardFormatAvailable(html).is_err() { return None }
    let h = HGLOBAL(GetClipboardData(html).ok()?.0 as *mut _);
    let p = GlobalLock(h);
    if p.is_null() { return None }
    // It stands in the first lines.
    let head = std::slice::from_raw_parts(p as *const u8, GlobalSize(h).min(8192));
    let page = crate::work::page_of(&String::from_utf8_lossy(head.split(|b| *b == 0).next().unwrap_or_default()));
    GlobalUnlock(h).ok();
    page
}

fn absolutize_html_image_urls(html: &str) -> String {
    // Extract SourceURL from CF_HTML header (e.g., "SourceURL:https://example.com/page")
    let source_url = html
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            if trimmed.to_lowercase().starts_with("sourceurl:") {
                Some(trimmed["SourceURL:".len()..].trim().to_string())
            } else {
                None
            }
        })
        .and_then(|u| url::Url::parse(&u).ok());

    let Some(base) = source_url else {
        return html.to_string();
    };

    // Rewrite relative <img src="..."> to absolute using the base URL.
    // Leave absolute (http, https, data:, blob:, file:) as-is.
    let re = cached_regex!(r#"<img([^>]*?)src\s*=\s*["']([^"']+)["']"#);
    re.replace_all(html, |caps: &regex::Captures| {
        let pre = &caps[1];
        let src = &caps[2];
        let lower_src = src.to_lowercase();
        if lower_src.starts_with("http://")
            || lower_src.starts_with("https://")
            || lower_src.starts_with("data:")
            || lower_src.starts_with("blob:")
            || lower_src.starts_with("file:")
            || lower_src.starts_with("cid:")
        {
            caps[0].to_string()
        } else if let Ok(joined) = base.join(src) {
            format!("<img{}src=\"{}\"", pre, joined.as_str())
        } else {
            caps[0].to_string()
        }
    })
    .to_string()
}

fn asking(c: &ClipItem, window: isize, page: Option<String>) -> crate::page::Ask {
    crate::page::Ask { window, id: c.id.clone(), page, words: c.text_content.clone().filter(|_| c.content_type != "image"), picture: c.image_path.clone() }
}

pub fn classify_text_content(
    text: &str,
    html: Option<&str>,
    rtf: Option<&str>,
    source_app: Option<&str>,
) -> String {
    let trimmed = text.trim();

    // 1. Color hex/rgb/hsl/oklch/lab (only for short single-line color literals)
    if trimmed.len() <= 48 && !trimmed.contains('\n') {
        let hex_re = cached_regex!(r"^#([0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$");
        let fn_color_re = cached_regex!(
            r"^(?i)(rgb|rgba|hsl|hsla|hwb|oklch|oklab|lch|lab)\([0-9a-zA-Z%.,/\s+-]+\)$"
        );
        if hex_re.is_match(trimmed) || fn_color_re.is_match(trimmed) {
            return "color".to_string();
        }
    }

    // 2. Email (single token, optionally `mailto:` or angle-bracket wrapped)
    if trimmed.len() <= 128 && !trimmed.contains('\n') && !trimmed.contains(' ') && !trimmed.contains('\t') {
        let candidate = trimmed
            .strip_prefix("mailto:")
            .or_else(|| trimmed.strip_prefix("MAILTO:"))
            .unwrap_or(trimmed)
            .trim_start_matches('<')
            .trim_end_matches('>');
        let email_re = cached_regex!(r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$");
        if email_re.is_match(candidate) {
            return "email".to_string();
        }
    }

    // 3. Link / URL (single URL — rejects filenames like `package.json` or
    // code member expressions like `console.log` / `ClipPreview.tsx`)
    if !trimmed.contains('\n') && !trimmed.contains(' ') && !trimmed.contains('\t') {
        if is_likely_url(trimmed) {
            return "link".to_string();
        }
    }

    // 3.5 Absolute Windows/UNC paths (one or more lines) pointing to items
    // that exist on disk -> treat as file captures ("Copy as path" flows,
    // terminal path copies). Checked before rich/code so paths copied from
    // terminals are not swallowed by the code-app heuristic.
    {
        let lines: Vec<&str> = trimmed
            .lines()
            // Explorer's "Copy as path" puts quotes around it.
            .map(|l| l.trim().trim_matches('"'))
            .filter(|l| !l.is_empty())
            .collect();
        if !lines.is_empty() && lines.len() <= 32 {
            let path_re =
                cached_regex!(r#"^(?:[A-Za-z]:[\\/].+|\\\\[^\\\r\n]+\\.*)$"#);
            if lines.iter().all(|l| path_re.is_match(l)) {
                let all_exist = lines.iter().all(|l| {
                    let normalized = l.replace('/', "\\");
                    std::fs::metadata(&normalized).is_ok() || std::fs::metadata(l).is_ok()
                });
                if all_exist {
                    return "file".to_string();
                }
            }
        }
    }

    // 3.6 Short verification codes (e.g. Gmail "451973") must stay plain
    // text even when the mail client wraps them in formatted HTML. A code
    // needs no formatting; promoting it to rich_text is what produced the
    // partial white-highlight rendering in the preview.
    {
        let is_code_like = !trimmed.contains('\n')
            && trimmed.len() >= 4
            && trimmed.len() <= 16
            && trimmed.chars().any(|c| c.is_ascii_digit())
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ');
        if is_code_like {
            return "text".to_string();
        }
    }

    // 4. Rich text: only when a reader would lose something by keeping just the words. Apps wrap plain
    // messages in paragraphs, spans and colours of their own; `rich::Doc::formatted` sees past those.
    // The HTML says more than the RTF beside it, so the latter counts only when it is alone.
    let rich = match html.filter(|h| !h.trim().is_empty()) {
        Some(h) => crate::rich::read(h).formatted(),
        None => rtf.is_some_and(is_rich_rtf),
    };
    if rich {
        return "rich_text".to_string();
    }

    // 4.6 Markdown documents stay plain text so the UI can render them —
    // headings, lists and even embedded fenced code blocks are document
    // content, not a code capture.
    if !is_json(trimmed) && crate::markdown::surely(trimmed) {
        return "text".to_string();
    }

    // 5. Code detection — structural signals only. A bare keyword substring
    // ("if (", "return ", "=>") inside prose must never flip a capture to
    // code; there must be real code anatomy (JSON/HTML documents, SQL
    // statements, keyword hits combined with block/line structure).
    if is_structural_code(trimmed) {
        return "code".to_string();
    }

    // Last resort: an editor source hint ONLY tips the balance when the text
    // carries real code syntax (never for plain words like "Please do so",
    // dividers like "================", or labeled text like "TITLE: ...").
    let prose = looks_like_prose(trimmed);
    let is_code_app = source_app.map_or(false, |app| {
        let app_l = app.to_lowercase();
        // NOTE: terminals (wt.exe, powershell, cmd) are intentionally excluded —
        // they carry prose, commands and shell output, not just source code.
        app_l.contains("code") || app_l.contains("devenv") || app_l.contains("idea") || app_l.contains("sublime")
    });
    if is_code_app && !prose && has_code_syntax_hint(trimmed) {
        return "code".to_string();
    }

    "text".to_string()
}

/// Distinguishes genuine URLs / bare domains from filenames (`package.json`,
/// `index.html`, `ClipPreview.tsx`) and code member accesses (`console.log`).
fn is_likely_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = ["http://", "https://", "ftp://", "www.", "localhost:", "127.0.0.1:"].iter().find_map(|x| lower.strip_prefix(x)) {
        return rest.starts_with(|c: char| c.is_alphanumeric() || c == '[');
    }

    let ip_re = cached_regex!(r"^\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}(:\d+)?(/.*)?$");
    if ip_re.is_match(s) {
        return true;
    }

    let domain_re = cached_regex!(r"^(?i)([a-z0-9-]+\.)+([a-z]{2,24})(:\d+)?(/.*)?$");
    let Some(caps) = domain_re.captures(s) else {
        return false;
    };
    let tld = caps.get(2).map(|m| m.as_str().to_ascii_lowercase()).unwrap_or_default();
    let has_port = caps.get(3).is_some();
    let has_path = caps.get(4).is_some();

    // Common file extensions & code suffixes that must never be treated as bare domains
    // when there is no scheme (`http://`/`www.`) and no URL path/port.
    const NON_DOMAIN_EXTS: &[&str] = &[
        "js", "jsx", "mjs", "cjs", "ts", "tsx", "rs", "py", "rb", "go", "java", "kt", "kts",
        "swift", "cpp", "hpp", "cc", "hh", "cs", "php", "vue", "svelte", "html", "htm", "css",
        "scss", "sass", "less", "json", "toml", "yaml", "yml", "xml", "svg", "md", "mdx", "txt",
        "log", "csv", "tsv", "sql", "env", "ini", "cfg", "conf", "lock", "pdf", "doc", "docx",
        "xls", "xlsx", "ppt", "pptx", "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "mp3",
        "mp4", "mov", "mkv", "avi", "wav", "zip", "tar", "gz", "rar", "7z", "exe", "dll", "msi",
        "bat", "cmd", "ps1", "sh", "zsh", "fish", "wasm", "map", "bak", "tmp",
    ];
    if NON_DOMAIN_EXTS.contains(&tld.as_str()) {
        // Allow genuine web TLDs like `docs.rs/tauri` or `registry.sh/x` ONLY when
        // accompanied by an explicit `/path` or `:port` AND lowercase hostname.
        return (has_path || has_port)
            && matches!(tld.as_str(), "rs" | "sh" | "cc" | "md" | "py" | "go" | "to" | "tv" | "so")
            && s.chars().take_while(|&c| c != '/').all(|c| !c.is_ascii_uppercase());
    }

    // For bare `word.word` without a `/path` or `:port`, require a known real-world TLD
    // so member expressions like `Math.max`, `window.location`, `user.name` stay text.
    if !has_path && !has_port {
        const KNOWN_TLDS: &[&str] = &[
            "com", "org", "net", "io", "dev", "app", "ai", "co", "edu", "gov", "mil", "me",
            "gg", "tv", "xyz", "info", "biz", "uk", "de", "fr", "jp", "ca", "au", "in", "us",
            "eu", "nl", "ch", "se", "no", "es", "it", "br", "kr", "cn", "tr", "pl", "cz",
            "cloud", "tech", "site", "online", "store", "blog", "news", "design", "studio",
            "pages", "run", "build", "tools", "codes", "live", "pro", "fm", "ly", "be", "to",
        ];
        return KNOWN_TLDS.contains(&tld.as_str());
    }

    true
}

/// True for decorative dividers (`========`, `=== VERSIONS ===`, `-------`) or
/// plain labeled text lines (`TITLE: ...`, `Email: ...`) that must never be
/// mistaken for source code.
fn is_banner_or_plain_label(t: &str) -> bool {
    if t.is_empty() {
        return true;
    }
    // Purely repeated punctuation / divider characters (e.g. `================`)
    if t.chars().all(|c| c.is_whitespace() || matches!(c, '=' | '-' | '_' | '*' | '~' | '#' | '+')) {
        return true;
    }
    // Section banner like `=== VERSIONS ===` or `--- NOTES ---`
    if cached_regex!(r"^[=\-*~#]{2,}\s*[^\{\};\(\)]+\s*[=\-*~#]{2,}").is_match(t)
        && !t.contains('{')
        && !t.contains(';')
    {
        return true;
    }
    // Single-line plain label like `Email: user@example.com` or `TITLE: Seek Revamp: Glass ...`
    if !t.contains('\n')
        && cached_regex!(r"^[A-Za-z][A-Za-z0-9 _-]{1,24}:\s+\S").is_match(t)
        && !t.contains('{')
        && !t.contains('}')
        && !t.contains(';')
        && !t.contains("=>")
        && !t.contains("->")
        && !cached_regex!(r"\b\w+\([^)]*\)").is_match(t)
    {
        return true;
    }
    false
}

/// Lightweight syntax check used ONLY when the source app is a code editor
/// (VS Code, JetBrains, Monocode, etc.) to distinguish real short code snippets
/// (`foo.bar(baz)`, `#[derive(Debug)]`, `x = y + 1`) from English phrases
/// (`Please do so`, `So we make`) copied out of an editor or AI chat panel.
fn has_code_syntax_hint(t: &str) -> bool {
    if is_banner_or_plain_label(t) {
        return false;
    }
    // Function call `ident(...)`, Rust macro `ident!(...)`, attribute `#[...]`,
    // scope `a::b`, arrow `=>` / `->`, strict equality `===`/`!==`, assignment
    // `ident = expr`, trailing semicolon, or balanced braces `{...}`.
    if cached_regex!(r"\b[A-Za-z_]\w*!?\([^()\n]*\)").is_match(t) {
        return true;
    }
    if cached_regex!(r"#!?\[[^\]]+\]").is_match(t) {
        return true;
    }
    if cached_regex!(r"\b[A-Za-z_]\w*::[A-Za-z_]\w*").is_match(t) {
        return true;
    }
    if cached_regex!(r"(?:=>|->|!==|(?:^|[^=])===(?:[^=]|$)|&&|\|\|)").is_match(t) {
        return true;
    }
    if cached_regex!(r"^\s*(?:const|let|var|fn|pub|def|func|class|struct|enum|trait|impl|import|export|from|return|package|#include)\b").is_match(t) {
        return true;
    }
    if t.contains('{') && t.contains('}') {
        return true;
    }
    if t.trim_end().ends_with(';') && cached_regex!(r"[=()]").is_match(t) {
        return true;
    }
    if cached_regex!(r"\b[a-zA-Z_]\w*\s*(?::=|\+=|-=|\*=|/=|=)\s*[^=\s]").is_match(t) {
        return true;
    }
    false
}

/// Structural code detection — requires real code anatomy, not bare keyword
/// substrings: JSON/HTML/SQL documents, multiple language keywords combined
/// with block structure, or blocks of semicolon/brace-terminated lines.
fn is_structural_code(s: &str) -> bool {
    let t = s.trim();
    if is_banner_or_plain_label(t) {
        return false;
    }

    // Shebang script (`#!/usr/bin/env python3`, `#!/bin/bash`)
    if t.starts_with("#!/") {
        return true;
    }

    if is_json(t) || is_config(t) {
        return true;
    }
    // A change to code, as git shows it.
    if cached_regex!(r"(?m)\Adiff --git |^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@").is_match(t) {
        return true;
    }

    // HTML / XML document pasted as plain text
    if cached_regex!(r"(?i)^\s*(<!DOCTYPE\s+html|<html[\s>]|<\?xml\s|<\?php\b)").is_match(t)
        || cached_regex!(r"^\s*<[A-Za-z][\w:.-]*(\s[^>]*)?>[\s\S]*</[A-Za-z][\w:.-]*>\s*$|^\s*<[A-Za-z][\w:.-]*\s[^<>]*=[^<>]*/>\s*$").is_match(t)
    {
        return true;
    }

    // SQL statement (with or without trailing semicolon when SQL clause anatomy is present)
    if cached_regex!(r"(?i)^\s*(SELECT|INSERT\s+INTO|UPDATE|DELETE\s+FROM|CREATE\s+(?:TABLE|INDEX|VIEW)|ALTER\s+TABLE|DROP\s+(?:TABLE|INDEX|VIEW)|WITH\s+\w+\s+AS)\b[\s\S]+(?:\b(?:FROM|VALUES|SET|WHERE|JOIN|TABLE)\b|;)")
        .is_match(t)
        // "Select the files from the folder" is a sentence.
        && !cached_regex!(r"(?i)^\s*\w+(?:\s+(?:from|into|table))?\s+(?:a\s+[a-z]+|the|an|any|your|my|our|this|that|these|those|one|each|some|both|it|to|on|for|in|and|or|is|was|about|with)\b").is_match(t)
    {
        return true;
    }

    // CSS rule block (e.g. `.card { color: red; padding: 8px; }`)
    if cached_regex!(r"^\s*(?:@media|@keyframes|@supports|:root|[.#a-zA-Z][\w.#:\s>,+~*\[\]=^$|'\x22-]*)\s*\{[\s\S]*[a-z-]+\s*:\s*[^;{}]+;[\s\S]*\}\s*$").is_match(t) {
        return true;
    }

    // Strong single-line code declarations (imports, C includes, Rust attributes, fn/def/func)
    if cached_regex!(r"^\s*#include\s*[<'\x22][^>'\x22]+[>'\x22]").is_match(t)
        || cached_regex!(r"^\s*#!?\[[a-zA-Z_]\w*(?:\([^\)]*\))?\]\s*$").is_match(t)
        || cached_regex!(r"^\s*(?:export\s+)?(?:import\s+.+\s+from\s+['\x22]|from\s+[\w.]+\s+import\s+\w+)").is_match(t)
        || cached_regex!(r"^\s*(?:pub\s+(?:\([^)]+\)\s+)?)?(?:async\s+)?(?:fn|func|def)\s+[A-Za-z_]\w*\s*[<(]").is_match(t)
        || cached_regex!(r"^\s*(?:export\s+)?(?:const|let|var)\s+[A-Za-z_]\w*(?:\s*:\s*[^=]+)?\s*=\s*\S.*;\s*$").is_match(t)
        || cached_regex!(r"^\s*(?:export\s+)?(?:const|let(?:\s+mut)?|var)\s+(?:[A-Za-z_$]\w*|[{\[][^}\]\n]*[}\]])(?:\s*:\s*[^=\n]+)?\s*=\s*\S").is_match(t)
        || cached_regex!(r"^\s*(?:export\s+)?(?:default\s+)?(?:pub(?:\([^)]+\))?\s+)?(?:abstract\s+|final\s+|sealed\s+|data\s+)*(?:interface|class|struct|enum|trait|namespace|mod|impl|type)\b[^\n.!?;]{1,120}(?:\{|=\s*[\w{('\x22|])").is_match(t)
        || cached_regex!(r"^\s*(?:@\w+(?:\([^)\n]*\))?\s+)*(?:public|private|protected|internal|static)\s+[\w<>\[\], .]+[({]").is_match(t)
        || cached_regex!(r"(?m)^[ \t]*(?:@[\w.]+(?:\(.*\))?|(?:async\s+)?(?:def|for|while|if|with|class)\b[^\n]*:|try:|else:)[ \t]*\n[ \t]+(?:return\b|yield\b|pass\b|raise\b|import\b|[\w.\[\]]+\s*(?:\(|=|\+=|-=))").is_match(t)
        || t.contains('\n') && !looks_like_prose(t) && cached_regex!(r"(?m)^(?:import [\w.]+(?: as \w+)?(?:, [\w.]+)*|from [\w.]+ import [\w*, ()]+)\s*$").is_match(t)
        || cached_regex!(r"^\s*(?:await\s+)?[\w$][\w$.]*\([^\n]*\);\s*$").is_match(t)
        || cached_regex!(r"^\s*[A-Za-z_][\w.]*\(\s*[frb]?(?:'[^'\n]*'|\x22[^\x22\n]*\x22)[^\n]*\)\s*$").is_match(t)
        || cached_regex!(r"^\s*\$[A-Za-z_][\w:]*\s*=\s*\S").is_match(t)
        || cached_regex!(r"(?m)^\s*(?:if|for|while)\b.+;?\s*(?:then|do)\s*$").is_match(t) && cached_regex!(r"(?m)^\s*(?:fi|done)\s*$").is_match(t)
        || cached_regex!(r"(?m)^\s*(?:function\s+)?[\w-]+\s*\(\)\s*\{").is_match(t)
    {
        return true;
    }

    let code_keywords = [
        "const ", "let ", "var ", "function ", "import ", "export ", "class ", "def ", "fn ", "pub ",
        "func ", "package ", "return ", "if (", "for (", "while (", "SELECT ", "INSERT INTO ",
        "UPDATE ", "DELETE FROM ", "struct ", "interface ", "impl ", "async ", "await ",
        "std::", "fmt.", "=>", "->",
    ];
    let kw_hits = code_keywords.iter().filter(|k| t.contains(**k)).count();
    let has_braces = t.contains('{') && t.contains('}');
    let has_semis = t.contains(';');
    let multiline = t.lines().count() > 1;

    // Sentences have such words too, with a semicolon or two among them.
    if looks_like_prose(t) && t.lines().filter(|l| l.trim_end().ends_with([';', '{', '}'])).count() * 3 < t.lines().count().max(3) {
        return false;
    }

    // Several language keywords plus block/line structure = real code.
    if kw_hits >= 2 && (has_braces || has_semis || (multiline && !looks_like_prose(t))) {
        return true;
    }
    if kw_hits >= 1 && has_braces && has_semis {
        return true;
    }

    // A block of semicolon-terminated lines (C-style bodies).
    if multiline && has_semis {
        let semi_lines = t.lines().filter(|l| l.trim_end().ends_with(';')).count();
        if semi_lines >= 3 {
            return true;
        }
    }

    // A block of brace-delimited lines (function/class bodies).
    if multiline && has_braces {
        let brace_lines = t
            .lines()
            .filter(|l| {
                let e = l.trim_end();
                e.ends_with('{') || e == "}" || e.ends_with("};") || e.ends_with(")}")
            })
            .count();
        if brace_lines >= 3 {
            return true;
        }
    }

    false
}

/// A JSON document, also one per line. `[1]` is a footnote.
fn is_json(t: &str) -> bool {
    use serde_json::Value;
    let one = |t: &str| {
        let shut = (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']'));
        shut && match serde_json::from_str::<Value>(t) {
            Ok(Value::Object(map)) => !map.is_empty(),
            Ok(Value::Array(arr)) => arr.len() >= 2 || arr.iter().any(|v| v.is_object() || v.is_array()),
            _ => false,
        }
    };
    one(t) || t.lines().count() > 1 && t.lines().filter(|l| !l.trim().is_empty()).all(|l| l.trim().starts_with('{') && one(l.trim()))
}

/// Settings as programs keep them: sections with values, names in capitals with values, or keys inside keys. A list
/// of contact details also has names and values, but none of those.
fn is_config(t: &str) -> bool {
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with(['#', ';'])).collect();
    if lines.len() < 2 { return false }
    let value = cached_regex!(r"^\s*(?:export\s+)?[\w.\x22'-]+\s*=\s*.*$");
    let section = cached_regex!(r"^\s*\[{1,2}[\w .:\x22'/-]+\]{1,2}\s*$");
    if section.is_match(lines[0]) && lines.iter().any(|l| value.is_match(l)) && lines.iter().filter(|l| value.is_match(l) || section.is_match(l)).count() * 4 >= lines.len() * 3 { return true }
    if lines.iter().all(|l| cached_regex!(r"^(?:export\s+)?[A-Z][A-Z0-9_]*=\S*.*$").is_match(l)) { return true }
    if lines[0].starts_with("FROM ") && lines.iter().any(|l| cached_regex!(r"^(?:RUN|COPY|CMD|WORKDIR|ENTRYPOINT) ").is_match(l)) { return true }
    // YAML: keys without spaces, and at least one with others under it.
    let key = cached_regex!(r"^\s*(?:- )?[a-zA-Z_][\w./-]*:(?:\s+\S.*)?$");
    let item = cached_regex!(r"^\s*- \S");
    key.is_match(lines[0]) && lines.iter().all(|l| key.is_match(l) || item.is_match(l))
        && lines.windows(2).any(|w| w[0].trim_end().ends_with(':') && key.is_match(w[0]) && (w[1].starts_with([' ', '\t']) && key.is_match(w[1])))
}

/// Heuristic: does this text read like natural-language prose (sentences built
/// from common English words) rather than code? Used so plain-text and code
/// detection stay separate — prose copied from a terminal or IDE stays text.
pub fn looks_like_prose(s: &str) -> bool {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.len() < 4 {
        return false;
    }
    let common = [
        "the", "and", "is", "to", "of", "a", "in", "that", "it", "for", "on", "with", "as", "at",
        "be", "this", "are", "or", "by", "from", "not", "you", "an", "was", "can", "has", "have",
        "but", "we", "they", "if", "more", "when", "your", "what", "only", "should", "make",
        "like", "just", "into", "than", "then", "them", "its", "over", "also", "our", "who", "so",
        "no", "do", "my", "one", "all", "would", "there", "their", "will", "other", "about",
        "get", "which", "keep", "low", "light", "dark", "mode", "view", "box", "more",
    ];
    let hits = words
        .iter()
        .filter(|w| common.contains(&w.to_lowercase().as_str()))
        .count();
    if hits < 2 {
        return false;
    }
    // Low density of code-significant symbols — prose rarely carries these.
    let symbols = s
        .chars()
        .filter(|c| matches!(c, '{' | '}' | '[' | ']' | ';' | '=' | '<' | '>' | '|' | '\\' | '*' | '$' | '#' | '~' | '^' | '`'))
        .count();
    (symbols as f32) / (s.chars().count().max(1) as f32) < 0.03
}

fn get_foreground_app() -> Option<(String, isize)> {
    unsafe {
        let mut hwnd = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
        let ignored_exes = [
            "carbon.exe",
            "glint.exe",
            "typr.exe",
            "taskhostw.exe",
            "dwm.exe",
        ];

        for _ in 0..3 {
            if hwnd.0.is_null() {
                break;
            }

            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                if let Ok(process_handle) = OpenProcess(
                    PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                    false,
                    pid,
                ) {
                    let mut buf = vec![0u16; 1024];
                    let len = K32GetModuleFileNameExW(process_handle, None, &mut buf);
                    if len > 0 {
                        let path_str = String::from_utf16_lossy(&buf[..len as usize]);
                        let path = PathBuf::from(path_str);
                        if let Some(file_name) = path.file_name() {
                            let name = file_name.to_string_lossy().to_string();
                            let lower = name.to_lowercase();
                            if !ignored_exes.iter().any(|ig| lower.contains(ig)) {
                                crate::icons::remember(&path);
                                return Some((name, hwnd.0 as isize));
                            }
                        }
                    }
                }
            }

            // If the foreground window was an ignored background tool, check window next in Z-order
            hwnd = windows::Win32::UI::WindowsAndMessaging::GetWindow(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GW_HWNDNEXT,
            ).unwrap_or_default();
        }
    }
    None
}

/// Reads a picture as Windows keeps it on the clipboard. After the header may come a table of colors, or three
/// masks that say where in a pixel each color is; Windows writes those even behind the larger headers that
/// already hold them. Taken for pixels, they moved the whole picture three to the right.
fn parse_dib_to_image(data: &[u8], width: u32, height: u32) -> Option<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let long = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let header = long(0)? as usize;
    if header < std::mem::size_of::<BITMAPINFOHEADER>() || data.len() < header { return None }
    let bits = u16::from_le_bytes([data[14], data[15]]);
    if bits != 24 && bits != 32 { return None }
    let (upright, compression, table) = ((long(8)? as i32) < 0, long(16)?, long(32)? as usize * 4);
    const MASKED: u32 = 3;
    const MASKED_ALPHA: u32 = 6;
    let step = usize::from(bits / 8);
    let stride = (width as usize * step).div_ceil(4) * 4;
    let mut at = header;
    if matches!(compression, MASKED | MASKED_ALPHA) {
        let size = if compression == MASKED { 12 } else { 16 };
        let again = header >= 52 && data.get(header..header + 12) == data.get(40..52) && data.len() >= header + 12 + stride * height as usize;
        if header == 40 { at += size } else if again { at += 12 }
    } else if compression != 0 { return None }
    at += table;
    // Where red, green, blue and alpha are in a pixel. Without masks it is blue, green, red.
    let place = |n: usize, usual: usize| if bits == 32 && matches!(compression, MASKED | MASKED_ALPHA) { match long(40 + n * 4) { Some(0xff) => 0, Some(0xff00) => 1, Some(0xff_0000) => 2, Some(0xff00_0000) => 3, _ => usual } } else { usual };
    let [r, g, b] = [place(0, 2), place(1, 1), place(2, 0)];
    let alpha = (step == 4).then(|| (0..4).find(|n| ![r, g, b].contains(n))).flatten();
    let pixels = data.get(at..)?;
    let mut img = ImageBuffer::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let mut seen = false;
    for (y, line) in pixels.chunks(stride).take(height as usize).enumerate() {
        let y = if upright { y as u32 } else { height - 1 - y as u32 };
        for (x, p) in line.chunks_exact(step).take(width as usize).enumerate() {
            let a = alpha.map_or(255, |n| p[n]);
            seen |= a != 0;
            img.put_pixel(x as u32, y, Rgba([p[r], p[g], p[b], a]));
        }
    }
    // Many apps leave alpha at nothing everywhere and mean a solid picture.
    if !seen { for p in img.pixels_mut() { p[3] = 255 } }
    Some(img)
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    const RED_FIRST: [u32; 3] = [0xff, 0xff00, 0xff_0000];
    const USUAL: [u32; 3] = [0xff_0000, 0xff00, 0xff];
    /// A picture of 5 by 2 whose pixels all differ, laid out as asked.
    fn dib(header: usize, bits: u16, masks: Option<[u32; 3]>, behind: bool, upright: bool, alpha: u8) -> Vec<u8> {
        let mut d = vec![0u8; header];
        d[0..4].copy_from_slice(&(header as u32).to_le_bytes());
        d[4..8].copy_from_slice(&5i32.to_le_bytes());
        d[8..12].copy_from_slice(&(if upright { -2i32 } else { 2 }).to_le_bytes());
        d[14..16].copy_from_slice(&bits.to_le_bytes());
        let m: Vec<u8> = masks.unwrap_or_default().iter().flat_map(|m| m.to_le_bytes()).collect();
        if masks.is_some() { d[16] = 3; if header >= 52 { d[40..52].copy_from_slice(&m) } }
        if behind { d.extend(&m) }
        for row in 0..2u8 {
            let y = if upright { row } else { 1 - row };
            for x in 0..5u8 {
                let (r, g, b) = (10 + x, 100 + y, 200);
                let first = if masks == Some(RED_FIRST) { [r, g, b] } else { [b, g, r] };
                d.extend(first);
                if bits == 32 { d.push(alpha) }
            }
            if bits == 24 { d.push(0) }
        }
        d
    }
    #[test]
    fn a_copied_picture_stays_where_it_is() {
        for (what, d) in [
            ("plain", dib(40, 32, None, false, false, 0)), ("masks after a small header", dib(40, 32, Some(USUAL), true, false, 0)), ("a large header", dib(124, 32, Some(USUAL), false, false, 0)),
            ("a large header with masks again", dib(124, 32, Some(USUAL), true, false, 0)), ("red first", dib(40, 32, Some(RED_FIRST), true, false, 0)), ("24 bits", dib(40, 24, None, false, false, 0)), ("top row first", dib(40, 32, None, false, true, 0)),
        ] {
            let i = parse_dib_to_image(&d, 5, 2).unwrap();
            for y in 0..2 { for x in 0..5 { assert_eq!(i.get_pixel(x, y).0, [10 + x as u8, 100 + y as u8, 200, 255], "{what} at {x},{y}") } }
        }
        assert_eq!(parse_dib_to_image(&dib(124, 32, Some(USUAL), false, false, 90), 5, 2).unwrap().get_pixel(0, 0)[3], 90, "see-through stays see-through");
        assert!(parse_dib_to_image(&[40, 0, 0, 0], 5, 2).is_none());
    }
}

pub(crate) fn uuid_v4() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let rand_val: u64 = rand_simple();
    format!("{:x}-{:x}-4{:03x}-{:x}", nanos, rand_val & 0xffff, (rand_val >> 16) & 0xfff, rand_val >> 28)
}

fn rand_simple() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(123456789);
    let mut val = SEED.fetch_add(0x9E3779B97F4A7C15, Ordering::Relaxed);
    val = (val ^ (val >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    val = (val ^ (val >> 27)).wrapping_mul(0x94D049BB133111EB);
    val ^ (val >> 31)
}

#[allow(dead_code)]
fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_url_tracking_parameters() {
        let dirty = "https://example.com/product?id=123&utm_source=twitter&utm_medium=social&fbclid=IwAR123&page=1";
        let cleaned = strip_url_tracking_parameters(dirty);
        assert_eq!(cleaned, "https://example.com/product?id=123&page=1");

        let all_tracking = "https://example.com/?utm_source=newsletter&gclid=xyz";
        let cleaned2 = strip_url_tracking_parameters(all_tracking);
        assert_eq!(cleaned2, "https://example.com/");

        let non_url = "Just some random text with utm_source=123";
        assert_eq!(strip_url_tracking_parameters(non_url), non_url);
    }

    #[test]
    fn test_burst_dedup_collapses_identical_repeat_within_window() {
        // A single clipboard write can fire several identical WM_CLIPBOARDUPDATE
        // notifications. The gate must suppress an identical repeat arriving within
        // CLIP_BURST_MS while allowing a genuinely later re-copy.
        assert!(should_suppress_burst(100, 50, CLIP_BURST_MS));      // 50ms later: suppress
        assert!(should_suppress_burst(50, 50, CLIP_BURST_MS));       // same ms: suppress
        assert!(!should_suppress_burst(2000, 50, CLIP_BURST_MS));    // 1950ms later: allow
        assert!(should_suppress_burst(100, 50, 1000));               // generic large window
    }

    #[test]
    fn test_own_paste_sequence_skips_watcher_open_clipboard_within_window() {
        assert!(is_own_paste_sequence_at(Some((42, 1000)), 42, 1050));
        assert!(is_own_paste_sequence_at(Some((42, 1000)), 42, 3500));
        assert!(!is_own_paste_sequence_at(Some((42, 1000)), 43, 1050));
        assert!(!is_own_paste_sequence_at(Some((42, 1000)), 42, 4000));
        assert!(!is_own_paste_sequence_at(Some((0, 1000)), 0, 1050));
        assert!(!is_own_paste_sequence_at(None, 42, 1050));
    }
}



#[cfg(test)]
mod classify_tests {
    use super::*;

    #[test]
    fn plain_prose_is_text_even_from_terminal() {
        assert_eq!(
            classify_text_content(
                "Make markdown view box in rendered section more visible; make editable interface more distinguished.",
                None,
                None,
                Some("WindowsTerminal.exe"),
            ),
            "text"
        );
    }

    #[test]
    fn prose_with_single_keyword_stays_text() {
        assert_eq!(
            classify_text_content(
                "When you return home please bring the package if you can.",
                None,
                None,
                Some("Code.exe"),
            ),
            "text"
        );
    }

    #[test]
    fn markdown_heading_doc_is_text() {
        assert_eq!(
            classify_text_content(
                "### Overview\n\nThis project does things.\n\n### Details\n\nIt works well.",
                None,
                None,
                Some("Code.exe"),
            ),
            "text"
        );
    }

    #[test]
    fn markdown_with_fenced_code_block_is_text() {
        let md = "## Usage\n\nRun it like this:\n\n```js\nconst x = 1;\nconsole.log(x);\n```\n\nDone.";
        assert_eq!(classify_text_content(md, None, None, Some("Code.exe")), "text");
    }

    #[test]
    fn json_document_is_code() {
        assert_eq!(classify_text_content("{ \"a\": 1, \"b\": [2, 3] }", None, None, None), "code");
    }

    #[test]
    fn real_function_is_code() {
        let js = "function add(a, b) {\n  const sum = a + b;\n  return sum;\n}";
        assert_eq!(classify_text_content(js, None, None, Some("Code.exe")), "code");
    }

    #[test]
    fn sql_statement_is_code() {
        assert_eq!(
            classify_text_content("SELECT id, name FROM users WHERE active = 1;", None, None, Some("wt.exe")),
            "code"
        );
    }

    #[test]
    fn browser_wrapped_plain_text_is_text_not_rich() {
        let html = r#"Version:0.9
StartHTML:0000000105
EndHTML:0000000741
StartFragment:0000000141
EndFragment:0000000705
<html>
<body>
<!--StartFragment--><span style="white-space: pre-wrap;">Okay, I need your help designing. I'm building Carbon, a modern Windows native clipboard and step-in manager.</span><!--EndFragment-->
</body>
</html>"#;
        let text = "Okay, I need your help designing. I'm building Carbon, a modern Windows native clipboard and step-in manager.";
        assert!(!crate::rich::read(html).formatted());
        assert_eq!(classify_text_content(text, Some(html), None, Some("Comet.exe")), "text");
    }

    #[test]
    fn genuine_rich_html_is_rich_text() {
        let html_bold = "<html><body><!--StartFragment--><b>Important:</b> check this out<!--EndFragment--></body></html>";
        assert!(crate::rich::read(html_bold).formatted());
        assert_eq!(classify_text_content("Important: check this out", Some(html_bold), None, None), "rich_text");

        let html_link = r#"<html><body><a href="https://example.com">Visit us</a></body></html>"#;
        assert!(crate::rich::read(html_link).formatted());
        assert_eq!(classify_text_content("Visit us", Some(html_link), None, None), "rich_text");

        let html_list = "<ul><li>First item</li><li>Second item</li></ul>";
        assert!(crate::rich::read(html_list).formatted());
        assert_eq!(classify_text_content("First item\nSecond item", Some(html_list), None, None), "rich_text");
    }

    #[test]
    fn plain_rtf_with_par_is_text() {
        let rtf = r#"{\rtf1\ansi\ansicpg1252\deff0\nouicompat\deflang1033{\fonttbl{\f0\fnil\fcharset0 Calibri;}}\pard\sa200\sl276\slmult1\f0\fs22\lang9 Hello world\par}"#;
        assert!(!is_rich_rtf(rtf));
        assert_eq!(classify_text_content("Hello world", None, Some(rtf), None), "text");
    }

    #[test]
    fn glint_screenshot_hdrop_captures_as_image() {
        let glint_path = vec![
            r"C:\Users\me\AppData\Local\com.glint.app\attachments\glint-7923f44da05286c2-103611.png"
                .to_string(),
        ];
        // Glint writing CF_HDROP + CF_DIB
        assert!(should_capture_hdrop_as_image(&glint_path, true, Some("glint.exe")));
        // Glint writing CF_HDROP only (no CF_DIB)
        assert!(should_capture_hdrop_as_image(&glint_path, false, Some("glint.exe")));
        // Even if foreground window briefly showed explorer or unknown, attachments/com.glint.app stays image
        assert!(should_capture_hdrop_as_image(&glint_path, false, None));
        // GOAT / chat / screenshot apps copying a single .png attachment
        assert!(should_capture_hdrop_as_image(&glint_path, false, Some("GOAT (Nightly).exe")));
    }

    #[test]
    fn explorer_file_copies_and_non_images_stay_file() {
        let photo = vec![r"C:\Users\me\Pictures\vacation.png".to_string()];
        // Regular Explorer copy of an image file stays a file clip
        assert!(!should_capture_hdrop_as_image(&photo, false, Some("explorer.exe")));
        assert!(!should_capture_hdrop_as_image(&photo, false, Some("Explorer.EXE")));
        assert!(!should_capture_hdrop_as_image(&photo, false, Some("Files.exe")));

        // Multiple image files always stay a file clip
        let multi = vec![
            r"C:\Users\me\AppData\Local\com.glint.app\attachments\a.png".to_string(),
            r"C:\Users\me\AppData\Local\com.glint.app\attachments\b.png".to_string(),
        ];
        assert!(!should_capture_hdrop_as_image(&multi, true, Some("glint.exe")));

        // Non-image files always stay a file clip
        let pdf = vec![r"C:\Users\me\AppData\Local\com.glint.app\attachments\doc.pdf".to_string()];
        assert!(!should_capture_hdrop_as_image(&pdf, true, Some("glint.exe")));
    }

    #[test]
    fn capture_image_from_file_creates_media_copy_and_dimensions() {
        let tmp = std::env::temp_dir().join(format!("carbon_glint_test_{}", uuid_v4()));
        let src_dir = tmp.join("attachments");
        let media_dir = tmp.join("media");
        fs::create_dir_all(&src_dir).unwrap();
        let src_file = src_dir.join("glint-sample.png");

        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(16, 12, Rgba([120, 80, 240, 255]));
        img.save(&src_file).unwrap();

        let captured = capture_image_from_file(&src_file, &media_dir, 10, Some("glint.exe".into()), true)
            .expect("single png attachment should capture as an image clip");
        assert_eq!(captured.content_type, "image");
        assert_eq!(captured.title, "Image");
        assert_eq!(captured.image_width, Some(16));
        assert_eq!(captured.image_height, Some(12));
        let from: Vec<String> = serde_json::from_str(captured.file_paths.as_deref().unwrap()).unwrap();
        assert_eq!(from, [src_file.to_string_lossy()], "it keeps where the picture came from");
        let saved = PathBuf::from(captured.image_path.expect("saved image path"));
        assert!(saved.is_file());
        assert!(saved.starts_with(&media_dir));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn short_phrases_banners_and_labels_from_code_editors_stay_text() {
        for sample in [
            "Please do so",
            "Yes I am",
            "So we make",
            "========================",
            "=== VERSIONS === GOAT 1.0",
            "Email: user.name+demo@example.com",
            "TITLE: Seek Revamp: Glass Polish",
            "[1]",
        ] {
            assert_eq!(
                classify_text_content(sample, None, None, Some("Monocode Gpui.exe")),
                "text",
                "Expected plain text for: {sample}"
            );
            assert_eq!(
                classify_text_content(sample, None, None, Some("Code.exe")),
                "text",
                "Expected plain text from Code.exe for: {sample}"
            );
        }
    }

    #[test]
    fn filenames_and_member_expressions_do_not_misclassify_as_links() {
        for sample in [
            "package.json",
            "index.html",
            "ClipPreview.tsx",
            "clipboard_watcher.rs",
            "console.log",
            "Math.max",
            "window.location",
        ] {
            assert_ne!(
                classify_text_content(sample, None, None, None),
                "link",
                "Filename/identifier must not become link: {sample}"
            );
        }
        for url in [
            "https://github.com/berkaygkc/yabbistir",
            "github.com/sanirudh17/carbon",
            "example.com",
            "docs.rs/tauri",
            "localhost:3210",
        ] {
            assert_eq!(
                classify_text_content(url, None, None, None),
                "link",
                "Real URL/domain must classify as link: {url}"
            );
        }
    }

    #[test]
    fn modern_colors_emails_and_real_code_classify_accurately() {
        assert_eq!(classify_text_content("#8b5cf6", None, None, None), "color");
        assert_eq!(classify_text_content("rgb(22 22 26 / 68%)", None, None, None), "color");
        assert_eq!(classify_text_content("oklch(0.65 0.2 280)", None, None, None), "color");
        assert_eq!(classify_text_content("mailto:dev@example.com", None, None, None), "email");
        assert_eq!(classify_text_content("const x: number = 42;", None, None, None), "code");
        assert_eq!(classify_text_content("fn main() { println!(\"hi\"); }", None, None, None), "code");
        assert_eq!(classify_text_content(".card { color: red; padding: 8px; }", None, None, None), "code");
        assert_eq!(classify_text_content("SELECT id, title FROM entries WHERE is_pinned = 1", None, None, None), "code");
    }
}
