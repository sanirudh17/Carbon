use tauri::{AppHandle, WebviewWindow};

use crate::hotkey;

/// ADDENDUM v19: Rust Choreography Shim (reference implementation).
/// Two commands own ALL cloak/show/hide. Nothing else touches
/// cloak/show/hide:
///   choreo_ack_present -> DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, FALSE)
///   choreo_hide_done   -> DWMWA_CLOAK TRUE, then window.hide()
///   hotkey show path   -> window.show() while cloaked (never uncloak here)

/// Frontend confirmed two presented frames after show: uncloak ONLY here.
#[tauri::command]
pub fn choreo_ack_present(window: WebviewWindow) -> Result<(), String> {
    hotkey::set_window_cloaked(&window, false);
    crate::paste::log_diag(&format!(
        "[CHOREO] ack_present: uncloaked '{}' after verified present.",
        window.label()
    ));
    Ok(())
}

/// Frontend finished its 90ms fade-out: cloak first (flash-safe), then hide.
#[tauri::command]
pub fn choreo_hide_done(app_handle: AppHandle, window: WebviewWindow) -> Result<(), String> {
    hide_window_now(&app_handle, &window);
    Ok(())
}

/// Shared Rust-internal hide path: cloak first (flash-safe), then hide.
/// Used by choreo_hide_done AND all native hide sites (paste flows,
/// CloseRequested) so no bare uncloaked hide() exists anywhere.
pub fn hide_window_now(app_handle: &AppHandle, window: &WebviewWindow) {
    if window.label() == "overlay" {
        hotkey::hide_overlay_window(app_handle);
    } else {
        hotkey::set_window_cloaked(window, true);
        crate::paste::restore_target_window();
        let _ = window.hide();
    }
}

/// Log-only invariant diagnostics (no visual OSD anywhere).

/// Log-only invariant diagnostics (no visual OSD anywhere).
#[tauri::command]
pub fn choreo_log_canary(invariant: String, detail: String) {
    let line = format!("CANARY {}: {}", invariant, detail);
    eprintln!("{}", line);
    crate::paste::log_diag(&line);
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_choreo_preview_dimensions() {
        let (w_compact, h_compact) = (680, 440);
        let (w_expanded, h_expanded) = (1020, 560);
        assert!(w_expanded > w_compact);
        assert!(h_expanded > h_compact);
    }
}
