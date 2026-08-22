use std::ffi::c_void;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::PWSTR;

/// Resolve the full path of a running process executable by image name
/// (e.g. "chrome.exe") via a Toolhelp process snapshot.
fn resolve_exe_path(app_name: &str) -> Option<String> {
    let wanted = app_name.to_lowercase();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let pname = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                if pname == wanted || wanted.ends_with(&format!("\\{pname}")) {
                    if let Ok(h) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                    {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(
                            h,
                            PROCESS_NAME_FORMAT(0),
                            PWSTR(buf.as_mut_ptr()),
                            &mut len,
                        )
                        .is_ok()
                            && len > 0
                        {
                            let path = String::from_utf16_lossy(&buf[..len as usize]);
                            let _ = windows::Win32::Foundation::CloseHandle(h);
                            return Some(path);
                        }
                        let _ = windows::Win32::Foundation::CloseHandle(h);
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
    }
    None
}

/// Minimal PATH search for <name> / <name>.exe when the process isn't running.
fn which_search(name: &str) -> Option<String> {
    let path_var = std::env::var("PATH").unwrap_or_default();
    for dir in path_var.split(';') {
        for cand in [name.to_string(), format!("{name}.exe")] {
            let p = PathBuf::from(dir).join(&cand);
            if p.is_file() {
                return Some(p.to_string_lossy().to_string());
            }
        }
    }
    None
}

/// Extract the large (taskbar-style) icon of an executable as PNG bytes.
fn extract_icon_png(exe_path: &str) -> Option<Vec<u8>> {
    unsafe {
        let wpath: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();

        let mut fi = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            windows::core::PCWSTR(wpath.as_ptr()),
            Default::default(),
            Some(&mut fi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || fi.hIcon.is_invalid() {
            return None;
        }
        let png = hicon_to_png(fi.hIcon);
        let _ = DestroyIcon(fi.hIcon);
        png
    }
}

unsafe fn hicon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    GetIconInfo(hicon, &mut info).ok()?;

    if info.hbmColor.is_invalid() {
        let _ = DeleteObject(info.hbmMask);
        return None;
    }

    let mut bm = BITMAP::default();
    if GetObjectW(
        info.hbmColor,
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut BITMAP as *mut c_void),
    ) == 0
    {
        let _ = DeleteObject(info.hbmColor);
        let _ = DeleteObject(info.hbmMask);
        return None;
    }
    let (w, h) = (bm.bmWidth.max(0), bm.bmHeight.abs().max(0));

    let hdc = CreateCompatibleDC(None);
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // Negative height → top-down rows, no manual flip needed.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    let rows = GetDIBits(
        hdc,
        info.hbmColor,
        0,
        h as u32,
        Some(buf.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    let _ = DeleteObject(info.hbmColor);
    let _ = DeleteObject(info.hbmMask);
    if rows == 0 {
        return None;
    }

    // BGRA → RGBA. If the icon carries no alpha channel at all, treat it as
    // fully opaque (24-bit legacy icons come back with a zeroed alpha byte).
    let mut any_alpha = false;
    for px in buf.chunks_exact_mut(4) {
        px.rotate_left(1); // BGRA -> RGBA
        if px[3] != 0 {
            any_alpha = true;
        }
    }
    if !any_alpha {
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    let img = image::RgbaImage::from_raw(w as u32, h as u32, buf)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn cache_path(app: &AppHandle, source: &str) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?.join("icons");
    fs::create_dir_all(&dir).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.to_lowercase().hash(&mut hasher);
    Some(dir.join(format!("{:016x}.png", hasher.finish())))
}

/// Tauri command: return the absolute path of the cached PNG for a source
/// app's icon, extracting it once from the app's executable on first ask.
#[tauri::command]
pub fn get_app_icon(app: tauri::AppHandle, source: String) -> Result<Option<String>, String> {
    let source = source.trim();
    if source.is_empty() {
        return Ok(None);
    }
    let path = match cache_path(&app, source) {
        Some(p) => p,
        None => return Ok(None),
    };
    if path.exists() {
        return Ok(Some(path.to_string_lossy().to_string()));
    }

    let exe = resolve_exe_path(source).or_else(|| which_search(source));
    let Some(exe) = exe else {
        return Ok(None);
    };

    let Some(png) = extract_icon_png(&exe) else {
        return Ok(None);
    };
    fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}
