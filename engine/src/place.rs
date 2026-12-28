//! Where a summoned window goes: centred, at the text caret, or at the pointer.
use crate::{expansion, paste};

/// Top-left, in pixels, for a window of `size` points with `margin` clear points left of and above it.
pub fn origin(mode: &str, size: (f32, f32), margin: (f32, f32)) -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (px, py) = paste::get_cursor_position();
    let caret = if mode == "caret" { expansion::probe_active_caret_with_source().map(|(p, _)| p) } else { None };
    let anchor = caret.or((mode == "cursor").then_some((px, py)));
    let (x, y) = anchor.unwrap_or((px, py));
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut _y) = (96u32, 96u32);
    // SAFETY: plain queries with valid out pointers.
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(m, &mut info);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
    }
    let (r, m) = (info.rcWork, info.rcMonitor);
    fit([r.left, r.top, r.right, r.bottom], ((m.left + m.right) / 2, (m.top + m.bottom) / 2), dpi as f32 / 96.0, anchor, size, margin)
}
/// Near the bottom of the screen the app in front is on, in the middle.
pub fn low(size: (f32, f32), margin: (f32, f32)) -> (i32, i32) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::{HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI}, WindowsAndMessaging::GetForegroundWindow};
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut _y) = (96u32, 96u32);
    // SAFETY: plain queries with valid out pointers.
    unsafe {
        let m = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(m, &mut info);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
    }
    let (r, px) = (info.rcWork, |v: f32| (v * dpi as f32 / 96.0).round() as i32);
    ((r.left + r.right - px(size.0)) / 2 - px(margin.0), r.bottom - px(24.0 + size.1 + margin.1))
}
/// The free part of the screen the pointer is on, in points.
pub fn room() -> (f32, f32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (x, y) = paste::get_cursor_position();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut _y) = (96u32, 96u32);
    // SAFETY: plain queries with valid out pointers.
    let known = unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        GetMonitorInfoW(m, &mut info).as_bool()
    };
    if !known { return (1920.0, 1040.0) }
    let (r, k) = (info.rcWork, dpi.max(96) as f32 / 96.0);
    ((r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k)
}
/// In the very middle of the screen, taskbar and all; or under `anchor`, above it when there is no room below.
fn fit([l, t, r, b]: [i32; 4], (cx, cy): (i32, i32), scale: f32, anchor: Option<(i32, i32)>, size: (f32, f32), margin: (f32, f32)) -> (i32, i32) {
    let px = |v: f32| (v * scale).round() as i32;
    let (w, h, gap, edge) = (px(size.0), px(size.1), px(12.0), px(8.0));
    let (x, y) = match anchor {
        None => (cx - w / 2, cy - h / 2),
        Some((x, y)) => (x - px(28.0), if y + gap + h <= b - edge { y + gap } else { y - gap - px(20.0) - h }),
    };
    let x = x.clamp(l + edge, (r - w - edge).max(l + edge));
    let y = y.clamp(t + edge, (b - h - edge).max(t + edge));
    (x - px(margin.0), y - px(margin.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_stays_on_screen() {
        // 1920 by 1080 with a taskbar of 40.
        let screen = [0, 0, 1920, 1040];
        let card = |a, s| { let (x, y) = fit(screen, (960, 540), s, a, (750.0, 475.0), (60.0, 32.0)); (x + (60.0 * s) as i32, y + (32.0 * s) as i32) };
        assert_eq!(card(None, 1.0), (585, 303));
        for at in [(0, 0), (1919, 1039), (5, 1000), (1900, 20), (900, 600)] { for s in [1.0, 1.25, 1.5] {
            let (x, y) = card(Some(at), s);
            assert!(x >= 0 && y >= 0 && x + (750.0 * s) as i32 <= 1920 && y + (475.0 * s) as i32 <= 1040, "{at:?} {s}: {x},{y}");
        } }
    }
}
