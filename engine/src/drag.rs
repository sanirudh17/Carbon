//! Dragging clips out of Carbon into any other app.
//!
//! The formats, the data object and its rules (R1 to R8 in the comments) are the ones the previous
//! Carbon proved against browsers, Office, terminals and Explorer. Around them:
//!
//! - Apps that refuse text (terminals, agent apps outside their message box) get it pasted where
//!   it was let go, so they show the copy pointer and never the blocked one.
//! - Rune loses the button's release while Windows runs the drag, so it is handed the pointer
//!   afterwards, and during the drag while it is over Carbon's own window.
//! - A small label follows the pointer.
use crate::db::ClipItem;
use crate::paste::log_diag;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering}},
    time::Duration,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCursorPos, GetWindowThreadProcessId, LoadCursorW, LoadImageW, SetCursor,
    WindowFromPoint, GA_ROOT, HCURSOR, IDC_ARROW, IMAGE_CURSOR, LR_DEFAULTSIZE, LR_SHARED,
};
use windows::{
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR},
    Win32::{
        Foundation::{
            BOOL, DV_E_TYMED, E_FAIL, E_NOINTERFACE, E_NOTIMPL, E_POINTER, HGLOBAL, HWND, POINT,
            S_FALSE, S_OK, DV_E_FORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
            DRAGDROP_S_USEDEFAULTCURSORS,
        },
        System::{
            Com::{
                IDataObject, IDataObject_Vtbl, IEnumFORMATETC, IEnumFORMATETC_Vtbl, FORMATETC,
                STGMEDIUM, DATADIR_GET, DVASPECT_CONTENT, TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
            Ole::{
                DoDragDrop, OleInitialize, OleUninitialize, IDropSource, IDropSource_Vtbl,
                DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
            },
            SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS},
        },
    },
};

/// True from the moment a drag is asked for until it has settled. The overlay stays up meanwhile.
static ACTIVE: AtomicBool = AtomicBool::new(false);
pub fn active() -> bool { ACTIVE.load(Ordering::SeqCst) }

// ── DRAG LOG (last-50 ring; attached to crash reports) ───────────────────
static DRAG_LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

fn drag_log(event: &str) {
    log_diag(event);
    if let Ok(mut log) = DRAG_LOG.lock() {
        log.push_back(event.to_string());
        while log.len() > 50 {
            log.pop_front();
        }
    }
}

/// Best-effort snapshot for crash reports (try_lock: never blocks a
/// panicking thread). Called by the process panic hook.
pub fn drag_log_snapshot_try() -> Option<Vec<String>> {
    DRAG_LOG.try_lock().ok().map(|log| log.iter().cloned().collect())
}

/// FFI boundary guard (R8): a Rust panic must never unwind across an
/// `extern "system"` frame into OLE (undefined behavior -> abort). Every
/// HRESULT-returning COM entry point funnels through here (-> E_FAIL).
/// Bodies are tail-expression style (no `return`) to fit the closure.
fn guard_hresult(label: &'static str, f: impl FnOnce() -> HRESULT + std::panic::UnwindSafe) -> HRESULT {
    match std::panic::catch_unwind(f) {
        Ok(hr) => hr,
        Err(_) => {
            drag_log(&format!("[NATIVE_DRAG] PANIC across FFI in {label} -> E_FAIL"));
            E_FAIL
        }
    }
}

// Win32 clipboard format ids (constant across sessions).
const CF_TEXT: u32 = 1;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;

/// v26-F2: per-drag served-format set for the drop-result line.
static SERVED_FORMATS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// Per-drag set of external (non-Carbon) top-level root HWNDs under the cursor
/// when a text payload format (`CF_UNICODETEXT`, `CF_TEXT`, or `HTML Format`)
/// was actually rendered via `GetData` / `GetDataHere`.
///
/// Tracking per-target HWNDs (instead of a drag-wide boolean) prevents Carbon's
/// own WebView2 (or any Chromium/Electron window crossed along the drag path)
/// from poisoning phantom-COPY detection when it calls `GetData(CF_UNICODETEXT)`
/// during `DragEnter` before the cursor ever reaches a GPUI window (Pebrel, Zed).
static SERVED_TEXT_TARGETS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// v26-F2: escaped preview of the first bytes for serve proof lines.
fn escape_preview(bytes: &[u8]) -> String {
    let mut s = String::new();
    for b in bytes.iter().take(48) {
        if *b == b'\r' {
            s.push_str("<CR>");
        } else if *b == b'\n' {
            s.push_str("<LF>");
        } else if (0x20..=0x7e).contains(b) {
            s.push(*b as char);
        } else {
            s.push_str(&format!("<{:02x}>", b));
        }
    }
    s
}

fn is_text_payload_format(cf: u32, cf_html: u32) -> bool {
    cf == CF_UNICODETEXT || cf == CF_TEXT || (cf_html != 0 && cf == cf_html)
}

fn current_external_cursor_root_hwnd() -> Option<isize> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hit = WindowFromPoint(pt);
        if hit.0.is_null() {
            return None;
        }
        let root = GetAncestor(hit, GA_ROOT);
        let top = if root.0.is_null() { hit } else { root };
        if top.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(top, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        // GPUI's Windows IDropTarget (`Zed::Window` — Pebrel, Seek, Zed, etc.)
        // ONLY inspects CF_HDROP and NEVER calls GetData for text formats. Any
        // GetData(CF_UNICODETEXT) arriving while the cursor has just crossed
        // onto a GPUI window is an in-flight async COM RPC peek from Carbon's
        // out-of-process WebView2 (`msedgewebview2.exe`) and must never mark
        // the GPUI window as having consumed text.
        if crate::paste::is_gpui_window(top) {
            return None;
        }
        Some(top.0 as isize)
    }
}

fn record_served_format(cf: u16, cf_html: u32) {
    if let Ok(mut s) = SERVED_FORMATS.lock() {
        if !s.contains(&cf) {
            s.push(cf);
        }
    }
    if is_text_payload_format(cf as u32, cf_html) {
        if let Some(root_raw) = current_external_cursor_root_hwnd() {
            if let Ok(mut targets) = SERVED_TEXT_TARGETS.lock() {
                if !targets.contains(&root_raw) {
                    targets.push(root_raw);
                }
            }
        }
    }
}

/// True when the specific drop target root HWND (`drop_root_raw`) actually
/// rendered a text payload format (`CF_UNICODETEXT`, `CF_TEXT`, or
/// `HTML Format`) via `GetData` / `GetDataHere`. Metadata-only reads (e.g.
/// `Preferred DropEffect` from `IDropTargetHelper`) and `DragEnter` peeks by
/// Carbon's own WebView2 or unrelated windows crossed along the drag path do
/// NOT count as consumption by `drop_root_raw`.
fn target_consumed_text_payload(served_text_targets: &[isize], drop_root_raw: isize) -> bool {
    drop_root_raw != 0 && served_text_targets.contains(&drop_root_raw)
}

/// True when the OLE drop target actually rendered a text payload format
/// (`CF_UNICODETEXT`, `CF_TEXT`, or `HTML Format`) via `GetData` / `GetDataHere`.
/// Metadata formats like `Preferred DropEffect` (often read by Windows'
/// `IDropTargetHelper` even when a target only supports `CF_HDROP`, such as
/// GPUI apps like Pebrel and Zed) do NOT count as text consumption.
#[cfg(test)]
fn served_any_text_payload(served: &[u16], cf_html: u32) -> bool {
    served
        .iter()
        .any(|&cf| is_text_payload_format(cf as u32, cf_html))
}

/// Decides whether Carbon's universal text drop-fallback should run after
/// `DoDragDrop` finishes. Triggers when the user intentionally released the
/// mouse (not Escape-cancelled) over an eligible target and EITHER:
/// 1. The target explicitly rejected text (`effect == DROPEFFECT_NONE`), OR
/// 2. The target returned a "phantom COPY" (`hr == DRAGDROP_S_DROP`,
///    `effect != DROPEFFECT_NONE`) without that target ever calling
///    `GetData`/`GetDataHere` for any text payload format — the exact behavior
///    of GPUI's Windows `IDropTarget` (`Zed::Window`, used by Pebrel, Zed, and
///    peer GPUI apps), whose `DragOver`/`Drop` unconditionally set
///    `DROPEFFECT_COPY` while only inspecting `CF_HDROP` in `DragEnter`.
fn should_trigger_text_drop_fallback(
    is_text_payload: bool,
    hr: HRESULT,
    effect: DROPEFFECT,
    target_consumed_text: bool,
    released_by_mouse_up: bool,
    cancelled_by_escape: bool,
) -> bool {
    if !is_text_payload || !released_by_mouse_up || cancelled_by_escape {
        return false;
    }
    effect == DROPEFFECT_NONE || (hr == DRAGDROP_S_DROP && !target_consumed_text)
}

/// v26-F2: serve-time structural proof. Unicode mediums must be even-
/// length with a trailing double NUL (astral-plane safe: checks units,
/// not chars); HTML mediums must re-validate. Mismatches log VIOLATIONs
/// (production-safe) and debug-assert in dev.
fn serve_proof(cf: u32, cf_html: u32, bytes: &[u8], h: HGLOBAL) {
    let size = unsafe { GlobalSize(h) };
    if cf == CF_UNICODETEXT {
        let even = bytes.len() % 2 == 0;
        let term = bytes.len() >= 2 && bytes[bytes.len() - 2..] == [0, 0];
        let ok = even && term && size == bytes.len();
        if !ok {
            drag_log(&format!(
                "[NATIVE_DRAG] VIOLATION: unicode medium malformed size={size} len={} (R4)",
                bytes.len()
            ));
        }
        debug_assert!(ok, "R4 unicode medium");
        drag_log(&format!(
            "[NATIVE_DRAG] GetData served cf=13 size={size} head='{}' tail=0000 (fresh hGlobal)",
            escape_preview(bytes)
        ));
    } else if cf == cf_html {
        let ok = validate_cf_html_payload(bytes);
        if !ok {
            drag_log(&format!(
                "[NATIVE_DRAG] VIOLATION: served HTML failed re-validation size={size} (R5)"
            ));
        }
        debug_assert!(ok, "R5 served HTML");
        let last = if bytes.is_empty() {
            "--".to_string()
        } else {
            format!("{:02x}", bytes[bytes.len() - 1])
        };
        drag_log(&format!(
            "[NATIVE_DRAG] GetData served cf={cf} size={size} head='{}' last={last} (fresh hGlobal)",
            escape_preview(bytes)
        ));
    } else {
        drag_log(&format!(
            "[NATIVE_DRAG] GetData served cf={cf} tymed=1 (fresh hGlobal)"
        ));
    }
    record_served_format(cf as u16, cf_html);
}

fn hr_failed(hr: HRESULT) -> bool {
    hr.0 < 0
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn register_format(name: &str) -> u32 {
    unsafe {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let id = RegisterClipboardFormatW(PCWSTR(wide.as_ptr()));
        // v34-F3: cache the name per session for readable drag logs.
        if let Ok(mut names) = FORMAT_NAMES.lock() {
            if !names.iter().any(|(known, _)| *known == id) {
                names.push((id, name.to_string()));
            }
        }
        id
    }
}

/// v34-F3: session cache of registered format names (F3 log readability).
/// Vec-backed (const-constructible); tiny cardinality, linear scan fine.
static FORMAT_NAMES: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());

/// Human-readable format name for drag logs: well-known ids literally,
/// registered ids from the session cache, anything else numeric.
fn format_name(cf: u32) -> String {
    match cf {
        CF_TEXT => "CF_TEXT".to_string(),
        CF_UNICODETEXT => "CF_UNICODETEXT".to_string(),
        CF_HDROP => "CF_HDROP".to_string(),
        _ => FORMAT_NAMES
            .lock()
            .ok()
            .and_then(|m| m.iter().find(|(id, _)| *id == cf).map(|(_, n)| n.clone()))
            .unwrap_or_else(|| format!("cf={cf}")),
    }
}

/// MOVEABLE block holding exactly the caller's bytes. Callers pre-append
/// terminators (R4); GlobalSize(medium) === bytes.len() always holds.
fn hglobal_from_bytes(bytes: &[u8]) -> windows::core::Result<HGLOBAL> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let ptr = GlobalLock(h);
        if ptr.is_null() {
            return Err(windows::core::Error::from_win32());
        }
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        }
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}

