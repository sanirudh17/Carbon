use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow};

/// Which native Windows vibrancy material a window ended up with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Material {
    /// Windows 11 Mica — composited by DWM at OS level, essentially free,
    /// no documented resize/drag performance issues.
    Mica,
    /// Windows 10 Acrylic — documented stutter while resizing/dragging,
    /// mitigated below by suspending the effect during the interaction.
    Acrylic,
}

struct VibrancyState {
    material: Mutex<Option<Material>>,
    last_resize: Mutex<Instant>,
    suspended: AtomicBool,
}

impl VibrancyState {
    fn new() -> Self {
        Self {
            material: Mutex::new(None),
            last_resize: Mutex::new(Instant::now() - Duration::from_secs(60)),
            suspended: AtomicBool::new(false),
        }
    }
}

// Light tints on purpose: the whole point is seeing the blurred screen
// behind the window; heavier alphas collapse back to a solid look.
const ACRYLIC_TINT: (u8, u8, u8, u8) = (12, 13, 16, 100);
const LIGHT_ACRYLIC_TINT: (u8, u8, u8, u8) = (243, 244, 247, 115);

/// Apply native window vibrancy to a window: Acrylic first (true see-through
/// blur of the content behind — the look users expect), falling back to
/// Mica when Acrylic is unavailable. Returns the material applied.
pub fn apply_window_vibrancy(window: &WebviewWindow, dark: bool) -> Option<Material> {
    // Acrylic first — actual backdrop blur like macOS vibrancy/Tincast.
    // Known to lag during resize/drag; the watchdog below suspends it for
    // the duration of the interaction.
    let tint = if dark { ACRYLIC_TINT } else { LIGHT_ACRYLIC_TINT };
    if window_vibrancy::apply_acrylic(window, Some(tint)).is_ok() {
        set_material(window, Some(Material::Acrylic));
        paste_log(window, "acrylic");
        start_resize_watchdog(window.clone());
        return Some(Material::Acrylic);
    }
    // Fallback: Mica. Smooth and cheap, but only subtly wallpaper-tinted.
    if window_vibrancy::apply_mica(window, Some(dark)).is_ok() {
        set_material(window, Some(Material::Mica));
        paste_log(window, "mica");
        return Some(Material::Mica);
    }
    set_material(window, None);
    paste_log(window, "none");
    None
}

/// Re-apply vibrancy from scratch (used after clear/suspend).
pub fn reapply_window_vibrancy(window: &WebviewWindow, dark: bool) {
    let material = material_of(window);
    match material {
        Some(Material::Mica) => {
            let _ = window_vibrancy::apply_mica(window, Some(dark));
        }
        Some(Material::Acrylic) => {
            let tint = if dark { ACRYLIC_TINT } else { LIGHT_ACRYLIC_TINT };
            let _ = window_vibrancy::apply_acrylic(window, Some(tint));
        }
        None => {}
    }
}

/// Re-tint all vibrancy windows after a theme change.
pub fn refresh_theme(app: &tauri::AppHandle, dark: bool) {
    for label in ["main", "overlay"] {
        if let Some(w) = app.get_webview_window(label) {
            reapply_window_vibrancy(&w, dark);
        }
    }
}

/// Force each hidden window's WebView2 to present its first frame while the
/// user can't see it. An un-presented surface renders as a white rectangle
/// the first time the window is shown (the "initial hotkey press flashes"
/// bug). The windows are parked off-screen and shown WITHOUT activation
/// (SW_SHOWNOACTIVATE), then hidden and restored — nothing visible on screen.
pub fn prewarm_first_paint(app: &tauri::AppHandle) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE};
    for label in ["main", "overlay"] {
        let Some(win) = app.get_webview_window(label) else {
            continue;
        };
        if win.is_visible().unwrap_or(false) {
            continue;
        }
        let Ok(hwnd) = win.hwnd() else {
            continue;
        };
        let orig = win.outer_position().ok();
        let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition {
            x: -32000,
            y: -32000,
        }));
        let h_raw: isize = hwnd.0 as isize;
        let h = HWND(h_raw as *mut _);
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        std::thread::sleep(Duration::from_millis(250));
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        if let Some(p) = orig {
            let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition {
                x: p.x,
                y: p.y,
            }));
        }
    }
}

/// Record that a resize/drag interaction is in progress (called from
/// WindowEvent::Resized, which fires continuously during the interaction).
pub fn note_resize(window: &tauri::Window) {
    if let Some(state) = window.app_handle().try_state::<VibrancyGlobal>() {
        if window.label() == "main" {
            *state.main.last_resize.lock().unwrap() = Instant::now();
        }
    }
}

struct VibrancyGlobal {
    main: VibrancyState,
}

/// Install global vibrancy state and apply the effect to the main + overlay
/// windows. Called once from setup.
pub fn init(app: &tauri::App, dark: bool) {
    app.manage(VibrancyGlobal {
        main: VibrancyState::new(),
    });

    for label in ["main", "overlay"] {
        if let Some(w) = app.get_webview_window(label) {
            apply_window_vibrancy(&w, dark);
        }
    }
}

fn set_material(window: &WebviewWindow, m: Option<Material>) {
    if window.label() == "main" {
        if let Some(g) = window.app_handle().try_state::<VibrancyGlobal>() {
            *g.main.material.lock().unwrap() = m;
        }
    }
}

fn material_of(window: &WebviewWindow) -> Option<Material> {
    if window.label() == "main" {
        window
            .app_handle()
            .try_state::<VibrancyGlobal>()
            .and_then(|g| *g.main.material.lock().unwrap())
    } else {
        None
    }
}

fn paste_log(window: &WebviewWindow, what: &str) {
    crate::paste::log_diag(&format!(
        "[VIBRANCY] window='{}' material={}",
        window.label(),
        what
    ));
}

/// Acrylic resize/drag mitigation: while the main window is actively being
/// resized (Resized events within the last 250 ms), clear the Acrylic effect
/// so DWM isn't forced to recomposite the blur every frame; reapply once the
/// interaction settles. Mica needs none of this.
fn start_resize_watchdog(window: WebviewWindow) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(120));
        let Some(g) = window.app_handle().try_state::<VibrancyGlobal>() else {
            continue;
        };
        if material_of(&window) != Some(Material::Acrylic) {
            continue;
        }
        let resizing = g.main.last_resize.lock().unwrap().elapsed() < Duration::from_millis(250);
        let suspended = g.main.suspended.load(Ordering::Relaxed);
        if resizing && !suspended {
            let _ = window_vibrancy::clear_acrylic(&window);
            g.main.suspended.store(true, Ordering::Relaxed);
            paste_log(&window, "acrylic-suspended-for-resize");
        } else if !resizing && suspended {
            let dark = window
                .app_handle()
                .try_state::<crate::settings::SettingsState>()
                .map(|s| s.get().theme != "light")
                .unwrap_or(true);
            reapply_window_vibrancy(&window, dark);
            g.main.suspended.store(false, Ordering::Relaxed);
            paste_log(&window, "acrylic-reapplied");
        }
    });
}