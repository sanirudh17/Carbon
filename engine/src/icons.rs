//! The icon of each app clips come from, taken once from its program file and kept as a PNG.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

fn name(exe: &str) -> String { exe.trim().to_lowercase().trim_end_matches(".exe").chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect() }
pub fn file(exe: &str) -> PathBuf { crate::paths::data().join("app-icons").join(name(exe) + ".png") }

/// Keeps the icon of the program at `path`, unless there is one already.
pub fn remember(path: &Path) {
    static SEEN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
    if !SEEN.lock().map(|mut s| s.insert(path.to_owned())).unwrap_or(false) { return }
    let path = path.to_owned();
    std::thread::spawn(move || {
        let Some(exe) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
        let to = file(&exe);
        if to.exists() { return }
        let Some(img) = extract(&path, 64) else { return };
        if let Some(dir) = to.parent() { std::fs::create_dir_all(dir).ok(); }
        // Written aside first, so a half-written file is never read.
        let part = to.with_extension("part");
        if img.save_with_format(&part, image::ImageFormat::Png).is_ok() { std::fs::rename(part, to).ok(); }
    });
}

pub fn extract(path: &Path, size: i32) -> Option<image::RgbaImage> {
    let mut wide = [0u16; 260];
    for (to, c) in wide.iter_mut().take(259).zip(path.to_string_lossy().encode_utf16()) { *to = c }
    let mut icon = [HICON::default()];
    unsafe {
        if PrivateExtractIconsW(&wide, 0, size, size, Some(&mut icon), None, 0) != 1 || icon[0].is_invalid() { return None }
        let img = pixels(icon[0], size);
        DestroyIcon(icon[0]).ok();
        img
    }
}
unsafe fn pixels(icon: HICON, size: i32) -> Option<image::RgbaImage> {
    unsafe {
        let mut parts = ICONINFO::default();
        GetIconInfo(icon, &mut parts).ok()?;
        let dc = CreateCompatibleDC(None);
        let read = |bmp: HBITMAP| {
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut v = vec![0u8; (size * size * 4) as usize];
            (GetDIBits(dc, bmp, 0, size as u32, Some(v.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) == size).then_some(v)
        };
        let (color, mask) = (read(parts.hbmColor), read(parts.hbmMask));
        let _ = (DeleteDC(dc), DeleteObject(parts.hbmColor), DeleteObject(parts.hbmMask));
        let mut v = color?;
        // Icons from before Windows XP have no transparency of their own, only a mask.
        if v.chunks_exact(4).all(|p| p[3] == 0) { for (p, m) in v.chunks_exact_mut(4).zip(mask?.chunks_exact(4)) { p[3] = if m[0] == 0 { 255 } else { 0 } } }
        v.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        image::RgbaImage::from_raw(size as u32, size as u32, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn takes_an_icon_from_a_program() {
        let img = extract(Path::new(r"C:\Windows\explorer.exe"), 64).unwrap();
        let solid = img.pixels().filter(|p| p[3] > 200).count();
        assert!(img.dimensions() == (64, 64) && solid > 400 && solid < 4096, "{solid} solid pixels");
        assert!(extract(Path::new(r"C:\nothing.exe"), 64).is_none());
    }
    #[test]
    fn names_are_safe_files() { assert_eq!(name("Code.EXE"), "code"); assert_eq!(name(r"..\a:b.exe"), ".._a_b") }
}