/// R4: UTF-16 bytes INCLUDING the two-zero-byte NUL terminator.
fn utf16_bytes(s: &str) -> Vec<u8> {
    let wide = wide_null(s);
    let mut out = Vec::with_capacity(wide.len() * 2);
    for w in wide {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

// ── Offered formats (R6: the agreed set, nothing else) ───────────────────

enum OfferData {
    Global(Vec<u8>),
}

struct Offer {
    cf_format: u32,
    tymed: u32,
    lindex: i32,
    data: OfferData,
}

impl Offer {
    fn fmtetc(&self) -> FORMATETC {
        FORMATETC {
            cfFormat: self.cf_format as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: self.lindex,
            tymed: self.tymed,
        }
    }
}

fn hdrop_bytes(paths: &[String]) -> Vec<u8> {
    // DROPFILES header: pFiles=20, pt=(0,0), fNC=0, fWide=1 (LE u32s),
    // then NUL-terminated UTF-16 paths + final double NUL.
    let mut out = vec![0u8; 20];
    out[0..4].copy_from_slice(&20u32.to_le_bytes());
    out[16..20].copy_from_slice(&1u32.to_le_bytes());
    for p in paths {
        out.extend_from_slice(&utf16_bytes(p));
    }
    out.extend_from_slice(&[0u8, 0u8]);
    out
}

// ── Temp-file staging (R7) ───────────────────────────────────────────────
// A terminal gets the path, and the agent running in it may read the file only once the message is
// sent, or again an hour later. So a dropped picture stays for a day.
// HDROP must point at a stable path for the whole modal loop, and web
// upload zones read the file ASYNCHRONOUSLY after the drop event. File clips reference real paths; only image clips
// (stored screenshots, extension-less names) are staged.

static DRAG_STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);
const STAGED_FOR: Duration = Duration::from_secs(24 * 3600);

struct StagedDrag {
    dir: std::path::PathBuf,
}

fn stage_image_temp(src: &str, clip_id: &str) -> std::io::Result<(StagedDrag, std::path::PathBuf)> {
    let n = DRAG_STAGE_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("CarbonDrag-{clip_id}-{n}"));
    std::fs::create_dir_all(&dir)?;
    let src_path = std::path::Path::new(src);
    let fname = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("clip-image");
    let mut staged = dir.join(fname);
    if staged.extension().is_none() {
        staged.set_extension("png");
    }
    std::fs::copy(src, &staged)?;
    drag_log(&format!(
        "[NATIVE_DRAG] staged temp copy '{}' ({} bytes)",
        staged.display(),
        staged.metadata().map(|m| m.len()).unwrap_or(0)
    ));
    Ok((StagedDrag { dir }, staged))
}

/// Clears what drags of more than a day ago left behind.
fn sweep_stale_staging(at: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(at) else { return 0 };
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > STAGED_FOR);
    let swept = entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("CarbonDrag-") && e.path().is_dir() && old(e) && std::fs::remove_dir_all(e.path()).is_ok()).count();
    if swept > 0 { drag_log(&format!("[NATIVE_DRAG] cleared {swept} old picture(s)")) }
    swept
}

/// v32-A1: single CF_HTML generator for drag offers. Emits Version:1.0
/// with byte-accurate offsets over the UTF-8 body, NUL-terminated.
fn build_cf_html_document(fragment: &str) -> String {
    let prefix = "<html><body>\r\n<!--StartFragment-->";
    let suffix = "<!--EndFragment-->\r\n</body></html>";
    // Header length from the formatter itself (zero values): the template
    // width can never drift from the emitted width again.
    let header_len = format!(
        "Version:1.0\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        0, 0, 0, 0
    )
    .len();
    let start_html = header_len;
    let start_fragment = start_html + prefix.len();
    let end_fragment = start_fragment + fragment.as_bytes().len();
    let end_html = end_fragment + suffix.len();
    let mut out = format!(
        "Version:1.0\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        start_html, end_html, start_fragment, end_fragment
    );
    out.push_str(prefix);
    out.push_str(fragment);
    out.push_str(suffix);
    out.push('\0');
    out
}

/// Minimal text escaper for generated fragments (plain text -> HTML).
fn escape_html_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// v34-F1: plain-text fragment shape — escaped lines joined with <br>
/// inside a single <div>. (No backslash-r literals: lines() splits
/// CRLF and LF uniformly.)
fn plain_text_fragment(text: &str) -> String {
    let escaped = escape_html_text(text);
    let lines: Vec<&str> = escaped.lines().collect();
    format!("<div>{}</div>", lines.join("<br>"))
}

/// v32-A1: resolve the HTML bytes to offer for a text-like clip, or None.
/// Links generate an anchor; stored full documents validate as-is;
/// anything else goes through the single generator. Validation failures
/// omit silently (malformed headers are why web zones ignore drops).
fn offer_html_bytes(kind: &str, text: &str, html_opt: Option<&str>, item_id: &str) -> Option<Vec<u8>> {
    let raw: Vec<u8> = match kind {
        "link" => build_cf_html_document(&format!("<a href=\"{text}\">{text}</a>")).into_bytes(),
        _ => match html_opt {
            Some(h) if h.starts_with("Version:") => {
                let mut b = h.as_bytes().to_vec();
                if b.last() != Some(&0) {
                    b.push(0);
                }
                b
            }
            Some(h) => build_cf_html_document(h).into_bytes(),
            // v34-F1: text/code/link/rich without stored HTML generate
            // from the clip text (div/br shape); email stays duo.
            None => {
                if matches!(kind, "text" | "code" | "link" | "rich_text" | "color") {
                    build_cf_html_document(&plain_text_fragment(text)).into_bytes()
                } else {
                    return None;
                }
            }
        },
    };
    if validate_cf_html_payload(&raw) {
        Some(raw)
    } else {
        drag_log(&format!(
            "[NATIVE_DRAG] CF_HTML failed validation for id='{item_id}' kind='{kind}' — omitted (v32-A1)"
        ));
        None
    }
}

/// v31-F2.2: structural CF_HTML validation (same checks as the R5 harness
/// parse). Rich clips offer HTML only when the wrapped payload passes;
/// otherwise it is omitted silently — a malformed header is why web zones
/// ignore drops (R5).
fn validate_cf_html_payload(payload: &[u8]) -> bool {
    if payload.last() != Some(&0) {
        return false;
    }
    let text = match std::str::from_utf8(&payload[..payload.len() - 1]) {
        Ok(t) => t,
        Err(_) => return false,
    };
    let num = |k: &str| -> Option<usize> {
        text.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l[k.len()..].trim().parse().ok())
    };
    let (sh, eh, sf, ef) = match (num("StartHTML:"), num("EndHTML:"), num("StartFragment:"), num("EndFragment:")) {
        (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
        _ => return false,
    };
    let raw = text.as_bytes();
    if !(sh < sf && sf < ef && ef <= eh && eh <= raw.len()) {
        return false;
    }
    std::str::from_utf8(&raw[sf..ef]).is_ok()
}

/// R6: the agreed format set per clip type — and nothing else. Returns the
/// offers plus the staging guard (kept alive through DoDragDrop).
fn build_offers(
    item: &ClipItem,
    cf_html: u32,
    cf_drop_effect: u32,
) -> (Vec<Offer>, Option<StagedDrag>) {
    let mut offers = Vec::new();
    let kind = item.content_type.as_str();

    // Text-like clips: UNICODETEXT (+TEXT). v26-F1 decisive minimal sets:
    // text/code/link offer unicode+text+DropEffect ONLY (no HTML — web
    // composers take the HTML and insert nothing); email keeps stored
    // HTML (mail acceptance); rich offers validated HTML only.
    if matches!(kind, "text" | "code" | "link" | "email" | "rich_text" | "color") {
        let text = item.text_content.clone().unwrap_or_else(|| item.title.clone());
        offers.push(Offer {
            cf_format: CF_UNICODETEXT,
            tymed: TYMED_HGLOBAL.0 as u32,
            lindex: -1,
            data: OfferData::Global(utf16_bytes(&text)),
        });
        offers.push(Offer {
            cf_format: CF_TEXT,
            tymed: TYMED_HGLOBAL.0 as u32,
            lindex: -1,
            data: OfferData::Global(text.bytes().chain(std::iter::once(0)).collect()),
        });
        if kind == "email" {
            // Email keeps stored HTML when present (mail acceptance).
            if let Some(bytes) = offer_html_bytes(kind, &text, item.html_content.as_deref(), &item.id) {
                offers.push(Offer {
                    cf_format: cf_html,
                    tymed: TYMED_HGLOBAL.0 as u32,
                    lindex: -1,
                    data: OfferData::Global(bytes),
                });
            }
        } else if kind == "rich_text" {
            if let Some(bytes) = offer_html_bytes(kind, &text, item.html_content.as_deref(), &item.id) {
                offers.push(Offer {
                    cf_format: cf_html,
                    tymed: TYMED_HGLOBAL.0 as u32,
                    lindex: -1,
                    data: OfferData::Global(bytes),
                });
            }
        }
        // v26-F1: Preferred DropEffect COPY hint on text/code/link/rich
        // drags (helps targets show the drop affordance). Email keeps its
        // exact set; image/file handled below.
        if matches!(kind, "text" | "code" | "link" | "rich_text" | "color") {
            offers.push(Offer {
                cf_format: cf_drop_effect,
                tymed: TYMED_HGLOBAL.0 as u32,
                lindex: -1,
                data: OfferData::Global(DROPEFFECT_COPY.0.to_le_bytes().to_vec()),
            });
        }
        return (offers, None);
    }

    // Image clips (v26-F1): HDROP over the staged temp copy + UNICODETEXT
    // path (consoles/terminals) + Preferred DropEffect.
    if kind == "image" {
        if let Some(ref path) = item.image_path {
            if std::path::Path::new(path).exists() {
                match stage_image_temp(path, &item.id) {
                    Ok((guard, staged_path)) => {
                        let ps = staged_path.to_string_lossy().into_owned();
                        offers.push(Offer {
                            cf_format: CF_HDROP,
                            tymed: TYMED_HGLOBAL.0 as u32,
                            lindex: -1,
                            data: OfferData::Global(hdrop_bytes(std::slice::from_ref(&ps))),
                        });
                        offers.push(Offer {
                            cf_format: CF_UNICODETEXT,
                            tymed: TYMED_HGLOBAL.0 as u32,
                            lindex: -1,
                            data: OfferData::Global(utf16_bytes(&ps)),
                        });
                        offers.push(Offer {
                            cf_format: cf_drop_effect,
                            tymed: TYMED_HGLOBAL.0 as u32,
                            lindex: -1,
                            data: OfferData::Global(DROPEFFECT_COPY.0.to_le_bytes().to_vec()),
                        });
                        return (offers, Some(guard));
                    }
                    Err(e) => {
                        drag_log(&format!(
                            "[NATIVE_DRAG] staging failed for '{path}': {e} — text fallback"
                        ));
                    }
                }
            } else {
                drag_log(&format!(
                    "[NATIVE_DRAG] image file missing, file formats skipped: {path}"
                ));
            }
        }
    }

    // File clips (v26-F1): HDROP over the live paths + UNICODETEXT paths
    // (consoles/terminals paste path text) + Preferred DropEffect.
    if kind == "file" {
        if let Some(ref json) = item.file_paths {
            if let Ok(paths) = serde_json::from_str::<Vec<String>>(json) {
                let live: Vec<String> = paths
                    .into_iter()
                    .filter(|p| std::path::Path::new(p).exists())
                    .collect();
                if !live.is_empty() {
                    offers.push(Offer {
                        cf_format: CF_HDROP,
                        tymed: TYMED_HGLOBAL.0 as u32,
                        lindex: -1,
                        data: OfferData::Global(hdrop_bytes(&live)),
                    });
                    offers.push(Offer {
                        cf_format: CF_UNICODETEXT,
                        tymed: TYMED_HGLOBAL.0 as u32,
                        lindex: -1,
                        data: OfferData::Global(utf16_bytes(&live.join("\r\n"))),
                    });
                    offers.push(Offer {
                        cf_format: cf_drop_effect,
                        tymed: TYMED_HGLOBAL.0 as u32,
                        lindex: -1,
                        data: OfferData::Global(DROPEFFECT_COPY.0.to_le_bytes().to_vec()),
                    });
                    return (offers, None);
                }
            }
        }
    }

    // Fallback (color/unknown): title/text as unicode + ANSI. Never
    // custom-only: R6 forbids offering solely unconsumed flavors.
    let text = item.text_content.clone().unwrap_or_else(|| item.title.clone());
    offers.push(Offer {
        cf_format: CF_UNICODETEXT,
        tymed: TYMED_HGLOBAL.0 as u32,
        lindex: -1,
        data: OfferData::Global(utf16_bytes(&text)),
    });
    offers.push(Offer {
        cf_format: CF_TEXT,
        tymed: TYMED_HGLOBAL.0 as u32,
        lindex: -1,
        data: OfferData::Global(text.bytes().chain(std::iter::once(0)).collect()),
    });
    (offers, None)
}

// ── Hand-rolled COM plumbing ─────────────────────────────────────────────
// One IUnknown triple per object type (unique fn names via the macro).
// QI answers exactly IUnknown + the object's own IID (R2: anything else is
// E_NOINTERFACE); refcounting is additive; AddRef/Release are infallible
// arithmetic (no guard needed — no panic paths).

macro_rules! com_unknown {
    ($t:ty, $qi:ident, $add:ident, $rel:ident, [$($iid:expr),*]) => {
        unsafe extern "system" fn $qi(
            this: *mut std::ffi::c_void,
            riid: *const GUID,
            ppv: *mut *mut std::ffi::c_void,
        ) -> HRESULT {
            guard_hresult(stringify!($qi), || unsafe {
                if this.is_null() || ppv.is_null() || riid.is_null() {
                    E_POINTER
                } else {
                    let want = &*riid;
                    let ok = *want == IUnknown::IID $(|| *want == $iid)*;
                    if !ok {
                        *ppv = std::ptr::null_mut();
                        E_NOINTERFACE
                    } else {
                        let o = &*(this as *const $t);
                        o.refs.fetch_add(1, Ordering::SeqCst);
                        *ppv = this;
                        S_OK
                    }
                }
            })
        }
        unsafe extern "system" fn $add(this: *mut std::ffi::c_void) -> u32 {
            unsafe { (&*(this as *const $t)).refs.fetch_add(1, Ordering::SeqCst) + 1 }
        }
        unsafe extern "system" fn $rel(this: *mut std::ffi::c_void) -> u32 {
            unsafe {
                let prev = (&*(this as *const $t)).refs.fetch_sub(1, Ordering::SeqCst);
                if prev == 1 {
                    drop(Box::from_raw(this as *mut $t));
                    0
                } else {
                    prev - 1
                }
            }
        }
    };
}

