#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod ask;
#[cfg(test)]
mod checks;
mod demo;
mod features;
mod grid;
mod icons;
mod library;
mod live;
mod model;
mod overlay;
mod pics;
mod prefs;
mod query;
mod reader;
mod remind;
mod rich;
mod sheets;
mod syntax;
mod theme;
mod ui;
mod work;

use app::Carbon;
use rune::{App, AppSpec, Cx, El, SurfaceFit, WindowOptions, el};
use ui::Behind;

const FONTS: &[&[u8]] = &[include_bytes!("../assets/fonts/schibsted-grotesk.ttf"), include_bytes!("../assets/fonts/schibsted-grotesk-italic.ttf"), include_bytes!("../assets/fonts/geist-mono.ttf")];

fn overlay_view(s: &Carbon, cx: &mut Cx<Carbon>) -> El {
    ui::begin(s, cx);
    if !s.stage || s.page != app::Page::Library { ui::find_glass(cx, "under-overlay") }
    if s.stage {
        let mut desk = el().w_full().h_full();
        if let Some(w) = &s.wall { desk = desk.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).pixels_fit(w.pixels(), SurfaceFit::Fill)) }
        if s.page == app::Page::Library { return desk.child(library::view(s, cx).absolute(80.0 - overlay::MARGIN[0], 70.0 - overlay::MARGIN[1])) }
        if s.page == app::Page::Settings { return desk.child(prefs::view(s, cx).absolute(110.0 - overlay::MARGIN[0], 78.0 - overlay::MARGIN[1])) }
        if s.typing.is_some() { return desk.child(features::typing_card(s, Behind::App(30.0)).absolute(360.0, 200.0)) }
        if s.asking.is_some() { return desk.child(ask::card(s, Behind::App(30.0)).absolute(360.0, 200.0)) }
        return desk.child(overlay::window(s, Behind::Flat(30.0)).absolute(185.0, 112.0));
    }
    let [x, y, _] = overlay::MARGIN;
    let card = overlay::window(s, Behind::Desktop).absolute(x, y).key(format!("overlay-{}", s.opens));
    let card = card.transition(rune::Transition::scale(0.985).combined(rune::Transition::offset(0.0, 6.0)).combined(rune::Transition::opacity())).transition_motion(ui::enter(), rune::Anim::INSTANT);
    el().w_full().h_full().on_background_press(|s: &mut Carbon, tx: &mut rune::Tx| s.hide_overlay(tx)).child(card)
}

/// Rune's own picture and inspection modes run without the engine.
fn headless() -> bool { std::env::args().any(|a| ["--snap", "--tree", "--script", "--list-scenes", "--list-windows", "--scene", "--trace", "--strip", "--video"].contains(&a.as_str())) }

fn main() {
    // An agent started it, to read clips.
    if std::env::args().nth(1).as_deref() == Some("--mcp") { return carbon_engine::agents::serve(carbon_engine::paths::data()) }
    let [x, top, bottom] = overlay::MARGIN;
    let spec = AppSpec {
        fonts: FONTS,
        families: ("Schibsted Grotesk", "Geist Mono"),
        scenes: demo::SCENES,
        on_key: Some(|s, e, tx| prefs::pressed(s, e, tx, |s, e, tx| overlay::stray_key(s, model::At::Overlay, e, tx))),
        setup: Some(|s, waker| { s.pics.start(waker); s.badge = s.pics.load(include_bytes!("../assets/demo/badge.png")); s.walls = [s.pics.load(include_bytes!("../assets/demo/wall-small.jpg")), s.pics.load(include_bytes!("../assets/demo/wall-light-small.jpg"))]; if let Some(e) = &s.engine { e.window.update(|s: &mut Carbon, _: &mut rune::Tx| s.launched()); } }),
        ..AppSpec::new("Carbon", (overlay::W + x * 2.0, overlay::H + top + bottom), Carbon::new, overlay_view)
    };
    // The window is made at the size it is drawn at.
    let spec = if headless() { spec } else { let z = live::saved_size(); AppSpec { size: (spec.size.0 * z, spec.size.1 * z), ..spec } };
    let mut app = App::new(spec).prewarm_shaders([ui::liquid_spec()])
        // Made ready at launch, or the first window to open waits for them.
        .prewarm_effects(rune::PrewarmEffects::BACKDROP_BLUR | rune::PrewarmEffects::ISOLATION | rune::PrewarmEffects::LAYER_BLUR | rune::PrewarmEffects::MASK).window_options(WindowOptions::default().borderless(true).transparent(true).always_on_top(true).resizable(false)
        .windows(|w| w.tool_window(true).undecorated_shadow(false).exclude_from_capture(!headless() && live::hides())));
    if !headless() {
        carbon_engine::paste::install_crash_hook();
        let window = app.handle();
        let first = window.clone();
        // Starting Carbon again brings the running one forward. One with a data folder of its own is another Carbon.
        if carbon_engine::paths::is_release() && std::env::var_os("CARBON_DATA").is_none() && !carbon_engine::system::only_one("Carbon.Running", move || { first.update(|s: &mut Carbon, tx: &mut rune::Tx| if !s.lib.shown { s.summon_library(tx) }); }) { return }
        let engine = match live::Engine::start(window) { Ok(e) => e, Err(why) => { eprintln!("Carbon can't start: {why}"); std::process::exit(1) } };
        app = app.windowless().on_window(live::is_main)
            .on_focus(|s: &mut Carbon, on, tx| if !on { s.lost_focus(tx) })
            .init(move || { let mut s = Carbon::new(); s.prefs.set = engine.settings.get(); s.engine = Some(engine); s.restyle(); s.load_layout(); s.reload(); s });
    }
    app.run();
}
