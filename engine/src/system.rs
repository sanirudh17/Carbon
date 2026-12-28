//! Small Windows services the interface asks for: file dialogs, running apps, updates, the screen's
//! colors. All of these can block, so callers use their own thread.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR};

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Asks where to save, or which file to open. `None` when cancelled.
pub fn ask_file(save: bool, title: &str, name: &str, what: &str, ext: &str) -> Option<PathBuf> {
    let (title, ext_w) = (wide(title), wide(ext));
    // More types to choose from follow the first, as "Text|txt".
    let filter: Vec<u16> = what.split(';').map(|w| { let (name, own) = w.split_once('|').unwrap_or((w, ext)); format!("{name}\0*.{own}\0") }).chain(["\0".to_owned()]).collect::<String>().encode_utf16().collect();
    let mut buf = vec![0u16; 1024];
    for (to, c) in buf.iter_mut().zip(name.encode_utf16()) { *to = c }
    let mut o = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32, hwndOwner: unsafe { GetForegroundWindow() }, lpstrFilter: PCWSTR(filter.as_ptr()), lpstrFile: PWSTR(buf.as_mut_ptr()), nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()), lpstrDefExt: PCWSTR(ext_w.as_ptr()), Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_HIDEREADONLY | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST }, ..Default::default()
    };
    let ok = unsafe { if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) } };
    ok.as_bool().then(|| PathBuf::from(String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])))
}

/// Keeps this program's windows out of screen sharing, recordings and screenshots, or lets them be seen
/// again. They look the same on the screen itself.
pub fn hide_from_capture(on: bool) {
    unsafe extern "system" fn each(h: HWND, on: LPARAM) -> BOOL {
        unsafe {
            let mut p = 0u32;
            GetWindowThreadProcessId(h, Some(&mut p));
            if p == std::process::id() {
                let mut now = 0u32;
                let want = if on.0 != 0 { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
                let known = GetWindowDisplayAffinity(h, &mut now).is_ok();
                if !known || now != want.0 { let _ = SetWindowDisplayAffinity(h, want); }
            }
        }
        true.into()
    }
    unsafe { EnumWindows(Some(each), LPARAM(isize::from(on))).ok() };
}

/// Programs with a window right now, by file name ("Signal.exe"), in alphabetical order.
pub fn running_apps() -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && let Some(name) = crate::paste::get_window_exe_name(h) { (*(to.0 as *mut Vec<String>)).push(name) }
        }
        true.into()
    }
    let mut list: Vec<String> = vec![];
    unsafe { EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize)).ok() };
    list.sort_by_key(|x| x.to_lowercase());
    list.dedup_by_key(|x| x.to_lowercase());
    let own = ["explorer.exe", "applicationframehost.exe", "textinputhost.exe", "systemsettings.exe", "shellexperiencehost.exe", "searchhost.exe", "carbon.exe"];
    list.retain(|x| !own.contains(&&*x.to_lowercase()));
    list
}

/// True for the first Carbon to start. A later one asks the first to show itself and should quit.
/// `show` runs on its own thread each time that happens.
pub fn only_one(id: &str, show: impl Fn() + Send + 'static) -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    unsafe {
        // The event outlives this call on purpose: it is the mark that a Carbon is running.
        let Ok(bell) = CreateEventW(None, false, false, PCWSTR(wide(&format!("Local\\{id}")).as_ptr())) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS { SetEvent(bell).ok(); return false }
        let bell = bell.0 as usize;
        std::thread::spawn(move || while WaitForSingleObject(windows::Win32::Foundation::HANDLE(bell as _), INFINITE) == WAIT_OBJECT_0 { show() });
        true
    }
}

/// Lets the person click any point of the screen and answers with its color; `live` gets the color
/// under the pointer meanwhile. The click goes to no other app. `None` after Esc or a minute.
pub fn pick_pixel(mut live: impl FnMut([u8; 3])) -> Option<[u8; 3]> {
    use std::cell::Cell;
    use windows::Win32::Foundation::{LRESULT, POINT, WPARAM};
    thread_local! { static DONE: Cell<Option<bool>> = const { Cell::new(None) }; }
    unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code >= 0 {
            match w.0 as u32 { WM_LBUTTONDOWN => return LRESULT(1), WM_LBUTTONUP => { DONE.set(Some(true)); return LRESULT(1) } _ => {} }
        }
        unsafe { CallNextHookEx(None, code, w, l) }
    }
    unsafe extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        // 27 is Esc. Its release still passes, which no app reacts to.
        if code >= 0 && w.0 as u32 == WM_KEYDOWN && unsafe { (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode } == 27 { DONE.set(Some(false)); return LRESULT(1) }
        unsafe { CallNextHookEx(None, code, w, l) }
    }
    DONE.set(None);
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let a = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0).ok()?;
        let b = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), module, 0);
        let timer = SetTimer(None, 0, 30, None);
        let (start, mut last, mut m) = (std::time::Instant::now(), None, MSG::default());
        while DONE.get().is_none() && start.elapsed().as_secs() < 60 && GetMessageW(&mut m, None, 0, 0).as_bool() {
            let mut p = POINT::default();
            if GetCursorPos(&mut p).is_ok() && let Some(c) = pixel(p.x, p.y) && last != Some(c) { last = Some(c); live(c) }
        }
        KillTimer(None, timer).ok();
        UnhookWindowsHookEx(a).ok();
        if let Ok(b) = b { UnhookWindowsHookEx(b).ok(); }
        last.filter(|_| DONE.get() == Some(true))
    }
}