// ── COM: format enumerator (R1) ──────────────────────────────────────────

#[repr(C)]
struct FormatEnumerator {
    vtbl: *const IEnumFORMATETC_Vtbl,
    refs: AtomicU32,
    formats: Vec<FORMATETC>,
    pos: Mutex<usize>,
}

com_unknown!(FormatEnumerator, fmt_qi, fmt_add, fmt_rel, [IEnumFORMATETC::IID]);

unsafe extern "system" fn fmt_next(
    this: *mut std::ffi::c_void,
    celt: u32,
    rgelt: *mut FORMATETC,
    pceltfetched: *mut u32,
) -> HRESULT {
    guard_hresult("fmt_next", || unsafe {
        if this.is_null() || (celt > 0 && rgelt.is_null()) {
            E_POINTER
        } else {
            let o = &*(this as *const FormatEnumerator);
            match o.pos.lock() {
                Err(_) => HRESULT::from_win32(5),
                Ok(mut pos) => {
                    let mut fetched = 0u32;
                    while fetched < celt && *pos < o.formats.len() {
                        *rgelt.add(fetched as usize) = o.formats[*pos];
                        *pos += 1;
                        fetched += 1;
                    }
                    if !pceltfetched.is_null() {
                        *pceltfetched = fetched;
                    }
                    // R1: S_OK per item, S_FALSE exactly at end.
                    if fetched == celt {
                        S_OK
                    } else {
                        S_FALSE
                    }
                }
            }
        }
    })
}

unsafe extern "system" fn fmt_skip(this: *mut std::ffi::c_void, celt: u32) -> HRESULT {
    guard_hresult("fmt_skip", || unsafe {
        if this.is_null() {
            E_POINTER
        } else {
            let o = &*(this as *const FormatEnumerator);
            match o.pos.lock() {
                Err(_) => HRESULT::from_win32(5),
                Ok(mut pos) => {
                    *pos = (*pos + celt as usize).min(o.formats.len());
                    if *pos >= o.formats.len() {
                        S_FALSE
                    } else {
                        S_OK
                    }
                }
            }
        }
    })
}

unsafe extern "system" fn fmt_reset(this: *mut std::ffi::c_void) -> HRESULT {
    guard_hresult("fmt_reset", || unsafe {
        if this.is_null() {
            E_POINTER
        } else {
            let o = &*(this as *const FormatEnumerator);
            match o.pos.lock() {
                Ok(mut pos) => {
                    *pos = 0;
                    S_OK
                }
                Err(_) => HRESULT::from_win32(5),
            }
        }
    })
}

unsafe extern "system" fn fmt_clone(
    this: *mut std::ffi::c_void,
    out: *mut *mut std::ffi::c_void,
) -> HRESULT {
    guard_hresult("fmt_clone", || unsafe {
        if this.is_null() || out.is_null() {
            E_POINTER
        } else {
            let o = &*(this as *const FormatEnumerator);
            match o.pos.lock() {
                Err(_) => HRESULT::from_win32(5),
                Ok(guard) => {
                    let pos = *guard;
                    let boxed = Box::new(FormatEnumerator {
                        vtbl: &FORMATENUM_VTBL,
                        refs: AtomicU32::new(1),
                        formats: o.formats.clone(),
                        pos: Mutex::new(pos),
                    });
                    *out = Box::into_raw(boxed) as *mut std::ffi::c_void;
                    S_OK
                }
            }
        }
    })
}

static FORMATENUM_VTBL: IEnumFORMATETC_Vtbl = IEnumFORMATETC_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: fmt_qi,
        AddRef: fmt_add,
        Release: fmt_rel,
    },
    Next: fmt_next,
    Skip: fmt_skip,
    Reset: fmt_reset,
    Clone: fmt_clone,
};

// ── COM: drop source (R8) ────────────────────────────────────────────────

#[repr(C)]
struct ClipDropSource {
    vtbl: *const IDropSource_Vtbl,
    refs: AtomicU32,
    allow_text_fallback: bool,
    /// Files and pictures: a terminal that refuses them gets the path instead.
    files: bool,
    cancelled_by_escape: Arc<AtomicBool>,
    released_by_mouse_up: Arc<AtomicBool>,
    /// Lock-free single-entry cache for `src_feedback` so hovering across the
    /// same window never repeats `OpenProcess` / `GetClassNameW` per mouse move.
    last_feedback_root: AtomicIsize,
    last_feedback_allow: AtomicBool,
    /// The window the last answer came from, and whether it was a yes.
    answered: AtomicIsize,
    willing: AtomicBool,
    let_go: Mutex<Option<std::time::Instant>>,
}

com_unknown!(ClipDropSource, src_qi, src_add, src_rel, [IDropSource::IID]);

/// How long a window may take to say yes after the button came up.
const GRACE: Duration = Duration::from_millis(350);
impl ClipDropSource {
    /// A flick lets go before the window under it has answered: a browser asks its page first, and says no
    /// until the page has spoken. The drag then goes on for a moment, with the pointer held where it is.
    fn waits(&self) -> bool {
        if !ACTIVE.load(Ordering::SeqCst) { return false }
        let mut since = self.let_go.lock().unwrap_or_else(|e| e.into_inner());
        let root = root_at(pointer());
        let answered = self.answered.load(Ordering::SeqCst) == root.0 as isize;
        // Where the text is pasted instead, the answer doesn't matter.
        let done = ours(root) || answered && self.willing.load(Ordering::SeqCst) || self.allow_text_fallback && crate::paste::should_use_text_drop_fallback(root)
            || !crate::paste::is_external_drop_fallback_window(root) || since.is_some_and(|t| t.elapsed() > GRACE);
        if !done && since.is_none() { *since = Some(std::time::Instant::now()); hold_pointer(true) }
        if done && let Some(t) = *since { drag_log(&format!("[NATIVE_DRAG] let go early: waited {} ms, willing={}", t.elapsed().as_millis(), self.willing.load(Ordering::SeqCst))) }
        !done
    }
}
/// Whether what this window refuses is pasted into it. The path of a file is only of use to a terminal.
fn pasted_into(h: HWND, files: bool) -> bool { crate::paste::should_use_text_drop_fallback(h) && (!files || crate::paste::is_terminal_or_agent_host_window(root_of(h))) }
fn root_of(h: HWND) -> HWND { let root = unsafe { GetAncestor(h, GA_ROOT) }; if root.0.is_null() { h } else { root } }
fn hold_pointer(on: bool) {
    let p = pointer();
    let _ = unsafe { ClipCursor(on.then_some(&RECT { left: p.x, top: p.y, right: p.x + 1, bottom: p.y + 1 } as *const RECT)) };
}

// R8: exactly S_OK / DRAGDROP_S_CANCEL / DRAGDROP_S_DROP — Esc cancels,
// released buttons drop, held buttons continue. Nothing else, ever.
unsafe extern "system" fn src_query_continue(
    this: *mut std::ffi::c_void,
    fescapepressed: BOOL,
    grfkeystate: MODIFIERKEYS_FLAGS,
) -> HRESULT {
    guard_hresult("src_query_continue", || {
        clear_margins(pointer());
        if fescapepressed.as_bool() {
            if !this.is_null() {
                let src = unsafe { &*(this as *const ClipDropSource) };
                src.cancelled_by_escape.store(true, Ordering::SeqCst);
            }
            DRAGDROP_S_CANCEL
        } else if grfkeystate.0 & (MK_LBUTTON.0 | MK_RBUTTON.0) == 0 {
            if !this.is_null() {
                let src = unsafe { &*(this as *const ClipDropSource) };
                src.released_by_mouse_up.store(true, Ordering::SeqCst);
                if src.waits() { return S_OK }
            }
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    })
}

/// Loads and caches Windows' native OLE `DROPEFFECT_COPY` drag cursor (arrow +
/// small drag square + `+` badge, resource ID 3 inside `ole32.dll`) so fallback
/// drop targets (Orca, Windows Terminal, OpenCode, Codex, etc.) display the
/// exact same visual drag affordance as native OLE COPY targets (Pebrel, Chrome,
/// Notepad). Falls back to `IDC_ARROW` if the resource cannot be loaded.
fn fallback_copy_cursor() -> HCURSOR {
    static CACHED: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let raw = *CACHED.get_or_init(|| unsafe {
        let ole_name = wide_null("ole32.dll");
        if let Ok(hmod) = GetModuleHandleW(PCWSTR(ole_name.as_ptr())) {
            // ole32.dll RT_GROUP_CURSOR resource ID 3 = standard OLE COPY cursor
            // (arrow + small drag square + '+' badge). LR_SHARED + LR_DEFAULTSIZE
            // respects system cursor DPI/size without allocating per call.
            if let Ok(handle) = LoadImageW(
                hmod,
                PCWSTR(3usize as *const u16),
                IMAGE_CURSOR,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) {
                if !handle.0.is_null() {
                    return handle.0 as isize;
                }
            }
        }
        LoadCursorW(None, IDC_ARROW)
            .map(|c| c.0 as isize)
            .unwrap_or(0)
    });
    HCURSOR(raw as *mut std::ffi::c_void)
}

unsafe extern "system" fn src_feedback(this: *mut std::ffi::c_void, dweffect: DROPEFFECT) -> HRESULT {
    guard_hresult("src_feedback", || {
        let ours = over_self();
        follow(ours);
        if !this.is_null() {
            let src = unsafe { &*(this as *const ClipDropSource) };
            src.answered.store(root_at(pointer()).0 as isize, Ordering::SeqCst);
            src.willing.store(dweffect != DROPEFFECT_NONE, Ordering::SeqCst);
        }
        if this.is_null() || dweffect != DROPEFFECT_NONE { return DRAGDROP_S_USEDEFAULTCURSORS }
        let src = unsafe { &*(this as *const ClipDropSource) };
        // Over Carbon itself nothing is refused, there is just nothing to do yet.
        if ours {
            unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default()) };
            return S_OK;
        }
        if !src.allow_text_fallback && !src.files { return DRAGDROP_S_USEDEFAULTCURSORS }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() { return DRAGDROP_S_USEDEFAULTCURSORS }
        let hit = unsafe { WindowFromPoint(pt) };
        let root = unsafe { GetAncestor(hit, GA_ROOT) };
        let root = if root.0.is_null() { hit } else { root }.0 as isize;
        if root == 0 { return DRAGDROP_S_USEDEFAULTCURSORS }
        if src.last_feedback_root.load(Ordering::Relaxed) != root {
            src.last_feedback_allow.store(pasted_into(hit, src.files), Ordering::Relaxed);
            src.last_feedback_root.store(root, Ordering::Relaxed);
        }
        let cur = fallback_copy_cursor();
        if !src.last_feedback_allow.load(Ordering::Relaxed) || cur.0.is_null() { return DRAGDROP_S_USEDEFAULTCURSORS }
        unsafe { SetCursor(cur) };
        S_OK
    })
}

static DROPSOURCE_VTBL: IDropSource_Vtbl = IDropSource_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: src_qi,
        AddRef: src_add,
        Release: src_rel,
    },
    QueryContinueDrag: src_query_continue,
    GiveFeedback: src_feedback,
};

// ── COM: data object (R2/R3) ─────────────────────────────────────────────

#[repr(C)]
struct ClipDataObject {
    vtbl: *const IDataObject_Vtbl,
    refs: AtomicU32,
    offers: Vec<Offer>,
    /// v31-F1: per-drag queried-format history (cfFormat values). Web /
    /// shell consumers announce themselves by querying file-capable
    /// formats first (CF_HTML, Chromium custom MIME, FileGroupDescriptorW).
    queried: Mutex<std::collections::HashSet<u16>>,
    /// v31-F1: true for image/file clips — their text payload is gated.
    gate_text: bool,
    /// Dynamic ids for the gate signals (registered per drag session).
    cf_html: u32,
    cf_chromium_mime: u32,
    cf_file_group: u32,
}

com_unknown!(ClipDataObject, data_qi, data_add, data_rel, [IDataObject::IID]);

impl ClipDataObject {
    unsafe fn this<'a>(this: *mut std::ffi::c_void) -> &'a Self {
        &*(this as *const Self)
    }

    /// Exact match on (format, tymed, lindex) per R2.
    fn find(&self, fmt: &FORMATETC) -> Option<&Offer> {
        self.offers.iter().find(|o| {
            o.cf_format as u16 == fmt.cfFormat && o.tymed == fmt.tymed && o.lindex == fmt.lindex
        })
    }

    /// Right format (+lindex), wrong medium — R2 answers DV_E_TYMED.
    fn find_format_only(&self, fmt: &FORMATETC) -> bool {
        self.offers
            .iter()
            .any(|o| o.cf_format as u16 == fmt.cfFormat && o.lindex == fmt.lindex)
    }

    /// v31-F1: record a query in the per-drag history (best-effort).
    fn note_queried(&self, cf: u16) {
        if let Ok(mut q) = self.queried.lock() {
            q.insert(cf);
        }
    }

    /// v31-F1.2: a file-capable consumer announced itself when the history
    /// already holds CF_HTML, the Chromium custom MIME format, or
    /// FileGroupDescriptorW. Such targets consume HDROP and derive/attach
    /// files — handing them path text double-inserts (S1).
    fn file_capable_consumer(&self) -> bool {
        match self.queried.lock() {
            Err(_) => false,
            Ok(q) => {
                q.contains(&(self.cf_html as u16))
                    || q.contains(&(self.cf_chromium_mime as u16))
                    || q.contains(&(self.cf_file_group as u16))
            }
        }
    }

    /// v31-F1.4 escape hatch: Shift physically held forces the text
    /// payload even for file-capable targets.
    fn shift_forces_text() -> bool {
        unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 }
    }

    fn list_kinds(&self) -> String {
        self.offers
            .iter()
            .map(|o| format!("cf={} tymed={} idx={}", o.cf_format, o.tymed, o.lindex))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// R3: every call allocates a FRESH HGLOBAL; ownership transfers to the
/// caller with the return. The source never frees or caches it.
fn fill_medium(offer: &Offer) -> windows::core::Result<STGMEDIUM> {
    unsafe {
        let OfferData::Global(bytes) = &offer.data;
        let h = hglobal_from_bytes(bytes)?;
        let mut medium: STGMEDIUM = std::mem::zeroed();
        medium.tymed = TYMED_HGLOBAL.0 as u32;
        medium.u.hGlobal = h;
        Ok(medium)
    }
}

unsafe extern "system" fn data_getdata(
    this: *mut std::ffi::c_void,
    pformatetcin: *const FORMATETC,
    pmedium: *mut STGMEDIUM,
) -> HRESULT {
    guard_hresult("data_getdata", || unsafe {
        if this.is_null() || pformatetcin.is_null() || pmedium.is_null() {
            E_POINTER
        } else {
            let o = ClipDataObject::this(this);
            let fmt = &*pformatetcin;
            if over_self() { return DV_E_FORMATETC }
            o.note_queried(fmt.cfFormat);
            // v31-F1.2: gated text refusal for image/file clips facing a
            // file-capable consumer. Text-only targets and consoles never
            // trigger the gate (F1.3): they query text first or derive the
            // path from HDROP without touching CF_HTML.
            if o.gate_text
                && (fmt.cfFormat as u32 == CF_UNICODETEXT || fmt.cfFormat as u32 == CF_TEXT)
                && o.file_capable_consumer()
            {
                if ClipDataObject::shift_forces_text() {
                    drag_log(&format!(
                        "[NATIVE_DRAG] GetData text FORCED by Shift hatch cf={} (gate bypassed, F1.4)",
                        fmt.cfFormat
                    ));
                } else {
                    drag_log(&format!(
                        "[NATIVE_DRAG] GetData text REFUSED cf={} (query-history gate F1.2: consumer takes files)",
                        fmt.cfFormat
                    ));
                    return DV_E_FORMATETC;
                }
            }
            match o.find(fmt) {
                Some(offer) => match fill_medium(offer) {
                    Ok(medium) => {
                        // v26-F2: payload proof BEFORE ownership transfers.
                        let OfferData::Global(bytes) = &offer.data;
                        serve_proof(fmt.cfFormat as u32, o.cf_html, bytes, medium.u.hGlobal);
                        *pmedium = medium;
                        S_OK
                    }
                    Err(_) => HRESULT::from_win32(8),
                },
                None if o.find_format_only(fmt) => {
                    drag_log(&format!(
                        "[NATIVE_DRAG] GetData DV_E_TYMED cf={} tymed={} (offered: {})",
                        fmt.cfFormat,
                        fmt.tymed,
                        o.list_kinds()
                    ));
                    DV_E_TYMED
                }
                None => {
                    drag_log(&format!(
                        "[NATIVE_DRAG] GetData queried-vs-offered MISS cf={} tymed={} idx={} (offered: {})",
                        fmt.cfFormat,
                        fmt.tymed,
                        fmt.lindex,
                        o.list_kinds()
                    ));
                    DV_E_FORMATETC
                }
            }
        }
    })
}

/// R3: fill the CALLER's medium in place — ownership never moves. Requires
/// a caller-allocated HGLOBAL big enough for the offer bytes.
unsafe extern "system" fn data_getdata_here(
    this: *mut std::ffi::c_void,
    pformatetc: *const FORMATETC,
    pmedium: *mut STGMEDIUM,
) -> HRESULT {
    guard_hresult("data_getdata_here", || unsafe {
        if this.is_null() || pformatetc.is_null() || pmedium.is_null() {
            E_POINTER
        } else {
            let o = ClipDataObject::this(this);
            let fmt = &*pformatetc;
            let med = &mut *pmedium;
            match o.find(fmt) {
                None if o.find_format_only(fmt) => DV_E_TYMED,
                None => DV_E_FORMATETC,
                Some(offer) => {
                    if med.tymed != TYMED_HGLOBAL.0 as u32 || med.u.hGlobal.0.is_null() {
                        return DV_E_TYMED;
                    }
                    let OfferData::Global(bytes) = &offer.data;
                    let room = windows::Win32::System::Memory::GlobalSize(med.u.hGlobal);
                    if room < bytes.len() {
                        return E_FAIL;
                    }
                    let ptr = GlobalLock(med.u.hGlobal);
                    if ptr.is_null() {
                        return E_FAIL;
                    }
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
                    let _ = GlobalUnlock(med.u.hGlobal);
                    record_served_format(fmt.cfFormat, o.cf_html);
                    S_OK
                }
            }
        }
    })
}

/// R2: S_OK for supported (tymed exact), DV_E_TYMED for right format /
/// wrong medium, DV_E_FORMATETC otherwise. Never S_OK-with-empty.
unsafe extern "system" fn data_query(
    this: *mut std::ffi::c_void,
    pformatetc: *const FORMATETC,
) -> HRESULT {
    guard_hresult("data_query", || unsafe {
        if this.is_null() || pformatetc.is_null() {
            E_POINTER
        } else {
            let o = ClipDataObject::this(this);
            let fmt = &*pformatetc;
            if over_self() { return DV_E_FORMATETC }
            o.note_queried(fmt.cfFormat);
            let hr = if o.find(fmt).is_some() {
                S_OK
            } else if o.find_format_only(fmt) {
                DV_E_TYMED
            } else {
                DV_E_FORMATETC
            };
            drag_log(&format!(
                "[NATIVE_DRAG] QueryGetData cf={} tymed={} idx={} -> {hr:?}",
                fmt.cfFormat, fmt.tymed, fmt.lindex
            ));
            hr
        }
    })
}

unsafe extern "system" fn data_notimpl_2b(
    _this: *mut std::ffi::c_void,
    _a: *const FORMATETC,
    _b: *mut FORMATETC,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn data_setdata(
    _this: *mut std::ffi::c_void,
    _a: *const FORMATETC,
    _b: *const STGMEDIUM,
    _c: BOOL,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn data_enum(
    this: *mut std::ffi::c_void,
    dwdirection: u32,
    out: *mut *mut std::ffi::c_void,
) -> HRESULT {
    // R1: DATADIR_GET only; drag sources never accept SetData enumeration.
    if dwdirection != DATADIR_GET.0 as u32 {
        return E_NOTIMPL;
    }
    guard_hresult("data_enum", || unsafe {
        if this.is_null() || out.is_null() {
            E_POINTER
        } else {
            let o = ClipDataObject::this(this);
            let boxed = Box::new(FormatEnumerator {
                vtbl: &FORMATENUM_VTBL,
                refs: AtomicU32::new(1),
                formats: o.offers.iter().map(Offer::fmtetc).collect(),
                pos: Mutex::new(0),
            });
            *out = Box::into_raw(boxed) as *mut std::ffi::c_void;
            S_OK
        }
    })
}

unsafe extern "system" fn data_notimpl_4(
    _this: *mut std::ffi::c_void,
    _a: *const FORMATETC,
    _b: u32,
    _c: *mut std::ffi::c_void,
    _d: *mut u32,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn data_notimpl_1u(
    _this: *mut std::ffi::c_void,
    _a: u32,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn data_notimpl_0out(
    _this: *mut std::ffi::c_void,
    _out: *mut *mut std::ffi::c_void,
) -> HRESULT {
    E_NOTIMPL
}

static DATAOBJECT_VTBL: IDataObject_Vtbl = IDataObject_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: data_qi,
        AddRef: data_add,
        Release: data_rel,
    },
    GetData: data_getdata,
    GetDataHere: data_getdata_here,
    QueryGetData: data_query,
    GetCanonicalFormatEtc: data_notimpl_2b,
    SetData: data_setdata,
    EnumFormatEtc: data_enum,
    DAdvise: data_notimpl_4,
    DUnadvise: data_notimpl_1u,
    EnumDAdvise: data_notimpl_0out,
};

fn new_data_object(
    offers: Vec<Offer>,
    gate_text: bool,
    cf_html: u32,
    cf_chromium_mime: u32,
    cf_file_group: u32,
) -> IDataObject {
    let boxed = Box::new(ClipDataObject {
        vtbl: &DATAOBJECT_VTBL,
        refs: AtomicU32::new(1),
        offers,
        queried: Mutex::new(std::collections::HashSet::new()),
        gate_text,
        cf_html,
        cf_chromium_mime,
        cf_file_group,
    });
    unsafe { IDataObject::from_raw(Box::into_raw(boxed) as *mut std::ffi::c_void) }
}

#[cfg(test)]
fn new_drop_source() -> IDropSource {
    new_drop_source_with_fallback(false, false).0
}

fn new_drop_source_with_fallback(
    allow_text_fallback: bool,
    files: bool,
) -> (IDropSource, Arc<AtomicBool>, Arc<AtomicBool>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    let released = Arc::new(AtomicBool::new(false));
    let boxed = Box::new(ClipDropSource {
        vtbl: &DROPSOURCE_VTBL,
        refs: AtomicU32::new(1),
        allow_text_fallback,
        files,
        cancelled_by_escape: Arc::clone(&cancelled),
        released_by_mouse_up: Arc::clone(&released),
        last_feedback_root: AtomicIsize::new(0),
        last_feedback_allow: AtomicBool::new(false),
        answered: AtomicIsize::new(0),
        willing: AtomicBool::new(false),
        let_go: Mutex::new(None),
    });
    let source = unsafe { IDropSource::from_raw(Box::into_raw(boxed) as *mut std::ffi::c_void) };
    (source, cancelled, released)
}

// ── Carbon's side of a drag ──────────────────────────────────────────────

use windows::Win32::{
    Foundation::{COLORREF, LPARAM, LRESULT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CLIP_DEFAULT_PRECIS,
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_NOPREFIX,
        DT_SINGLELINE, DeleteDC, DeleteObject, DrawTextW, GdiFlush, OUT_DEFAULT_PRECIS, ScreenToClient, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::GetCapture,
        WindowsAndMessaging::{
            ClipCursor, CreateWindowExW, DefWindowProcW, EnumThreadWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, IsZoomed, SetWindowLongPtrW, HWND_MESSAGE, HWND_TOPMOST, PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SendMessageW, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_APP, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
};
use windows::core::w;

/// One drag, as the interface asks for it.
pub struct Drag {
    pub clips: Vec<ClipItem>,
    /// Shown beside the pointer.
    pub label: String,
    pub dark: bool,
    /// Whether web fields should let go of the dropped text's highlight.
    pub deselect: bool,
    /// The interface draws the clip itself while the pointer is over its window, and takes drops there.
    pub inside: bool,
    /// The clear edge around each of Carbon's windows, where only the shadow is: sides, top, bottom, in points.
    pub margin: [f32; 3],
    /// Told on the interface's own thread once the drop has settled.
    pub settled: Box<dyn FnOnce(Settled) + Send>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    /// Another app has the clip, or is about to.
    pub taken: bool,
}

static WAITING: Mutex<Option<Drag>> = Mutex::new(None);
/// A window without a face. Its messages are how a drag begins outside of Rune's own turn.
static DOOR: AtomicIsize = AtomicIsize::new(0);
/// The window the drag came from, and whether it shows the clip itself.
static SOURCE: AtomicIsize = AtomicIsize::new(0);
static INSIDE: AtomicBool = AtomicBool::new(false);
/// Where that window last heard the pointer was.
static TOLD: Mutex<(i32, i32)> = Mutex::new((0, 0));
const BEGIN: u32 = WM_APP + 0x51;
/// Far from every screen: the pointer has left the window.
const AWAY: (i32, i32) = (-30000, -30000);

/// Called once on the interface's thread, before the first drag.
pub fn ready() {
    if DOOR.load(Ordering::SeqCst) != 0 { return }
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(door), lpszClassName: w!("CarbonDrag"), ..Default::default() };
        RegisterClassW(&class);
        match CreateWindowExW(Default::default(), w!("CarbonDrag"), w!(""), Default::default(), 0, 0, 0, 0, HWND_MESSAGE, None, None, None) {
            Ok(h) => DOOR.store(h.0 as isize, Ordering::SeqCst),
            Err(e) => drag_log(&format!("[NATIVE_DRAG] no window to begin drags from: {e}")),
        }
    }
}

/// Starts dragging as soon as the interface's turn is over. False while another drag is running.
pub fn begin(d: Drag) -> bool {
    let door = DOOR.load(Ordering::SeqCst);
    if d.clips.is_empty() || door == 0 || ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return false }
    *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
    let posted = unsafe { PostMessageW(HWND(door as *mut _), BEGIN, WPARAM(0), LPARAM(0)) }.is_ok();
    if !posted { ACTIVE.store(false, Ordering::SeqCst) }
    posted
}

unsafe extern "system" fn door(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m != BEGIN { return DefWindowProcW(h, m, w, l) }
    let d = WAITING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(d) = d && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(d))).is_err() { drag_log("[NATIVE_DRAG] PANIC during a drag") }
    CARD.with(|c| *c.borrow_mut() = None);
    ACTIVE.store(false, Ordering::SeqCst);
    LRESULT(0)
}