/// The color of one screen pixel.
pub fn pixel(x: i32, y: i32) -> Option<[u8; 3]> {
    use windows::Win32::Graphics::Gdi::{CLR_INVALID, GetDC, GetPixel, ReleaseDC};
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        (c.0 != CLR_INVALID).then(|| [c.0 as u8, (c.0 >> 8) as u8, (c.0 >> 16) as u8])
    }
}

// ---- Updates ----

const FEED: &str = "https://github.com/sanirudh17/Carbon/releases/latest/download/latest.json";
/// Public half of the key every Carbon release is signed with.
const KEY: &str = "RWRTzA7sKHYejYlZ8yFiU7RoZPBDdK6gFqnVpbo1g8+tPKc0zIJL03Zu";
#[derive(Clone, Debug)]
pub struct Release { pub version: String, pub notes: Vec<String>, pub url: String, pub signature: String }

fn download(url: &str, to: &Path) -> Result<(), String> {
    let (url, to) = (wide(url), wide(&to.to_string_lossy()));
    unsafe { windows::Win32::System::Com::Urlmon::URLDownloadToFileW(None, PCWSTR(url.as_ptr()), PCWSTR(to.as_ptr()), 0, None) }.map_err(|_| "Couldn’t reach GitHub. Check your connection.".to_owned())
}
fn numbers(v: &str) -> Vec<u32> { v.trim_start_matches('v').split('.').map(|x| x.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)).collect() }
pub fn newer(there: &str, here: &str) -> bool { numbers(there) > numbers(here) }
pub fn read_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let win = &v["platforms"]["windows-x86_64"];
    let notes = v["notes"].as_str().unwrap_or("").lines().map(|l| l.trim().trim_start_matches(['-', '*', '#', ' ']).replace("**", "")).filter(|l| !l.is_empty()).collect();
    Some(Release { version: v["version"].as_str()?.trim_start_matches('v').into(), notes, url: win["url"].as_str()?.into(), signature: win["signature"].as_str()?.into() })
}
pub fn latest() -> Result<Release, String> {
    let file = std::env::temp_dir().join(format!("carbon-latest-{}.json", std::process::id()));
    // The version in the address keeps Windows from answering with an old saved copy.
    let r = download(&format!("{FEED}?t={}", chrono::Utc::now().timestamp()), &file).and_then(|_| std::fs::read_to_string(&file).map_err(|e| e.to_string()));
    std::fs::remove_file(&file).ok();
    read_release(&r?).ok_or_else(|| "The update information couldn’t be read.".into())
}
/// Downloads an update and checks its signature. Nothing unsigned is ever run.
pub fn fetch(r: &Release) -> Result<PathBuf, String> {
    use base64::Engine;
    if !r.url.starts_with("https://github.com/sanirudh17/Carbon/") { return Err("The update points somewhere unexpected, so it was not downloaded.".into()) }
    let file = std::env::temp_dir().join(format!("Carbon-{}-setup.exe", numbers(&r.version).iter().map(u32::to_string).collect::<Vec<_>>().join(".")));
    download(&r.url, &file)?;
    let checked = (|| {
        let sig = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(r.signature.trim()).ok()?).ok()?;
        let key = minisign_verify::PublicKey::from_base64(KEY).ok()?;
        key.verify(&std::fs::read(&file).ok()?, &minisign_verify::Signature::decode(&sig).ok()?, true).ok()
    })();
    if checked.is_none() { std::fs::remove_file(&file).ok(); return Err("The update’s signature didn’t match, so it was deleted.".into()) }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("0.1.24", "0.1.23") && newer("0.10.0", "0.9.9") && newer("v1.0", "0.9"));
        assert!(!newer("0.1.23", "0.2.0") && !newer("0.2.0", "0.2.0"));
    }
    #[test]
    fn release_information() {
        let r = read_release(r###"{"version":"0.1.24","notes":"## New\n- **Faster** search\n","platforms":{"windows-x86_64":{"url":"https://x/y.exe","signature":"abc"}}}"###).unwrap();
        assert_eq!((&*r.version, r.notes), ("0.1.24", vec!["New".to_owned(), "Faster search".into()]));
        assert!(read_release("{}").is_none());
    }
    #[test]
    fn signing_key_is_readable() {
        // The same key the released app carries in its configuration.
        assert!(minisign_verify::PublicKey::from_base64(KEY).is_ok());
    }
}

/// Whether a key came from a program, Carbon's own pastes included, and not from the keyboard.
/// Debug builds take keys with the live tests' mark as real ones.
pub fn simulated(k: &windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT) -> bool {
    k.flags.0 & windows::Win32::UI::WindowsAndMessaging::LLKHF_INJECTED.0 != 0 && !(cfg!(debug_assertions) && k.dwExtraInfo == 0xCA4B)
}