/// One of Carbon's windows during a drag: its visible part and how it was before.
struct Edge { window: isize, card: RECT, style: isize, through: bool }
static EDGES: Mutex<Vec<Edge>> = Mutex::new(Vec::new());
unsafe extern "system" fn each_window(h: HWND, l: LPARAM) -> BOOL { (*(l.0 as *mut Vec<HWND>)).push(h); BOOL(1) }
/// The windows reach further than what is seen of them. A drop beside the overlay is meant for the app
/// that shows there, so while a drag lasts the clear edge lets everything through.
fn find_edges(margin: [f32; 3]) {
    let mut all: Vec<HWND> = vec![];
    let mut out = vec![];
    unsafe {
        let _ = EnumThreadWindows(windows::Win32::System::Threading::GetCurrentThreadId(), Some(each_window), LPARAM(&mut all as *mut _ as isize));
        for h in all {
            let mut r = RECT::default();
            if !IsWindowVisible(h).as_bool() || IsZoomed(h).as_bool() || crate::paste::get_window_class_name(h) != "RuneWindow" || GetWindowRect(h, &mut r).is_err() { continue }
            out.push(Edge { window: h.0 as isize, card: inside_edge(r, margin, GetDpiForWindow(h).max(96) as f32 / 96.0), style: GetWindowLongPtrW(h, GWL_EXSTYLE), through: false });
        }
    }
    *EDGES.lock().unwrap_or_else(|e| e.into_inner()) = out;
}
fn inside_edge(r: RECT, margin: [f32; 3], scale: f32) -> RECT {
    let [x, top, bottom] = margin.map(|m| (m * scale) as i32);
    RECT { left: r.left + x, top: r.top + top, right: r.right - x, bottom: r.bottom - bottom }
}
fn within(r: &RECT, p: POINT) -> bool { p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom }
/// Runs before every step Windows takes, so what is under the pointer is right when it looks.
fn clear_margins(p: POINT) {
    for e in EDGES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
        let through = !within(&e.card, p);
        if through == e.through { continue }
        e.through = through;
        let clear = (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
        unsafe { SetWindowLongPtrW(HWND(e.window as *mut _), GWL_EXSTYLE, if through { e.style | clear } else { e.style & !(WS_EX_TRANSPARENT.0 as isize) }) };
    }
}
fn restore_edges() {
    for e in std::mem::take(&mut *EDGES.lock().unwrap_or_else(|e| e.into_inner())) {
        unsafe { SetWindowLongPtrW(HWND(e.window as *mut _), GWL_EXSTYLE, e.style) };
    }
}

fn pointer() -> POINT {
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); }
    p
}
fn root_at(p: POINT) -> HWND {
    unsafe {
        let hit = WindowFromPoint(p);
        let root = GetAncestor(hit, GA_ROOT);
        if root.0.is_null() { hit } else { root }
    }
}
fn ours(h: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid == std::process::id()
}
/// Whether the pointer is over one of Carbon's windows during a drag.
fn over_self() -> bool { ACTIVE.load(Ordering::SeqCst) && ours(root_at(pointer())) }

/// Tells the window the drag came from where the pointer is, and that the button came up.
fn tell(at: Option<POINT>, up: bool) {
    let h = HWND(SOURCE.load(Ordering::SeqCst) as *mut _);
    if h.0.is_null() { return }
    unsafe {
        let to = at.map_or(AWAY, |mut p| { let _ = ScreenToClient(h, &mut p); (p.x, p.y) });
        let pos = LPARAM(((to.1 as i16 as u16 as isize) << 16) | (to.0 as i16 as u16 as isize));
        let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
        let moved = *told != to;
        *told = to;
        drop(told);
        if moved { SendMessageW(h, WM_MOUSEMOVE, WPARAM(MK_LBUTTON.0 as usize), pos); }
        if up { SendMessageW(h, WM_LBUTTONUP, WPARAM(0), pos); }
    }
}
/// Runs for every step of the pointer.
fn follow(over_ours: bool) {
    let p = pointer();
    let inside = INSIDE.load(Ordering::SeqCst);
    if inside { tell(Some(p).filter(|_| over_ours), false) }
    CARD.with(|c| if let Some(c) = &mut *c.borrow_mut() { c.place(p, !(inside && over_ours)) });
}

/// Several clips leave as one: as files when each has a file, or else as lines of text.
fn together(clips: Vec<ClipItem>) -> Option<ClipItem> {
    if clips.len() < 2 { return clips.into_iter().next() }
    let files = |c: &ClipItem| -> Vec<String> {
        if c.content_type == "image" { return c.image_path.iter().cloned().collect() }
        c.file_paths.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
    };
    let mut one = clips[0].clone();
    (one.id, one.html_content, one.rtf_content, one.image_path) = ("several".into(), None, None, None);
    if clips.iter().all(|c| !files(c).is_empty()) {
        let all: Vec<String> = clips.iter().flat_map(files).collect();
        (one.content_type, one.file_paths) = ("file".into(), serde_json::to_string(&all).ok());
    } else {
        let text: Vec<String> = clips.iter().map(|c| c.text_content.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| files(c).join("\n"))).filter(|t| !t.is_empty()).collect();
        (one.content_type, one.file_paths, one.text_content) = ("text".into(), None, Some(text.join("\n")));
    }
    Some(one)
}

/// Paths as a command line takes them: on one line, in quotes where a space would cut them.
pub(crate) fn quoted(paths: &str) -> String { paths.lines().map(|p| if p.contains(' ') { format!("\"{p}\"") } else { p.to_owned() }).collect::<Vec<_>>().join(" ") }
fn is_text(kind: &str) -> bool { matches!(kind, "text" | "code" | "link" | "email" | "color" | "rich_text") }

/// The whole drag, on the interface's thread: from the first step to the drop having settled.
fn run(d: Drag) {
    let Drag { clips, label, dark, deselect, inside, margin, settled } = d;
    let Some(item) = together(clips) else { return };
    let source = unsafe { let h = GetCapture(); if h.0.is_null() { root_at(pointer()) } else { h } };
    SOURCE.store(if ours(source) { source.0 as isize } else { 0 }, Ordering::SeqCst);
    INSIDE.store(inside, Ordering::SeqCst);
    *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = (i32::MIN, 0);
    sweep_stale_staging(&std::env::temp_dir());
    find_edges(margin);
    if let Ok(mut s) = SERVED_FORMATS.lock() { s.clear() }
    if let Ok(mut t) = SERVED_TEXT_TARGETS.lock() { t.clear() }
    let scale = unsafe { GetDpiForWindow(source) }.max(96) as f32 / 96.0;
    let picture = (item.content_type == "image").then(|| item.image_path.clone()).flatten();
    CARD.with(|c| *c.borrow_mut() = Card::new(label, dark, scale, picture));
    let over = drag(&item);
    hold_pointer(false);
    CARD.with(|c| *c.borrow_mut() = None);
    // Rune still thinks the button is down. A clip let go over Carbon lands where the pointer is.
    let here = Some(pointer()).filter(|p| inside && over.released && ours(root_at(*p)));
    tell(here, true);
    restore_edges();
    ACTIVE.store(false, Ordering::SeqCst);
    let target = HWND(over.target as *mut _);
    let away = over.target != 0 && crate::paste::is_external_drop_fallback_window(target);
    let taken = away && (over.accepted || over.paste);
    drag_log(&format!("[NATIVE_DRAG] settled accepted={} paste={} away={away}", over.accepted, over.paste));
    settled(Settled { taken });
    if !taken { return }
    // Tests on a hidden desktop stop here: the clipboard is the user's own there too.
    if cfg!(debug_assertions) && std::env::var_os("CARBON_QUIET").is_some() { return }
    if over.paste {
        let item = if is_text(&item.content_type) { item } else { ClipItem { content_type: "text".into(), text_content: Some(quoted(&over.paths)), html_content: None, rtf_content: None, ..item } };
        crate::paste::deliver_text_drop_fallback(item, over.target, over.at, deselect)
    } else {
        crate::paste::focus_external_window_async(over.target, over.at);
        if is_text(&item.content_type) { crate::paste::maybe_deselect_after_drop(deselect, over.target, true) }
        else if deselect { crate::paste::let_go_of_paths(over.target, over.paths) }
    }
}

#[derive(Default)]
struct Over {
    target: isize,
    at: Option<(i32, i32)>,
    released: bool,
    /// The app took the data itself.
    accepted: bool,
    /// It refused the text, or said yes without ever reading it.
    paste: bool,
    /// What a file or a picture is as words, for places that only take those.
    paths: String,
}

/// Windows' own drag loop.
fn drag(item: &ClipItem) -> Over {
    let cf_html = register_format("HTML Format");
    let cf_drop_effect = register_format("Preferred DropEffect");
    let (offers, _) = build_offers(item, cf_html, cf_drop_effect);
    let text = is_text(&item.content_type);
    let paths = offers.iter().find(|o| !text && o.cf_format == CF_UNICODETEXT).map(|o| { let OfferData::Global(b) = &o.data; String::from_utf16_lossy(&b.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).take_while(|x| *x != 0).collect::<Vec<_>>()) }).unwrap_or_default();
    let formats = offers.iter().map(|o| format_name(o.cf_format)).collect::<Vec<_>>().join(", ");
    drag_log(&format!("[NATIVE_DRAG] begin type='{}' offering {formats}", item.content_type));
    unsafe {
        if let Err(e) = OleInitialize(None) { drag_log(&format!("[NATIVE_DRAG] OleInitialize FAILED: {e:?}")); return Over::default() }
        let data = new_data_object(offers, matches!(&*item.content_type, "image" | "file"), cf_html, register_format("Chromium Web Custom MIME Data Format"), register_format("FileGroupDescriptorW"));
        let (source, escaped, released) = new_drop_source_with_fallback(text, !text);
        let mut effect = DROPEFFECT_NONE;
        follow(over_self());
        let hr = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        let p = pointer();
        let target = root_at(p);
        drop((source, data));
        let gpui = crate::paste::is_gpui_window(target);
        let targets = SERVED_TEXT_TARGETS.lock().map(|t| t.clone()).unwrap_or_default();
        let read = !gpui && target_consumed_text_payload(&targets, target.0 as isize);
        let (escaped, released) = (escaped.load(Ordering::SeqCst), released.load(Ordering::SeqCst));
        let served = SERVED_FORMATS.lock().map(|s| s.iter().map(|f| format_name(u32::from(*f))).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        drag_log(&format!("[NATIVE_DRAG] ended hr={hr:?} effect={} read=[{served}] by_target={read} released={released} esc={escaped} over={}", effect.0, crate::paste::get_window_diag_info(target)));
        let accepted = hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE && (!text || read);
        if accepted && gpui { crate::paste::try_focus_hwnd_immediate(target.0 as isize); }
        let refused = if text { should_trigger_text_drop_fallback(true, hr, effect, read, released, escaped) } else { effect == DROPEFFECT_NONE && released && !escaped && !paths.is_empty() };
        let paste = !accepted && !ours(target) && refused && pasted_into(target, !text);
        OleUninitialize();
        Over { target: target.0 as isize, at: Some((p.x, p.y)), released, accepted, paste, paths }
    }
}

// ── The label beside the pointer ─────────────────────────────────────────

thread_local! { static CARD: std::cell::RefCell<Option<Card>> = const { std::cell::RefCell::new(None) }; }

type Rgba = (usize, usize, Vec<u8>);
struct Card {
    window: HWND,
    dark: bool,
    scale: f32,
    shown: bool,
    /// A picture takes the words' place once it is open.
    opening: Option<std::sync::mpsc::Receiver<Rgba>>,
}
impl Drop for Card { fn drop(&mut self) { unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.window); } } }

impl Card {
    fn new(label: String, dark: bool, scale: f32, picture: Option<String>) -> Option<Card> {
        let window = unsafe {
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("CarbonDrag"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None).ok()?
        };
        let opening = picture.map(|p| {
            let (to, from) = std::sync::mpsc::channel();
            let most = (150.0 * scale) as u32;
            std::thread::spawn(move || if let Ok(p) = image::open(p) {
                let p = p.thumbnail(most, most * 2 / 3).to_rgba8();
                let _ = to.send((p.width() as usize, p.height() as usize, p.into_raw()));
            });
            from
        });
        let c = Card { window, dark, scale, shown: false, opening };
        c.paint(c.words(&label));
        Some(c)
    }
    fn place(&mut self, p: POINT, show: bool) {
        if let Some(pic) = self.opening.as_ref().and_then(|o| o.try_recv().ok()) { self.opening = None; self.paint(pic) }
        unsafe {
            if show {
                let _ = SetWindowPos(self.window, HWND_TOPMOST, p.x + (6.0 * self.scale) as i32, p.y + (10.0 * self.scale) as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else if self.shown {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
        self.shown = show;
    }
    /// One line of text on the card's own ground.
    fn words(&self, label: &str) -> Rgba {
        let s = self.scale;
        let (ground, ink) = if self.dark { ([38u8, 39, 43], 0x00F0_EEEE) } else { ([255u8, 255, 255], 0x0024_1F1F) };
        let line: String = label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
        let mut line: Vec<u16> = line.encode_utf16().collect();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = CreateFontW(-(12.0 * s).round() as i32, 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET.0.into(), OUT_DEFAULT_PRECIS.0.into(), CLIP_DEFAULT_PRECIS.0.into(), ANTIALIASED_QUALITY.0.into(), 0, w!("Segoe UI Variable Text"));
            let old = SelectObject(dc, font);
            let (pad, h) = ((10.0 * s) as i32, (28.0 * s) as i32);
            let mut r = RECT::default();
            DrawTextW(dc, &mut line, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            let (tw, th) = (r.right.clamp(1, (240.0 * s) as i32), r.bottom);
            let w = tw + pad * 2;
            let mut px = vec![0u8; (w * h * 4) as usize];
            for p in px.chunks_exact_mut(4) { p.copy_from_slice(&[ground[0], ground[1], ground[2], 255]) }
            if let Some((bitmap, bits)) = dib(w, h) {
                let bits = std::slice::from_raw_parts_mut(bits, px.len());
                for (b, p) in bits.chunks_exact_mut(4).zip(px.chunks_exact(4)) { b.copy_from_slice(&[p[2], p[1], p[0], 255]) }
                let was = SelectObject(dc, bitmap);
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(ink));
                let mut r = RECT { left: pad, top: (h - th) / 2, right: pad + tw, bottom: (h - th) / 2 + th };
                DrawTextW(dc, &mut line, &mut r, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                let _ = GdiFlush();
                for (b, p) in bits.chunks_exact(4).zip(px.chunks_exact_mut(4)) { p.copy_from_slice(&[b[2], b[1], b[0], 255]) }
                SelectObject(dc, was);
                let _ = DeleteObject(bitmap);
            }
            SelectObject(dc, old);
            let _ = DeleteObject(font);
            let _ = DeleteDC(dc);
            (w as usize, h as usize, px)
        }
    }
    /// Puts the picture on the card: round corners, one hairline, a soft shadow.
    fn paint(&self, (w, h, px): Rgba) {
        let s = self.scale;
        let edge = (12.0 * s) as usize;
        let (fw, fh, round) = (w + edge * 2, h + edge * 2, 8.0 * s);
        let line = if self.dark { [255.0, 255.0, 255.0, 0.14] } else { [0.0, 0.0, 0.0, 0.12] };
        unsafe {
            let Some((bitmap, bits)) = dib(fw as i32, fh as i32) else { return };
            let bits = std::slice::from_raw_parts_mut(bits, fw * fh * 4);
            for y in 0..fh { for x in 0..fw {
                // Distance to the card's edge, below zero inside it.
                let far = |up: f32| {
                    let (cx, cy) = (x as f32 + 0.5 - fw as f32 / 2.0, y as f32 + 0.5 - up - fh as f32 / 2.0);
                    let (qx, qy) = (cx.abs() - w as f32 / 2.0 + round, cy.abs() - h as f32 / 2.0 + round);
                    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
                };
                let d = far(0.0);
                let shade = (1.0 - far(2.0 * s).max(0.0) / (9.0 * s)).clamp(0.0, 1.0).powi(2) * if self.dark { 0.42 } else { 0.22 };
                let on = (0.5 - d).clamp(0.0, 1.0);
                let mut c = [0.0f32; 4];
                if on > 0.0 && x >= edge && y >= edge && x < edge + w && y < edge + h {
                    let i = ((y - edge) * w + x - edge) * 4;
                    let rim = (d + s.max(1.0) + 0.5).clamp(0.0, 1.0) * line[3];
                    let a = f32::from(px[i + 3]) / 255.0;
                    // See-through pictures get a ground, so they stay visible anywhere.
                    for n in 0..3 { let p = f32::from(px[i + n]) * a + (if self.dark { 38.0 } else { 255.0 }) * (1.0 - a); c[n] = p * (1.0 - rim) + line[n] * rim }
                    c[3] = 1.0;
                }
                let a = on * c[3] + shade * (1.0 - on * c[3]);
                let o = (y * fw + x) * 4;
                for n in 0..3 { bits[o + 2 - n] = (c[n] * on * c[3]).round() as u8 }
                bits[o + 3] = (a * 255.0).round() as u8;
            } }
            let dc = CreateCompatibleDC(None);
            let was = SelectObject(dc, bitmap);
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 245, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(self.window, None, None, Some(&SIZE { cx: fw as i32, cy: fh as i32 }), dc, Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(dc, was);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap);
        }
    }
}
/// A top-down picture Windows and we can both write to.
unsafe fn dib(w: i32, h: i32) -> Option<(windows::Win32::Graphics::Gdi::HBITMAP, *mut u8)> {
    let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let b = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    (!bits.is_null()).then_some((b, bits.cast()))
}

#[cfg(test)]
mod several {
    use super::*;
    fn clip(kind: &str, text: &str) -> ClipItem { super::conformance_tests::clip_of(kind, text) }
    #[test]
    fn leave_as_files_or_as_lines() {
        let mut a = clip("file", ""); a.file_paths = Some(r#"["C:\\a.txt"]"#.into());
        let mut b = clip("image", ""); b.image_path = Some("C:\\b.png".into());
        let both = together(vec![a.clone(), b]).unwrap();
        assert_eq!((both.content_type.as_str(), both.file_paths.as_deref()), ("file", Some(r#"["C:\\a.txt","C:\\b.png"]"#)));
        let mixed = together(vec![clip("text", "one"), a]).unwrap();
        assert_eq!((mixed.content_type.as_str(), mixed.text_content.as_deref()), ("text", Some("one\nC:\\a.txt")));
        assert_eq!(together(vec![clip("code", "x")]).unwrap().content_type, "code");
    }
}

// ── Conformance harness (v30, in-process, CI via `cargo test`) ───────────
// Drives the data object exactly like a hostile target: enumerate fully
// twice; QueryGetData on supported / wrong-tymed / bogus; GetData every
// supported format + ReleaseStgMedium; GetDataHere fill; bogus GetData
// fails cleanly. Every assertion names its rule (R1..R8).
#[cfg(test)]
mod conformance_tests {
    use super::*;
    use windows::Win32::System::Memory::GlobalSize;
    use windows::Win32::System::Ole::ReleaseStgMedium;

    fn clip(kind: &str) -> ClipItem {
        ClipItem {
            id: format!("test-{kind}"),
            content_type: kind.to_string(),
            title: format!("{kind} title"),
            text_content: Some(format!("{kind} body text")),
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

    pub(super) fn clip_of(kind: &str, text: &str) -> ClipItem { ClipItem { text_content: Some(text.into()), ..clip(kind) } }

    fn fmtetc(cf: u32, tymed: u32, lindex: i32) -> FORMATETC {
        FORMATETC {
            cfFormat: cf as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex,
            tymed,
        }
    }

    const HGLOBAL_TYMED: u32 = 1; // TYMED_HGLOBAL
    const ISTREAM_TYMED: u32 = 4; // TYMED_ISTREAM (never offered)
    const BOGUS_CF: u32 = 0xC001; // unregistered format

    fn test_object(item: &ClipItem) -> IDataObject {
        let cf_html = register_format("HTML Format");
        let cf_chromium_mime = register_format("Chromium Web Custom MIME Data Format");
        let cf_file_group = register_format("FileGroupDescriptorW");
        let cf_drop_effect = register_format("Preferred DropEffect");
        let (offers, _staged) = build_offers(item, cf_html, cf_drop_effect);
        assert!(!offers.is_empty(), "R6: every clip type must offer something");
        let gate_text = matches!(item.content_type.as_str(), "image" | "file");
        new_data_object(offers, gate_text, cf_html, cf_chromium_mime, cf_file_group)
    }

    fn read_hglobal(h: HGLOBAL) -> Vec<u8> {
        unsafe {
            let size = GlobalSize(h);
            let ptr = GlobalLock(h);
            assert!(!ptr.is_null(), "R4: locked medium must be readable");
            let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
            let _ = GlobalUnlock(h);
            bytes
        }
    }

    fn decode_utf16(bytes: &[u8]) -> String {
        assert!(bytes.len() % 2 == 0, "R4: UTF-16 medium must be even-length");
        let words: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert!(
            words.last() == Some(&0),
            "R4: UTF-16 medium must end in NUL"
        );
        String::from_utf16_lossy(&words[..words.len() - 1])
    }

    // R6 + v32-A1: text/code/link offer unicode+text+generated HTML;
    // email keeps stored-or-generated HTML; rich validates-or-omits.
    #[test]
    fn r6_offer_sets_per_type() {
        let cf_html = register_format("HTML Format");
        let cf_drop = register_format("Preferred DropEffect");
        for kind in ["text", "code", "link"] {
            let item = clip(kind);
            let (offers, _) = build_offers(&item, cf_html, register_format("Preferred DropEffect"));
            let cfs: Vec<u32> = offers.iter().map(|o| o.cf_format).collect();
            assert_eq!(cfs.len(), 3, "F1: {kind} offers the v26 trio");
            assert!(cfs.contains(&CF_UNICODETEXT), "R6: {kind} offers UNICODETEXT");
            assert!(cfs.contains(&CF_TEXT), "R6: {kind} offers TEXT");
            assert!(!cfs.contains(&cf_html), "F1: {kind} must NOT offer HTML");
            assert!(cfs.contains(&cf_drop), "F1: {kind} offers Preferred DropEffect");
            assert!(offers.iter().all(|o| o.tymed == HGLOBAL_TYMED), "R6: text mediums are HGLOBAL");
        }
        // Email with HTML keeps the trio (mail acceptance).
        let mut email = clip("email");
        email.html_content = Some("<p>hi</p>".to_string());
        let (offers, _) = build_offers(&email, cf_html, register_format("Preferred DropEffect"));
        let cfs: Vec<u32> = offers.iter().map(|o| o.cf_format).collect();
        assert_eq!(cfs.len(), 3, "R6: email+html offers the trio");
        assert!(cfs.contains(&cf_html), "R6: email+html offers CF_HTML");
        // Email without HTML: unicode+text.
        let (offers, _) = build_offers(&clip("email"), cf_html, register_format("Preferred DropEffect"));
        assert_eq!(offers.len(), 2, "R6: htmlless email offers exactly unicode+text");
        // Rich with valid HTML: trio. Rich with broken HTML: duo, silent.
        let mut rich = clip("rich_text");
        rich.html_content = Some("<p>fine</p>".to_string());
        let (offers, _) = build_offers(&rich, cf_html, register_format("Preferred DropEffect"));
        assert_eq!(
            offers.iter().map(|o| o.cf_format).filter(|c| *c == cf_html).count(),
            1,
            "F2.2: valid rich HTML is offered"
        );
        let mut broken = clip("rich_text");
        // Pre-wrapped but malformed payloads pass through unwrapped, so
        // the validator (not the wrapper) is what saves the drop.
        broken.html_content = Some("Version:0.9\r\nStartHTML:10\r\nEndHTML:5\r\nStartFragment:2\r\nEndFragment:3\r\n\0".to_string());
        let (offers, _) = build_offers(&broken, cf_html, register_format("Preferred DropEffect"));
        assert!(
            !offers.iter().any(|o| o.cf_format == cf_html),
            "F2.2: malformed rich HTML must be omitted silently"
        );
        assert_eq!(offers.len(), 3, "F2.2: omitted rich still offers unicode+text+dropeffect");
    }

    // v32-A1: the single generator emits valid Version:1.0 documents.
    #[test]
    fn a1_generator_output_validates() {
        for frag in ["plain words", "<p>héllo ✓</p>", "<a href=\"https://x.y\">x</a>"] {
            let doc = build_cf_html_document(frag);
            assert!(doc.starts_with("Version:1.0\r\n"), "A1: generator stamps 1.0");
            let bytes = doc.as_bytes();
            assert!(validate_cf_html_payload(bytes), "A1: generator output must validate");
            // Fragment encloses exactly the content.
            let text = std::str::from_utf8(&bytes[..bytes.len() - 1]).unwrap();
            let sf: usize = text.lines().find(|l| l.starts_with("StartFragment:"))
                .map(|l| l[14..].trim().parse().unwrap()).unwrap();
            let ef: usize = text.lines().find(|l| l.starts_with("EndFragment:"))
                .map(|l| l[12..].trim().parse().unwrap()).unwrap();
            assert_eq!(&text.as_bytes()[sf..ef], frag.as_bytes(), "A1: fragment must enclose exactly the content");
        }
        // Empty payload + empty fragment rejected (terminator/fragment rules).
        assert!(!validate_cf_html_payload(b""), "A1: empty payload rejected");
        assert!(!validate_cf_html_payload(build_cf_html_document("").as_bytes()), "A1: empty fragment rejected");
    }

    // v31-F2.2: validator accepts well-formed, rejects malformed.
    #[test]
    fn f2_html_validator() {
        let good = crate::paste::wrap_in_cf_html("<p>héllo</p>");
        assert!(validate_cf_html_payload(good.as_bytes()), "F2.2: wrapped HTML must validate");
        assert!(!validate_cf_html_payload(b"Version:0.9\r\nno-offsets\r\n"), "F2.2: missing fields rejected");
        assert!(!validate_cf_html_payload(b"Version:0.9\r\nStartHTML:10\r\nEndHTML:5\r\nStartFragment:2\r\nEndFragment:3\r\n"), "F2.2: inverted offsets rejected");
        assert!(!validate_cf_html_payload(b"not-utf8-\xff\xfe"), "F2.2: non-UTF8 rejected");
        assert!(!validate_cf_html_payload(b"Version:0.9\r\nStartHTML:0\r\nEndHTML:10\r\nStartFragment:0\r\nEndFragment:10\r\nno-nul"), "F2.2: missing NUL rejected");
    }

    // R1: enumeration is exact, repeatable, DATADIR_GET-only, independently owned.
    #[test]
    fn r1_enumeration_contract() {
        let obj = test_object(&clip("text"));
        unsafe {
            // Wrong direction first (hostile): must refuse with no object.
            assert!(
                obj.EnumFormatEtc(2).is_err(),
                "R1: DATADIR_SET enumeration must fail"
            );

            for pass in 1..=2 {
                let penum = obj
                    .EnumFormatEtc(DATADIR_GET.0 as u32)
                    .expect("R1: enum must succeed");
                let cf_drop = register_format("Preferred DropEffect");
                let mut seen = 0u32;
                loop {
                    let mut buf: [FORMATETC; 1] = std::mem::zeroed();
                    let mut fetched = 0u32;
                    let hr = penum.Next(&mut buf, Some(&mut fetched));
                    if hr == S_FALSE {
                        break;
                    }
                    assert_eq!(hr, S_OK, "R1: per-item Next must be S_OK");
                    assert_eq!(fetched, 1, "R1: fetched count must be 1");
                    let fmt = buf[0];
                    let cf = fmt.cfFormat as u32;
                    assert!(
                        cf == CF_UNICODETEXT || cf == CF_TEXT || cf == cf_drop,
                        "R1: enumerated set must equal offered set (v26: no HTML on text)"
                    );
                    seen += 1;
                    assert!(seen <= 8, "R1: enumerator must terminate (bounds)");
                }
                assert_eq!(seen, 3, "R1 pass {pass}: text clip enumerates exactly 3 formats");
                // Clone is independent: reset original, clone still reads.
                let this = Interface::as_raw(&penum);
                let vt = *(this as *const *const IEnumFORMATETC_Vtbl);
                assert_eq!(((*vt).Reset)(this), S_OK, "R1: reset must succeed");
                let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
                assert_eq!(
                    ((*vt).Clone)(this, &mut raw),
                    S_OK,
                    "R1: clone must succeed"
                );
                assert!(!raw.is_null(), "R1: clone must hand out an object");
                let _ = IEnumFORMATETC::from_raw(raw);
            }
        }
    }

    // R2: query matrix — supported / wrong-tymed / bogus. QueryGetData
    // returns the HRESULT directly (S_FALSE-free by contract).
    #[test]
    fn r2_query_matrix() {
        let obj = test_object(&clip("text"));
        unsafe {
            assert_eq!(obj.QueryGetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1)), S_OK, "R2: supported must be S_OK");
            assert_eq!(obj.QueryGetData(&fmtetc(CF_TEXT, HGLOBAL_TYMED, -1)), S_OK, "R2: supported must be S_OK");
            assert_eq!(
                obj.QueryGetData(&fmtetc(CF_UNICODETEXT, ISTREAM_TYMED, -1)),
                DV_E_TYMED,
                "R2: right format/wrong medium must be DV_E_TYMED"
            );
            assert_eq!(
                obj.QueryGetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, 7)),
                DV_E_FORMATETC,
                "R2: wrong lindex must be DV_E_FORMATETC"
            );
            for bogus in [BOGUS_CF, 0, 0xFFFF] {
                assert_eq!(
                    obj.QueryGetData(&fmtetc(bogus, HGLOBAL_TYMED, -1)),
                    DV_E_FORMATETC,
                    "R2: bogus cf={bogus:#X} must be DV_E_FORMATETC"
                );
            }
        }
    }

    // R3+R4: fresh mediums, exact sizes, terminators, caller frees cleanly.
    // GetData returns the STGMEDIUM by value (ownership moves to us).
    // Uniqueness is checked with BOTH mediums alive: a freed block may
    // legitimately be reissued at the same address by the allocator.
    #[test]
    fn r3_r4_medium_ownership_and_terminators() {
        let obj = test_object(&clip("text"));
        unsafe {
            let med_u = obj
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .expect("R2/R3: supported GetData must succeed");
            let med_t = obj
                .GetData(&fmtetc(CF_TEXT, HGLOBAL_TYMED, -1))
                .expect("R2/R3: supported GetData must succeed");
            for (_cf, med) in [(CF_UNICODETEXT, &med_u), (CF_TEXT, &med_t)] {
                assert_eq!(med.tymed, HGLOBAL_TYMED, "R3: medium tymed must match");
                assert!(!med.u.hGlobal.0.is_null(), "R3: hGlobal must be set");
            }
            assert_ne!(
                med_u.u.hGlobal.0, med_t.u.hGlobal.0,
                "R3: no medium pointer may repeat across live GetData calls"
            );
            let bytes_u = read_hglobal(med_u.u.hGlobal);
            assert_eq!(decode_utf16(&bytes_u), "text body text", "R4: unicode round-trips with terminator");
            assert_eq!(
                GlobalSize(med_u.u.hGlobal),
                utf16_bytes("text body text").len(),
                "R4: GlobalSize must equal bytes+terminator"
            );
            let bytes_t = read_hglobal(med_t.u.hGlobal);
            assert_eq!(bytes_t.last(), Some(&0), "R4: ANSI medium must end in NUL");
            assert_eq!(&bytes_t[..bytes_t.len() - 1], b"text body text", "R4: ANSI round-trips");
            // R3: harness-owned frees must not corrupt (debug heap would trap).
            let mut med_u = med_u;
            let mut med_t = med_t;
            ReleaseStgMedium(&mut med_u);
            ReleaseStgMedium(&mut med_t);
            // Bogus GetData fails cleanly (no medium, no crash).
            let err = obj.GetData(&fmtetc(BOGUS_CF, HGLOBAL_TYMED, -1)).err().expect("R3: bogus GetData must fail");
            assert_eq!(err.code(), DV_E_FORMATETC, "R3: bogus GetData must fail DV_E_FORMATETC");
            let err = obj
                .GetData(&fmtetc(CF_UNICODETEXT, ISTREAM_TYMED, -1))
                .err().expect("R3: wrong-tymed GetData must fail");
            assert_eq!(err.code(), DV_E_TYMED, "R3: wrong-tymed GetData must fail DV_E_TYMED");
        }
    }

    // R3: GetDataHere fills the caller's own medium.
    #[test]
    fn r3_getdata_here_fills_caller_medium() {
        let obj = test_object(&clip("code"));
        unsafe {
            let want = utf16_bytes("code body text");
            let h = GlobalAlloc(GMEM_MOVEABLE, 4096).expect("R3: harness prealloc must succeed");
            let mut med: STGMEDIUM = std::mem::zeroed();
            med.tymed = HGLOBAL_TYMED;
            med.u.hGlobal = h;
            obj.GetDataHere(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1), &mut med)
                .expect("R3: GetDataHere must fill the caller medium");
            let bytes = read_hglobal(h);
            assert_eq!(&bytes[..want.len()], &want[..], "R3: caller buffer must hold the offer bytes");
            // Too-small caller buffer fails cleanly, object survives.
            let h2 = GlobalAlloc(GMEM_MOVEABLE, 4).expect("R3: harness prealloc must succeed");
            let mut med2: STGMEDIUM = std::mem::zeroed();
            med2.tymed = HGLOBAL_TYMED;
            med2.u.hGlobal = h2;
            let err = obj
                .GetDataHere(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1), &mut med2)
                .unwrap_err();
            assert_eq!(err.code(), E_FAIL, "R3: undersized caller buffer must fail, not overrun");
            let _ = GlobalUnlock(h2);
            ReleaseStgMedium(&mut med);
            ReleaseStgMedium(&mut med2);
        }
    }

    // R5: served CF_HTML parses — real byte offsets, UTF-8 body, NUL end.
    #[test]
    fn r5_cf_html_wellformed() {
        let mut item = clip("email");
        item.html_content = Some("<p>héllo ✓ <b>bold</b></p>".to_string());
        let obj = test_object(&item);
        unsafe {
            let cf_html = register_format("HTML Format");
            let med = obj
                .GetData(&fmtetc(cf_html, HGLOBAL_TYMED, -1))
                .expect("R5: html GetData must succeed");
            let bytes = read_hglobal(med.u.hGlobal);
            assert_eq!(bytes.last(), Some(&0), "R5: CF_HTML must be NUL-terminated");
            let text = String::from_utf8(bytes[..bytes.len() - 1].to_vec()).expect("R5: body must be UTF-8");
            let num = |k: &str| -> usize {
                text.lines()
                    .find(|l| l.starts_with(k))
                    .and_then(|l| l[k.len()..].trim().parse().ok())
                    .expect("R5: header field must parse")
            };
            let (sh, eh, sf, ef) = (
                num("StartHTML:"),
                num("EndHTML:"),
                num("StartFragment:"),
                num("EndFragment:"),
            );
            let raw = text.as_bytes();
            assert!(sh < sf && sf < ef && ef <= eh && eh <= raw.len(), "R5: offsets must nest");
            let frag = std::str::from_utf8(&raw[sf..ef]).expect("R5: byte offsets must slice UTF-8");
            assert!(frag.contains("héllo ✓"), "R5: multibyte content must survive byte slicing");
            assert!(frag.contains("<b>bold</b>"), "R5: fragment content must survive");
            let mut med = med;
            ReleaseStgMedium(&mut med);
        }
    }

    // R6+R4: HDROP shape, staged-file lifetime within the drag, path text.
    #[test]
    fn r6_image_hdrop_and_path() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("carbon-v30-img-{}.png", std::process::id()));
        std::fs::write(&src, b"fakepng").expect("R6: fixture must stage");
        let mut item = clip("image");
        item.image_path = Some(src.to_string_lossy().into_owned());
        let cf_html = register_format("HTML Format");
        let (offers, staged) = build_offers(&item, cf_html, register_format("Preferred DropEffect"));
        let cfs: Vec<u32> = offers.iter().map(|o| o.cf_format).collect();
        assert!(cfs.contains(&CF_HDROP), "R6: image offers HDROP");
        assert!(cfs.contains(&CF_UNICODETEXT), "R6: image offers path text");
        assert_eq!(cfs.len(), 3, "v26-F1: image offers HDROP+path+dropeffect");
        let staged = staged.expect("R6: image drag stages a temp copy");
        assert!(staged.dir.starts_with(std::env::temp_dir()), "R7: staging lives in temp");
        let obj = new_data_object(
            offers,
            true,
            register_format("HTML Format"),
            register_format("Chromium Web Custom MIME Data Format"),
            register_format("FileGroupDescriptorW"),
        );
        unsafe {
            let med = obj
                .GetData(&fmtetc(CF_HDROP, HGLOBAL_TYMED, -1))
                .expect("R6: HDROP GetData must succeed");
            let bytes = read_hglobal(med.u.hGlobal);
            assert_eq!(&bytes[0..4], &20u32.to_le_bytes(), "R6: DROPFILES pFiles");
            assert_eq!(&bytes[16..20], &1u32.to_le_bytes(), "R6: DROPFILES fWide");
            assert_eq!(&bytes[bytes.len() - 2..], &[0, 0], "R6: HDROP ends double-NUL");
            // Walk the UTF-16Z path list; every path must exist (R7: live).
            let words: Vec<u16> = bytes[20..bytes.len() - 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let mut paths = Vec::new();
            for part in words.split(|w| *w == 0) {
                if !part.is_empty() {
                    paths.push(String::from_utf16_lossy(part));
                }
            }
            assert_eq!(paths.len(), 1, "R6: exactly one staged path");
            assert!(std::path::Path::new(&paths[0]).exists(), "R7: staged file must be live");
            let med2 = obj
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .expect("R6: path text GetData must succeed");
            let pbytes = read_hglobal(med2.u.hGlobal);
            assert_eq!(decode_utf16(&pbytes), paths[0], "R6: path text matches the staged file");
            let mut med = med;
            ReleaseStgMedium(&mut med);
            let mut med2 = med2;
            ReleaseStgMedium(&mut med2);
        }
        std::fs::remove_dir_all(&staged.dir).ok();
        std::fs::remove_file(&src).ok();
    }

    // R6: files offer HDROP over live paths only.
    #[test]
    fn r6_file_hdrop_live_only() {
        let dir = std::env::temp_dir();
        let live = dir.join(format!("carbon-v30-live-{}.txt", std::process::id()));
        std::fs::write(&live, b"x").expect("R6: fixture must exist");
        let mut item = clip("file");
        item.file_paths = Some(
            serde_json::to_string(&vec![
                live.to_string_lossy().into_owned(),
                "C:\\definitely\\not\\here\\zzz.txt".to_string(),
            ])
            .unwrap(),
        );
        let cf_html = register_format("HTML Format");
        let cf_drop = register_format("Preferred DropEffect");
        let (offers, _) = build_offers(&item, cf_html, cf_drop);
        let cfs: Vec<u32> = offers.iter().map(|o| o.cf_format).collect();
        assert_eq!(cfs.len(), 3, "v26-F1: file offers HDROP+path+dropeffect (dead paths filtered)");
        assert!(cfs.contains(&CF_HDROP), "file offers HDROP");
        assert!(cfs.contains(&CF_UNICODETEXT), "file offers path text for consoles");
        assert!(cfs.contains(&cf_drop), "file offers Preferred DropEffect");
        std::fs::remove_file(&live).ok();
    }

    // R2/QI: unknown IIDs rejected, IUnknown reachable, no panic paths.
    #[test]
    fn r2_qi_contract() {
        let obj = test_object(&clip("link"));
        unsafe {
            let unk: IUnknown = obj.cast().expect("R2: IDataObject must QI to IUnknown");
            let this = Interface::as_raw(&unk);
            let vt = *(this as *const *const IUnknown_Vtbl);
            let mut out: *mut std::ffi::c_void = std::ptr::null_mut();
            let bogus = GUID::from_values(0xDEAD, 0xBEEF, 0x1234, [1, 2, 3, 4, 5, 6, 7, 8]);
            let hr = ((*vt).QueryInterface)(this, &bogus, &mut out);
            assert_eq!(hr, E_NOINTERFACE, "R2: bogus IID must be E_NOINTERFACE");
            assert!(out.is_null(), "R2: failed QI must null the out-param");
            let back: IDataObject = unk.cast().expect("R2: identity QI must round-trip");
            let _ = back;
        }
    }

    // R8: drop-source contract values.
    #[test]
    fn r8_drop_source_contract() {
        let src = new_drop_source();
        unsafe {
            assert_eq!(
                src.QueryContinueDrag(BOOL(0), MODIFIERKEYS_FLAGS(0)),
                DRAGDROP_S_DROP,
                "R8: released buttons mean DROP"
            );
            assert_eq!(
                src.QueryContinueDrag(BOOL(1), MODIFIERKEYS_FLAGS(0)),
                DRAGDROP_S_CANCEL,
                "R8: Esc means CANCEL"
            );
            assert_eq!(
                src.QueryContinueDrag(
                    BOOL(0),
                    MODIFIERKEYS_FLAGS(MK_LBUTTON.0 | MK_RBUTTON.0)
                ),
                S_OK,
                "R8: held buttons mean continue"
            );
            assert_eq!(
                src.QueryContinueDrag(BOOL(0), MODIFIERKEYS_FLAGS(MK_LBUTTON.0)),
                S_OK,
                "R8: single held button means continue"
            );
            assert_eq!(
                src.GiveFeedback(DROPEFFECT_COPY),
                DRAGDROP_S_USEDEFAULTCURSORS,
                "R8: feedback must use default cursors"
            );
            assert_eq!(
                src.GiveFeedback(DROPEFFECT_NONE),
                DRAGDROP_S_USEDEFAULTCURSORS,
                "R8: feedback is effect-independent"
            );
        }
    }

    // v31-F1: query-history gate refuses text to file-capable consumers,
    // serves it to text-first targets (consoles/Notepad, F1.3).
    #[test]
    fn f1_text_gate_refusal() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("carbon-v31-gate-{}.png", std::process::id()));
        std::fs::write(&src, b"x").expect("F1: fixture must stage");
        let mut item = clip("image");
        item.image_path = Some(src.to_string_lossy().into_owned());
        let cf_html = register_format("HTML Format");
        let cf_chromium = register_format("Chromium Web Custom MIME Data Format");
        let cf_group = register_format("FileGroupDescriptorW");
        let mk = || {
            let (offers, staged) = build_offers(&item, cf_html, register_format("Preferred DropEffect"));
            let obj = new_data_object(offers, true, cf_html, cf_chromium, cf_group);
            (obj, staged)
        };
        unsafe {
            // No web signals yet: text served (F1.3 consoles/Notepad).
            let (obj, staged) = mk();
            let med = obj
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .expect("F1.3: text-first target must be served");
            let mut med = med;
            ReleaseStgMedium(&mut med);
            if let Some(s) = staged {
                std::fs::remove_dir_all(&s.dir).ok();
            }
            // Web consumer announces via CF_HTML (query fails — unoffered —
            // but the announcement is recorded), then wants text: refused.
            let (obj2, staged2) = mk();
            assert_eq!(obj2.QueryGetData(&fmtetc(cf_html, HGLOBAL_TYMED, -1)), DV_E_FORMATETC);
            let err = obj2
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .err()
                .expect("F1.2: gated text must fail");
            assert_eq!(err.code(), DV_E_FORMATETC, "F1.2: refusal must be DV_E_FORMATETC");
            if let Some(s) = staged2 {
                std::fs::remove_dir_all(&s.dir).ok();
            }
            // Shell signal (FileGroupDescriptorW) gates the same way.
            let (obj3, staged3) = mk();
            assert_eq!(obj3.QueryGetData(&fmtetc(cf_group, HGLOBAL_TYMED, -1)), DV_E_FORMATETC);
            let err = obj3
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .err()
                .expect("F1.2: shell-signalled text must fail");
            assert_eq!(err.code(), DV_E_FORMATETC, "F1.2: shell refusal must be DV_E_FORMATETC");
            if let Some(s) = staged3 {
                std::fs::remove_dir_all(&s.dir).ok();
            }
            // Text-like clips never gate: unicode always S_OK + served,
            // even after unrelated HTML queries (F1.3). (Text objects no
            // longer offer HTML at all since v26-F1.)
            let tobj = test_object(&clip("text"));
            assert_eq!(tobj.QueryGetData(&fmtetc(cf_html, HGLOBAL_TYMED, -1)), DV_E_FORMATETC);
            let med = tobj
                .GetData(&fmtetc(CF_UNICODETEXT, HGLOBAL_TYMED, -1))
                .expect("F1.3: text clips always serve text");
            let mut med = med;
            ReleaseStgMedium(&mut med);
        }
        std::fs::remove_file(&src).ok();
    }

    #[test]
    fn a_dropped_picture_stays_for_a_day() {
        let at = std::env::temp_dir().join(format!("carbon-sweep-{}", std::process::id()));
        let (new, old, other) = (at.join("CarbonDrag-new"), at.join("CarbonDrag-old"), at.join("Something"));
        for d in [&new, &old, &other] { std::fs::create_dir_all(d).unwrap() }
        use std::os::windows::fs::OpenOptionsExt;
        // A folder's own date can only be set through a handle opened for folders.
        let day = std::time::SystemTime::now() - Duration::from_secs(25 * 3600);
        for d in [&old, &other] { std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(d).unwrap().set_modified(day).unwrap() }
        assert_eq!(sweep_stale_staging(&at), 1);
        assert!(new.exists() && !old.exists() && other.exists());
        std::fs::remove_dir_all(&at).ok();
    }
    #[test]
    fn only_the_visible_part_of_a_window_is_in_the_way() {
        let card = inside_edge(RECT { left: 100, top: 100, right: 1100, bottom: 900 }, [60.0, 32.0, 88.0], 1.25);
        assert_eq!((card.left, card.top, card.right, card.bottom), (175, 140, 1025, 790));
        for (x, y, on) in [(175, 140, true), (174, 400, false), (1025, 400, false), (600, 790, false), (600, 789, true), (600, 139, false)] { assert_eq!(within(&card, POINT { x, y }), on, "{x},{y}") }
    }
    #[test]
    fn paths_for_a_command_line() {
        assert_eq!(quoted("C:\\a.png"), "C:\\a.png");
        assert_eq!(quoted("C:\\a b.png\r\nD:\\c.txt"), "\"C:\\a b.png\" D:\\c.txt");
    }

    // v26-F1: Preferred DropEffect medium carries COPY (text object);
    // fragment shape proven via an email object (text no longer offers
    // HTML — the div/br generator is shared by offer_html_bytes).
    #[test]
    fn f1_dropeffect_and_fragment_shape() {
        let cf_html = register_format("HTML Format");
        let cf_drop = register_format("Preferred DropEffect");
        let mut item = clip("text");
        item.text_content = Some("line one\nline two".to_string());
        let (offers, _) = build_offers(&item, cf_html, cf_drop);
        let obj = new_data_object(offers, false, cf_html, 0, 0);
        unsafe {
            let med = obj
                .GetData(&fmtetc(cf_drop, HGLOBAL_TYMED, -1))
                .expect("F1: DropEffect GetData must succeed");
            let bytes = read_hglobal(med.u.hGlobal);
            assert_eq!(bytes.len(), 4, "F1: DropEffect medium is one DROPEFFECT");
            assert_eq!(
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                DROPEFFECT_COPY.0,
                "F1: DropEffect medium must say COPY"
            );
            let mut med = med;
            ReleaseStgMedium(&mut med);
            // Text objects offer no HTML since v26 (DV_E refusal, clean).
            let err = obj
                .GetData(&fmtetc(cf_html, HGLOBAL_TYMED, -1))
                .err()
                .expect("F1: unoffered HTML must fail");
            assert_eq!(err.code(), DV_E_FORMATETC, "F1: text HTML refusal must be DV_E_FORMATETC");
        }
        // Fragment shape via email (stored HTML path shares the gate).
        let mut email = clip("email");
        email.html_content = Some("<p>line one\nline two &amp; &lt;done&gt;</p>".to_string());
        let (offers, _) = build_offers(&email, cf_html, cf_drop);
        let obj = new_data_object(offers, false, cf_html, 0, 0);
        unsafe {
            let med = obj
                .GetData(&fmtetc(cf_html, HGLOBAL_TYMED, -1))
                .expect("F1: email html GetData must succeed");
            let bytes = read_hglobal(med.u.hGlobal);
            let text = String::from_utf8(bytes[..bytes.len() - 1].to_vec()).unwrap();
            let sf: usize = text.lines().find(|l| l.starts_with("StartFragment:")).map(|l| l[14..].trim().parse().unwrap()).unwrap();
            let ef: usize = text.lines().find(|l| l.starts_with("EndFragment:")).map(|l| l[12..].trim().parse().unwrap()).unwrap();
            assert_eq!(
                &text.as_bytes()[sf..ef],
                b"<p>line one\nline two &amp; &lt;done&gt;</p>",
                "F1: stored fragment must pass through intact"
            );
            let mut med = med;
            ReleaseStgMedium(&mut med);
        }
        // Generated div/br shape unit check (no backslash-r literals needed:
        // lines() splits CRLF and LF uniformly).
        assert_eq!(
            plain_text_fragment("a\nb & <c>"),
            "<div>a<br>b &amp; &lt;c&gt;</div>",
            "F1: generated fragment must be div-wrapped escaped lines"
        );
    }

    // v34-F3: format names resolve for logs (well-known + session cache).
    #[test]
    fn f3_format_names() {
        assert_eq!(format_name(CF_UNICODETEXT), "CF_UNICODETEXT");
        assert_eq!(format_name(CF_TEXT), "CF_TEXT");
        assert_eq!(format_name(CF_HDROP), "CF_HDROP");
        let id = register_format("Preferred DropEffect");
        assert_eq!(format_name(id), "Preferred DropEffect");
        assert_eq!(format_name(0xC001), "cf=49153");
    }

    #[test]
    fn served_any_text_payload_ignores_metadata_only_reads() {
        let cf_html = 0xC100u32;
        let cf_drop_effect = 0xC101u16;
        // Empty or Preferred DropEffect only (e.g. GPUI IDropTargetHelper) is NOT text consumption.
        assert!(!served_any_text_payload(&[], cf_html));
        assert!(!served_any_text_payload(&[cf_drop_effect], cf_html));
        assert!(!served_any_text_payload(&[CF_HDROP as u16, cf_drop_effect], cf_html));
        // Actual text formats count as consumed.
        assert!(served_any_text_payload(&[CF_UNICODETEXT as u16], cf_html));
        assert!(served_any_text_payload(&[CF_TEXT as u16], cf_html));
        assert!(served_any_text_payload(&[cf_html as u16], cf_html));
        assert!(served_any_text_payload(&[cf_drop_effect, CF_UNICODETEXT as u16], cf_html));
    }

    #[test]
    fn target_consumed_text_payload_is_scoped_to_final_drop_target_hwnd() {
        let crossed_browser_hwnd: isize = 0x1001;
        let pebrel_gpui_hwnd: isize = 0x2002;
        let notepad_hwnd: isize = 0x3003;
        // Even if another window crossed along the drag path (or Carbon's own
        // WebView2, which is excluded entirely) read CF_UNICODETEXT on DragEnter,
        // Pebrel's HWND never read text and MUST still trigger phantom-COPY fallback.
        assert!(!target_consumed_text_payload(
            &[crossed_browser_hwnd],
            pebrel_gpui_hwnd
        ));
        assert!(!target_consumed_text_payload(&[], pebrel_gpui_hwnd));
        assert!(!target_consumed_text_payload(&[notepad_hwnd], 0));
        // When the actual drop target itself rendered text, it counts as consumed.
        assert!(target_consumed_text_payload(
            &[crossed_browser_hwnd, notepad_hwnd],
            notepad_hwnd
        ));
    }

    #[test]
    fn phantom_copy_triggers_text_drop_fallback_while_real_copy_does_not() {
        // GPUI (Pebrel, Zed, etc.): DRAGDROP_S_DROP + DROPEFFECT_COPY with 0 text formats served -> fallback!
        assert!(should_trigger_text_drop_fallback(
            true,
            DRAGDROP_S_DROP,
            DROPEFFECT_COPY,
            false,
            true,
            false,
        ));
        // Genuine OLE target (Notepad, Chrome input, VS Code editor): text was served -> NO fallback!
        assert!(!should_trigger_text_drop_fallback(
            true,
            DRAGDROP_S_DROP,
            DROPEFFECT_COPY,
            true,
            true,
            false,
        ));
        // Explicit DROPEFFECT_NONE on mouse release (Windows Terminal, Orca, OpenCode, etc.) -> fallback!
        assert!(should_trigger_text_drop_fallback(
            true,
            DRAGDROP_S_CANCEL,
            DROPEFFECT_NONE,
            false,
            true,
            false,
        ));
        // Escape-cancelled or mouse-not-released -> NEVER fallback!
        assert!(!should_trigger_text_drop_fallback(
            true,
            DRAGDROP_S_DROP,
            DROPEFFECT_COPY,
            false,
            true,
            true,
        ));
        assert!(!should_trigger_text_drop_fallback(
            true,
            DRAGDROP_S_DROP,
            DROPEFFECT_COPY,
            false,
            false,
            false,
        ));
        // Non-text (image/file HDROP) drags -> NEVER text fallback!
        assert!(!should_trigger_text_drop_fallback(
            false,
            DRAGDROP_S_DROP,
            DROPEFFECT_COPY,
            false,
            true,
            false,
        ));
    }

    #[test]
    fn fallback_copy_cursor_loads_valid_ole_drag_cursor() {
        let cur = fallback_copy_cursor();
        assert!(!cur.0.is_null(), "fallback drag cursor must resolve to a valid HCURSOR");
    }
}
