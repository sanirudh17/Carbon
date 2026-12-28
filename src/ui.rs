//! Shared parts, one for one with `design/ui.mjs`.
//!
//! CSS borders sit inside the box and take space; Rune's don't. Every padding here is therefore
//! the design's padding plus its 1pt border.
use crate::theme::Theme;
use crate::app::Carbon;
use rune::{Anim, Color, Curve, Easing, El, Family, Icon, IntoTextStr, Shadow, Spring, TextStyle, Transition, Tx, col, el, icon, row, text};
use std::f32::consts::{FRAC_PI_2, PI};

pub const SANS: Family = Family::Sans;
pub const MONO: Family = Family::Mono;

/// Heights and lines are multiples of 4, so their edges and middles land on whole pixels at 100, 125,
/// 150 and 200% and nothing centred is a pixel out.
pub const fn sans(size: f32, weight: f32, line: f32) -> TextStyle { TextStyle::new(size, weight).lh(line) }
pub const fn mono(size: f32, line: f32) -> TextStyle { TextStyle::new(size, 400.0).lh(line).mono() }
pub const BODY: TextStyle = sans(13.0, 400.0, 20.0);
pub const BODY_M: TextStyle = sans(13.0, 450.0, 20.0);
pub const BODY_S: TextStyle = sans(13.0, 500.0, 20.0);
pub const LABEL: TextStyle = sans(12.0, 450.0, 20.0);
pub const TITLE: TextStyle = sans(14.0, 400.0, 24.0);
/// The heading of a sheet or a page.
pub const HEAD: TextStyle = sans(14.0, 550.0, 24.0);

pub fn t(s: impl IntoTextStr, style: TextStyle, color: Color) -> El { halo(text(s).font(style).color(color)) }
/// On very clear glass words may stand on anything at all, so they bring a soft ground of their own, as the
/// names under the icons on a desktop do. On denser glass and on Solid there is none.
pub fn halo(e: El) -> El {
    let (light, much) = HALO.get();
    if much < 0.02 { return e }
    let c = if light { Color::WHITE } else { Color::BLACK };
    e.text_shadow(0.0, 0.0, 3.0, c.alpha(0.85 * much)).text_shadow(0.0, 0.5, 10.0, c.alpha(0.75 * much))
}
pub fn hrow() -> El { row().items_center() }
pub fn ic(i: &'static Icon, size: f32, color: Color) -> El { icon(i, size).color(color) }
pub fn vline(k: &Theme) -> El { el().size(1.0, 14.0).mx(4.0).fill(k.line) }
pub fn hline(k: &Theme) -> El { el().h(1.0).w_full().fill(k.line) }
pub fn inset(y: f32, color: Color) -> Shadow { Shadow { x: 0.0, y, blur: 0.0, spread: 0.0, color, inset: true } }
pub fn drop(y: f32, blur: f32, spread: f32, color: Color) -> Shadow { Shadow { x: 0.0, y, blur, spread, color, inset: false } }

thread_local! { static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) } }
thread_local! { static HAZE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) } }
thread_local! { static SIDE: std::cell::Cell<u32> = const { std::cell::Cell::new(50) } }
thread_local! { static HALO: std::cell::Cell<(bool, f32)> = const { std::cell::Cell::new((false, 0.0)) } }
thread_local! { static CHANGED: std::cell::RefCell<std::collections::BTreeMap<String, String>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) } }
/// First thing in a window's view: how large everything is drawn, how many pixels a point then has,
/// whether things move, and which shortcuts were changed.
pub fn begin(s: &Carbon, cx: &mut rune::Cx<Carbon>) {
    cx.zoom(s.size());
    SCALE.set(cx.env().scale);
    HAZE.set(haze(s.prefs.set.glass_blur, s.prefs.set.glass_strength));
    SIDE.set(s.prefs.set.sidebar_strength);
    HALO.set((s.look.light, if s.look.glass { ((0.72 - s.theme().win.a) / 0.72).clamp(0.0, 1.0) } else { 0.0 }));
    if s.prefs.set.reduce_motion { cx.reduced_motion(true) }
    CHANGED.with(|c| if *c.borrow() != s.prefs.set.shortcuts { *c.borrow_mut() = s.prefs.set.shortcuts.clone() });
}
/// A size close to `inner` that can stand exactly in the middle of `outer`: both have an odd or both
/// an even number of pixels, so nothing centred is ever half a pixel out.
pub fn fit(outer: f32, inner: f32) -> f32 {
    let s = SCALE.get();
    let (o, i) = ((outer * s).round(), (inner * s).round());
    (if (o - i) as i32 % 2 == 0 { i } else { i + 1.0 }) / s
}

/// How tall a button with a line of words is, near `h`: as many pixels over the words as under them.
pub fn tall(h: f32) -> f32 { fit(20.0, h) }

/// What can be pressed stands a little off its ground: lit from above, with a thin bright rim, a dark ring around
/// that and a soft shadow under it. Pressed, it gives.
pub trait Lifted { fn lit(self, k: &Theme, much: f32) -> El; fn rimmed(self, k: &Theme, much: f32) -> El; fn lifted(self, k: &Theme) -> El; }
impl Lifted for El {
    fn lit(self, k: &Theme, much: f32) -> El {
        let (top, rim, ring, under) = if k.look.light { (0.95, Color::WHITE.alpha(0.90), Color::BLACK.alpha(0.13), Color::BLACK.alpha(0.13)) } else { (0.085 * much, Color::WHITE.alpha(0.11 * much), Color::BLACK.alpha(0.42), Color::BLACK.alpha(0.40)) };
        self.linear_gradient(PI, [(0.0, Color::WHITE.alpha(top)), (1.0, Color::WHITE.alpha(if k.look.light { 0.30 } else { 0.0 }))]).shadow_outside()
            .box_shadow(inset(1.0, rim)).box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: ring, inset: false }).box_shadow(drop(1.5, 3.0, 0.0, under))
    }
    /// The same with a rim as wide all the way round, for what holds something that must sit in its very middle.
    fn rimmed(self, k: &Theme, much: f32) -> El {
        let (top, rim, ring, under) = if k.look.light { (0.95, Color::WHITE.alpha(0.90), Color::BLACK.alpha(0.13), Color::BLACK.alpha(0.13)) } else { (0.07 * much, Color::WHITE.alpha(0.075 * much), Color::BLACK.alpha(0.42), Color::BLACK.alpha(0.40)) };
        self.linear_gradient(PI, [(0.0, Color::WHITE.alpha(top)), (1.0, Color::WHITE.alpha(if k.look.light { 0.30 } else { 0.0 }))]).shadow_outside()
            .box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: rim, inset: true }).box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: ring, inset: false }).box_shadow(drop(1.5, 3.0, 0.0, under))
    }
    fn lifted(self, k: &Theme) -> El { self.fill(k.fill).hover_fill(k.select).lit(k, 1.0).press_scale(0.97) }
}

/// One keycap, small enough to sit quietly in a pill. `on` marks the key that commits.
pub fn key(k: &Theme, s: &str, on: bool) -> El {
    let ink = if on { k.accent_ink } else { k.text };
    let h = fit(PILL, 16.0);
    let cap = hrow().justify_center().min_w(h).h(h).radius(4.5).px(if s.chars().count() == 1 { 3.0 } else { 5.0 });
    let cap = if on { cap.fill(k.accent).box_shadow(inset(1.0, Color::WHITE.alpha(0.28))) } else { cap.fill(if k.look.light { k.select } else { Color::WHITE.alpha(0.13) }).lit(k, 1.0) };
    cap.child(if s == "↵" { ic(&crate::icons::ARROW_TURN_BACKWARD_BOLD, fit(h, 10.0), ink) } else { t(s.to_owned(), TextStyle { weight: 500.0, ..mono(10.0, h) }, ink) })
}
/// The same for a page full of them: flat and quiet, so the names are what is read.
pub fn flat_key(k: &Theme, s: &str) -> El {
    let h = fit(PILL, 18.0);
    let cap = hrow().justify_center().min_w(h).h(h).radius(5.0).px(if s.chars().count() == 1 { 4.0 } else { 6.0 }).fill(k.fill);
    cap.child(if s == "↵" { ic(&crate::icons::ARROW_TURN_BACKWARD_BOLD, fit(h, 10.0), k.text_2) } else { t(s.to_owned(), sans(11.0, 450.0, h), k.text_2) })
}
/// Keycaps of a shortcut, named by what it is when Carbon comes; one that was changed shows its new keys.
pub fn keys(k: &Theme, list: &[&'static str], on: bool) -> El {
    let own = list.iter().map(|x| match *x { "↵" => "Enter", "Del" => "Delete", x => x }).collect::<Vec<_>>().join("+");
    if let Some(new) = CHANGED.with(|c| c.borrow().get(&own).cloned()) { return crate::prefs::caps_of(&new).iter().fold(hrow().gap(4.0), |r, s| r.child(key(k, s, on))) }
    list.iter().fold(hrow().gap(4.0), |r, s| r.child(key(k, s, on)))
}

/// Height of the floating pills, and how far above the edge what opens over them stands.
pub const PILL: f32 = 28.0;
/// Space between a pill and the edges of its window.
pub const EDGE: f32 = 10.0;
pub const OVER: f32 = PILL + EDGE + 8.0;
/// The strip along the bottom that belongs to the pills. Previews end above it.
pub const FOOT: f32 = PILL + EDGE * 2.0;
/// The floating pill used along the bottom of every surface: solid glass, frosted and dense, in the
/// solid look; liquid glass, clear and bent at the rim, in the glass one (`liquid` does the bending).
pub fn pill(k: &Theme) -> El {
    let through = if k.look.glass { rune::BackdropBlur::new(4.0).saturate(1.4) } else { rune::BackdropBlur::new(9.0).saturate(1.5) };
    // Everything in it moves to the pixel grid as one piece, so what is centred stays centred at any scale.
    hrow().paint_contained_self().h(PILL).radius(PILL / 2.0).shadow_outside().backdrop_blur(through)
        .fill(k.raised.alpha(if k.look.glass { (k.raised.a + 0.08).min(1.0) } else { 0.88 }))
        .rimmed(k, 1.0).box_shadow(drop(8.0, 20.0, -8.0, k.shadow))
}
/// The edge of what stands on a window: a line as faint at the top as at the bottom, so it settles into
/// what is around it. `on`: it is the one being worked in.
pub fn edged(k: &Theme, e: El, on: bool) -> El { e.border(1.0, hem(k, if on { 2.0 } else { 0.75 })) }
/// The line around a window, a menu or a pill, the same all the way round.
fn hem(k: &Theme, much: f32) -> Color {
    let ink = if k.look.light { Color::BLACK } else { Color::WHITE };
    ink.alpha(if k.look.light { 0.09 } else if k.look.glass { 0.10 } else { 0.08 } * much)
}

/// What is taller than its place: `place` says where it is and how large, `inside` is what moves in it. With
/// more than fits there is a thin bar at its right edge, which can be dragged.
pub fn scrolls(k: &Theme, place: El, inside: El) -> El {
    use rune_kit::ScrollBar;
    place.scroll(rune::ScrollSpec { stick_bottom: false }).child(inside).scroll_bar_styled(bar(k))
}
/// The same for lines too long to fit, which move sideways.
pub fn sideways(k: &Theme, place: El, inside: El) -> El {
    use rune_kit::ScrollBar;
    place.scroll_x().child(inside).scroll_bar_styled(bar(k).horizontal())
}
pub fn bar(k: &Theme) -> rune_kit::ScrollBarStyle {
    // There while something moves, and gone again a moment after.
    rune_kit::ScrollBarStyle::menu_scroll(k.text_3.alpha(0.50), k.text_3.alpha(0.85)).inside().width(3.0).hover_width(5.0).min_thumb(28.0)
        .hold(std::time::Duration::from_millis(2500)).fade(Curve::tween(0.10, Easing::EASE_OUT), Curve::tween(0.35, Easing::EASE_OUT))
}

// ---- Liquid glass ----

thread_local! { static LENSES: std::cell::RefCell<Vec<[f32; 4]>> = const { std::cell::RefCell::new(Vec::new()) } }
pub fn liquid_spec() -> rune::ShaderSpec { thread_local! { static SPEC: rune::ShaderSpec = rune::ShaderSpec::new(include_str!("glass.wgsl")); } SPEC.with(Clone::clone) }
/// Notes where the glass of a window stands over `pane`, for `liquid`. First thing in a window's view.
pub fn find_glass(cx: &rune::Cx<Carbon>, pane: &str) {
    let found = if let Some(o) = cx.layout(pane) {
        ["tabs", "actions"].iter().filter_map(|key| cx.layout(key)).map(|r| [r[0] - o[0], r[1] - o[1], r[2], r[3]]).collect()
    } else { vec![] };
    LENSES.with(|l| *l.borrow_mut() = found);
}
/// What a window's glass stands on. It bends a little under every pill and catches the light at the rim, in the
/// solid look only just.
pub fn liquid(k: &Theme, pane: El) -> El {
    let glass = LENSES.with(|l| l.borrow().clone());
    if glass.is_empty() { return pane }
    let (bend, split, light) = if k.look.glass { (10.0, 0.08, 0.55) } else { (6.0, 0.04, 0.30) };
    let shader = rune::ElementShader::new(liquid_spec()).uniform_vec4([glass.len() as f32, 9.0, bend, split]).uniform_vec4([3.0, light, 0.0, 0.0]);
    pane.shader(glass.iter().fold(shader, |x, r| x.uniform_vec4(*r).uniform_vec4([r[3] / 2.0, 0.0, 0.0, 0.0])))
}

pub fn caret(k: &Theme, h: f32) -> El { el().size(2.0, h).radius(1.0).fill(k.accent) }

/// An icon on a plain tile. Type icons stay grey: colour in a list comes from what was copied
/// (pictures, swatches) and from the apps it came from.
pub fn icon_tile(k: &Theme, i: &'static Icon, size: f32) -> El {
    hrow().size(size, size).justify_center().radius(7.0).fill(k.fill).child(ic(i, fit(size, size * 0.56), k.text_2))
}
/// Where text can be read and changed: a ground of its own, a step deeper than the window around it.
pub fn well(k: &Theme) -> Color {
    match (k.look.light, k.look.glass) { (false, false) => Color::srgb_u8(12, 12, 12), (false, true) => Color::BLACK.alpha(0.16 * body(k)), (true, false) => Color::WHITE, (true, true) => Color::WHITE.alpha(0.24 * body(k)) }
}
/// How much what lies on the glass may add to it: all on dense glass, little on clear, or the panes would be milky
/// where the window itself is not.
fn body(k: &Theme) -> f32 { if k.look.glass { 0.25 + 0.75 * (k.win.a / 0.8).min(1.0) } else { 1.0 } }
/// The box around text that is that ground.
pub fn ground(k: &Theme, active: bool, inside: El) -> El {
    edged(k, col().key("well").grow(1.0).min_h(0.0).w_full().radius(10.0).fill(well(k)), active).child(inside)
}
/// An icon in a row, with nothing around it: the row's own highlight is enough.
pub fn icon_slot(k: &Theme, i: &'static Icon, size: f32) -> El { hrow().size(size, size).justify_center().child(ic(i, fit(size, 15.0), k.text_2)) }
/// A square button with only an icon. `on`: what it opens is open.
pub fn icon_button(k: &Theme, id: impl Into<String>, i: &'static Icon, name: impl Into<String>, on: bool) -> El {
    let (id, name) = (id.into(), name.into());
    let e = hrow().key(id).role("button").label(name.clone()).help(name).size(26.0, 26.0).radius(7.0).justify_center().child(ic(i, fit(26.0, 14.0), if on { k.text } else { k.text_2 }));
    if on { e.fill(k.select) } else { e.hover_fill(k.fill) }
}

pub fn switch(k: &Theme, on: bool) -> El {
    let knob = el().key("knob").absolute(if on { 18.0 } else { 3.2 }, 3.2).size(13.6, 13.6).radius(6.8).fill(if on { k.accent_ink } else { k.text_2 }).frame_motion(SLIDE);
    el().role("switch").size(35.2, 20.0).radius(10.0).fill(if on { k.accent } else { k.select }).child(knob)
}

/// Height of one of those lines. Even spacing keeps them apart; there is nothing drawn between them.
pub const INFO: f32 = 28.0;
/// Label and value lines under a preview.
pub fn info_row(k: &Theme, label: impl IntoTextStr, value: El) -> El {
    hrow().h(INFO).w_full().justify_between().gap(16.0).child(t(label, BODY, k.text_2)).child(value)
}
pub fn value(k: &Theme, s: impl IntoTextStr) -> El {
    t(s, BODY_M, k.text).truncate().min_w(0.0).shrink()
}

/// The window or sheet body: its material and one line around it, nothing drawn on top. In glass, all
/// that shows through is what is really behind. The caller sizes it.
pub fn surface(k: &Theme, radius: f32, fill: Color, behind: Behind) -> El {
    let whole = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius);
    let m = whole().border(1.0, hem(k, 1.2));
    match behind {
        // Two layers: what is behind, blurred by Windows, and one even tint over it. Clear changes only the tint and
        // Blur only how much of the blurred layer there is over the real thing, so both follow the hand at once and
        // Windows never has to build its material anew, during which it shows white.
        Behind::Desktop if fill.a < 1.0 => whole()
            .child(whole().system_material_with(rune::SystemMaterial::Glass, rune::MaterialParams::new().tint(Color::BLACK).luminosity_opacity(0.0).tint_opacity(0.0).saturation(VIVID)).opacity(HAZE.get()).instant_changes())
            .child(m.fill(fill)),
        Behind::App(sigma) if !k.look.glass => m.fill(fill.alpha(fill.a * 0.90)).backdrop_blur(rune::BackdropBlur::new(sigma).saturate(1.4)),
        Behind::App(sigma) => m.fill(fill).backdrop_blur(rune::BackdropBlur::new(sigma).saturate(VIVID)),
        // In a picture there is no Windows to blur it.
        Behind::Flat(sigma) if k.look.glass => m.fill(fill).backdrop_blur(rune::BackdropBlur::new(sigma).saturate(VIVID)),
        _ => m.fill(fill),
    }
}
/// Solid to the eye, with the blur still under it. Taking the blur away or adding it leaves a window empty for a moment
/// now and then, so one on the screen keeps what it has.
pub const COVER: f32 = 0.996;
/// Blurring greys colors a little; this gives it back.
pub const VIVID: f32 = 1.3;
/// How much of the blurred layer lies over the real thing. As in Seek, glass is never without blur: sharp words behind
/// the window would be read together with its own. The clearer the glass, the more of it has to stay.
pub fn haze(blur: u32, strength: u32) -> f32 {
    let sharp = (SHARP / (1.0 - crate::prefs::tint(strength))).min(1.0);
    // Steep, as a hundredth of white words on black can still be read: from the middle up there is less than that.
    1.0 - sharp * (1.0 - blur.min(100) as f32 / 100.0).powi(3)
}
/// The most that may be seen of anything sharp behind the glass.
pub const SHARP: f32 = 0.052;
/// What a surface stands on: the real desktop, the app's own window, or a plain one drawn for a picture.
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum Behind { Desktop, App(f32), Flat(f32) }

/// A line to drag along, with a knob on it. `at` runs from 0 to 1.
pub fn slider(k: &Theme, id: &'static str, label: &'static str, w: f32, at: f32, go: impl Fn(&mut Carbon, f32, bool, &mut Tx) + 'static) -> El {
    let at = at.clamp(0.0, 1.0);
    // The knob stays inside the line's ends, where it can always be taken hold of.
    let knob = 14.4;
    let x = at * (w - knob);
    el().key(id).role("slider").label(label).size(w, 20.0).cursor(rune::Cursor::Pointer)
        .child(el().pin(Some(0.0), Some(8.0), Some(0.0), None).h(4.0).radius(2.0).fill(k.select)).child(el().absolute(0.0, 8.0).size(x + knob / 2.0, 4.0).radius(2.0).fill(k.accent))
        .child(el().absolute(x, 2.8).size(knob, knob).radius(knob / 2.0).fill(Color::WHITE).box_shadow(drop(1.0, 4.0, 0.0, Color::BLACK.alpha(0.4)))).drag_threshold(0.0)
        .on_drag(move |s: &mut Carbon, g, tx: &mut Tx| go(s, ((g.x - knob / 2.0) / (g.w - knob)).clamp(0.0, 1.0), g.phase == rune::Phase::Up, tx))
}

/// Bottom fade of a list that runs under the floating pills.
pub fn fade_bottom(e: El, height: f32, solid: f32, clear: f32) -> El {
    e.mask_linear(PI, [(0.0, 1.0), (1.0 - solid / height, 1.0), (1.0 - clear / height, 0.0), (1.0, 0.0)])
}

/// The line between two parts of a window: one flat hairline, as plain against its ground as the ones X draws
/// (#2f3336 on black, a contrast of 1.66). The lines inside a part are fainter.
pub fn seam(k: &Theme, on: bool) -> El {
    let a = match (k.look.light, k.look.glass) { (false, false) => 0.17, (false, true) => 0.18, (true, false) => 0.13, (true, true) => 0.15 } * if on { 1.7 } else { 1.0 };
    el().w(1.0).fill(if k.look.light { Color::BLACK } else { Color::WHITE }.alpha(a))
}
/// Swaps the two sides of the pane divider: 11pt to grab, 1pt to see, grip on hover.
pub fn divider(k: &Theme, hover: bool, drag: bool) -> El {
    let line = seam(k, drag).pin(Some(5.0), Some(0.0), None, Some(0.0));
    let grip = el().pin(Some(3.0), None, None, None).top_frac(0.5).mt(-18.0).size(5.0, 36.0).radius(3.0)
        .fill(if drag { k.text } else { k.text_3 }).opacity(if hover || drag { 1.0 } else { 0.0 });
    el().w(11.0).cursor(rune::Cursor::ResizeEw).hit().child(line).child(grip)
}

pub fn hue_stops() -> [(f32, Color); 7] {
    let c = |s| rune::hex(s).unwrap();
    [(0.0, c("#ff4d4d")), (0.17, c("#ffe14d")), (0.33, c("#4dff6a")), (0.5, c("#4dfff0")), (0.67, c("#4d6aff")), (0.83, c("#ff4dea")), (1.0, c("#ff4d4d"))]
}
pub const RIGHT: f32 = FRAC_PI_2;
pub const UP: f32 = 0.0;
pub const DOWN: f32 = PI;
#[allow(dead_code)]
pub fn stack() -> El { col() }

// ---- Motion ----
//
// One set of speeds for the whole app: a highlight slides, a menu grows out of its button, what
// leaves is quicker than what comes. The "Reduce motion" setting turns travel off everywhere,
// through `Cx::reduced_motion` in each window's view.

/// Moving highlights and knobs.
pub const SLIDE: Spring = Spring::new(0.17, 0.0);
pub fn enter() -> Anim { Curve::tween(0.09, Easing::EASE_OUT).into() }
pub fn leave() -> Anim { Curve::tween(0.05, Easing::EASE_OUT).into() }

/// The highlight behind a selected row or tab. Every place that can be selected passes the same `id`,
/// so when the selection moves the highlight travels there. It is the row's first child, and rows
/// that aren't selected hold its place, or the rest of the row would be taken for something else and fade.
pub fn glide(on: bool, id: impl Into<String>, radius: f32, fill: Color) -> El {
    let id = id.into();
    if !on { return el().key("unlit").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition_motion(Anim::INSTANT, Anim::INSTANT) }
    el().key(format!("glide-{id}")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius).fill(fill).matched(id).matched_in_place().matched_motion(SLIDE)
        .transition_motion(Anim::INSTANT, Anim::INSTANT)
}
/// The highlight of a chosen tab: the same, standing a little off its ground like a button.
pub fn glide_up(k: &Theme, on: bool, id: impl Into<String>, radius: f32) -> El { let e = glide(on, id, radius, k.select); if on { e.rimmed(k, 0.9) } else { e } }
/// A sidebar: a rounded sheet lying in the window, lit from above, its corners following the window's.
pub fn slab(k: &Theme, e: El, radius: f32) -> El {
    let (fill, top, low, rim, under) = match (k.look.light, k.look.glass) {
        (true, _) => (Color::WHITE.alpha(0.42), 0.50, 0.0, Color::WHITE.alpha(0.75), Color::BLACK.alpha(0.10)),
        (false, true) => (Color::WHITE.alpha(0.035), 0.045, 0.0, Color::WHITE.alpha(0.09), Color::BLACK.alpha(0.30)),
        (false, false) => (Color::WHITE.alpha(0.028), 0.030, 0.0, Color::WHITE.alpha(0.075), Color::BLACK.alpha(0.35)),
    };
    // Up to the middle it comes out of the window; from there on it gets a ground of its own under that.
    let (some, more) = side_parts(SIDE.get());
    let dim = |c: Color, extra: f32| c.alpha(c.a * some * (1.0 + extra * more));
    let (fill, top) = (dim(fill, 0.0).alpha(fill.a * body(k) * some), top * body(k) * some);
    let ring = if k.look.light { Color::BLACK.alpha(0.08) } else { Color::BLACK.alpha(0.30) };
    e.radius(radius).shadow_outside()
        .child(el().key("slab-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius).fill(side_ground(k, SIDE.get())).instant_changes())
        .child(el().key("slab-light").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius).fill(fill).linear_gradient(PI, [(0.0, Color::WHITE.alpha(top)), (0.5, Color::WHITE.alpha(low)), (1.0, Color::WHITE.alpha(low))]).instant_changes())
        .box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: dim(rim, if k.look.light { 0.0 } else { 0.5 }), inset: true })
        .box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: dim(ring, 0.5), inset: false })
        .box_shadow(drop(4.0, 14.0, -6.0, dim(under, 0.8)))
}
/// How much of the designed sidebar there is, and how much beyond it.
fn side_parts(v: u32) -> (f32, f32) { let v = v.min(100) as f32 / 50.0; (v.min(1.0), (v - 1.0).max(0.0)) }
/// The theme for what lies on a sidebar: its greys come closer to the text as the ground under them gets lighter or darker.
pub fn on_side(k: &Theme) -> Theme { on_side_at(k, SIDE.get()) }
pub fn on_side_at(k: &Theme, v: u32) -> Theme {
    let more = side_parts(v).1;
    Theme { text_2: k.text_2.mix(k.text, 0.35 * more), text_3: k.text_3.mix(k.text, 0.35 * more), ..*k }
}
/// What `slab` lays over its ground at its lightest place, for checking words on it.
#[cfg(test)]
pub fn side_light(k: &Theme, v: u32) -> [Color; 2] {
    let (fill, top) = match (k.look.light, k.look.glass) { (true, _) => (0.42, 0.50), (false, true) => (0.035, 0.045), (false, false) => (0.028, 0.030) };
    [fill, top].map(|a| Color::WHITE.alpha(a * body(k) * side_parts(v).0))
}
/// The ground a strong sidebar gets: a shade away from the window, and on glass dense enough that words read better on it.
pub fn side_ground(k: &Theme, v: u32) -> Color {
    let (c, most) = match (k.look.light, k.look.glass) {
        (false, true) => (Color::srgb_u8(34, 34, 34), 0.80), (false, false) => (Color::srgb_u8(38, 38, 38), 0.80),
        (true, true) => (Color::srgb_u8(234, 234, 231), 0.80), (true, false) => (Color::srgb_u8(226, 226, 223), 0.80),
    };
    c.alpha(most * side_parts(v).1)
}
/// The highlight in an open menu: it slides from row to row like the one in the lists.
pub fn mark(on: bool, menu: &'static str, k: &Theme) -> El { glide(on, menu, 7.0, k.select) }
/// The same for a small list only the pointer moves through.
pub fn hot(s: &Carbon, k: &Theme, menu: &'static str, n: usize, e: El) -> El {
    e.child(mark(s.hot == Some((menu, n)), menu, k)).on_hover_change(move |s: &mut Carbon, over, _| if over { s.hot = Some((menu, n)) } else if s.hot == Some((menu, n)) { s.hot = None })
}
/// Rows of long lists come and go at once; only the highlight and rows that change place move.
pub fn row_motion(e: El) -> El { e.transition_motion(Anim::INSTANT, Anim::INSTANT) }
/// What folds out of something and back into it: it arrives with a little life and leaves without any.
pub const SPRING: Spring = Spring::new(0.40, 0.22);
pub fn fold_back() -> Anim { Spring::new(0.24, 0.0).into() }
/// A page of its own window, coming up from just below.
pub fn rising(e: El) -> El {
    e.transition(Transition::offset(0.0, 12.0).combined(Transition::opacity())).transition_motion(Spring::new(0.34, 0.14), Anim::INSTANT).transition_opacity_motion(Curve::tween(0.14, Easing::EASE_OUT), Anim::INSTANT)
}
/// A list that unfolds downwards out of the bar over it.
pub fn unfolding(e: El) -> El {
    let from = |s| Transition::scale_anchor(s, rune::Vec2::new(0.5, 0.0)).combined(Transition::reveal(rune::Edge::Top)).combined(Transition::opacity());
    e.transition(from(0.94)).transition_motion(SPRING, fold_back()).transition_opacity_motion(Curve::tween(0.10, Easing::EASE_OUT), Curve::tween(0.18, Easing::EASE_IN))
}
/// Menus, lists and small sheets spring out of what opened them, and go back quicker than they came. `from` is
/// where on them that is: 0 to 1 across and down.
pub fn popping(e: El, from: (f32, f32)) -> El {
    // They also come a few points from there, so that a list seems to drop out of its button.
    let grow = |s: f32, by: f32| Transition::scale_anchor(s, rune::Vec2::new(from.0, from.1)).combined(Transition::offset(0.0, (from.1 - 0.5) * by)).combined(Transition::opacity());
    e.transition(Transition::asymmetric(grow(0.92, 16.0), grow(0.96, 8.0))).transition_motion(Spring::new(0.34, 0.24), Spring::new(0.18, 0.0))
        .transition_opacity_motion(Curve::tween(0.08, Easing::EASE_OUT), Curve::tween(0.09, Easing::EASE_OUT))
}
/// What a tab shows slides in from the side the tab is on.
pub fn sliding(e: El, dx: f32) -> El { e.transition(Transition::offset(dx, 0.0).combined(Transition::opacity())).transition_motion(Curve::tween(0.14, Easing::EASE_OUT), Curve::tween(0.05, Easing::EASE_OUT)) }
/// A picture or text that takes another's place.
pub fn swapping(e: El) -> El { e.transition_motion(Anim::INSTANT, Anim::INSTANT) }

/// Fills the window behind something open. A press on it, with either button, does what Escape would.
pub fn backdrop(close: fn(&mut Carbon, &mut Tx)) -> El {
    el().key("backdrop").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).hit().transition_motion(Anim::INSTANT, Anim::INSTANT)
        .on_press(move |s: &mut Carbon, tx: &mut Tx| close(s, tx)).on_secondary_press(move |s: &mut Carbon, _, tx: &mut Tx| close(s, tx))
}

/// Two or three choices side by side, one of them chosen: a word each, or an icon that says its word
/// when pointed at.
pub fn segments(k: &Theme, id: &'static str, parts: &[(&'static str, Option<&'static Icon>, bool)], go: impl Fn(&mut Carbon, usize, &mut Tx) + Clone + 'static) -> El {
    let (h, inner) = (24.0, fit(24.0, 20.0));
    parts.iter().enumerate().fold(hrow().key(id).paint_contained_self().role("tablist").h(h).padding((h - inner) / 2.0).gap(1.6).radius(8.0).fill(k.fill), |e, (n, &(name, art, on))| {
        let go = go.clone();
        let ink = if on { k.text } else { k.text_2 };
        let part = hrow().key(name).role("tab").label(name).h(inner).radius(6.4).justify_center();
        let part = if art.is_some() { part.w(28.0).help(name) } else { part.min_w(36.0).px(8.0) };
        let part = part.child({ let e = glide(on, id, 6.4, k.select); if on { e.lit(k, 0.8) } else { e } });
        e.child(part.child(match art { Some(i) => ic(i, fit(inner, 13.0), ink), None => t(name, sans(12.0, 450.0, inner), ink) }).press_on_down().on_press(move |s: &mut Carbon, tx: &mut Tx| if !on { go(s, n, tx) }))
    })
}

// ---- Found words ----

/// A letter as searches see it: lower case, without its accent. Its length in bytes may change.
fn plain(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a', 'ç' | 'ć' | 'č' => 'c', 'ď' => 'd', 'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e', 'ğ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => 'i', 'ł' => 'l', 'ñ' | 'ń' | 'ň' => 'n', 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o', 'ř' => 'r', 'ś' | 'š' | 'ş' | 'ș' => 's',
        'ť' | 'ţ' | 'ț' => 't', 'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u', 'ý' | 'ÿ' => 'y', 'ź' | 'ż' | 'ž' => 'z', c => c,
    }
}
pub fn fold(s: &str) -> String { if s.is_ascii() { s.to_ascii_lowercase() } else { s.chars().map(plain).collect() } }
/// Where the searched words are in a text, in order and without overlaps. At most 500, so a common
/// letter in a long clip stays quick.
pub fn matches(text: &str, query: &str) -> Vec<(usize, usize)> {
    let q = fold(query);
    // A search that was read already has a stop after every word or phrase.
    let words: Vec<&str> = if q.contains('\u{1}') { q.split('\u{1}').map(str::trim).filter(|w| !w.is_empty()).collect() } else { q.split_whitespace().collect() };
    if words.is_empty() || text.is_empty() { return vec![] }
    // Without accents to fold, offsets are the text's own.
    let (low, at): (String, Option<Vec<usize>>) = if text.is_ascii() { (text.to_ascii_lowercase(), None) } else {
        let (mut low, mut at) = (String::with_capacity(text.len()), Vec::with_capacity(text.len() + 1));
        for (n, c) in text.char_indices() { let p = plain(c); at.extend(std::iter::repeat_n(n, p.len_utf8())); low.push(p) }
        at.push(text.len());
        (low, Some(at))
    };
    let real = |n: usize| at.as_ref().map_or(n, |at| at[n]);
    let mut hits: Vec<(usize, usize)> = words.iter().flat_map(|w| low.match_indices(w).take(500).map(|(a, w)| (real(a), real(a + w.len()))).collect::<Vec<_>>()).collect();
    hits.sort_unstable();
    hits.dedup();
    let mut out: Vec<(usize, usize)> = vec![];
    for (a, b) in hits { match out.last_mut() { Some(last) if a < last.1 => last.1 = last.1.max(b), _ => out.push((a, b)) } }
    out.truncate(500);
    out
}

/// Marks the searched words. The first is called "hit-0", so the preview can scroll to it.
pub fn marks(k: &Theme, text: &str, query: &str) -> Vec<rune::TextHighlight> {
    matches(text, query).into_iter().enumerate().map(|(n, (a, b))| rune::TextHighlight::new(a..b, found_ink(k)).radius(3.0).key(format!("hit-{n}"))).collect()
}
pub fn found_ink(k: &Theme) -> Color { k.accent.alpha(if k.look.light { 0.24 } else { 0.32 }) }
/// The part of a long text around byte `at`, on one line.
pub fn around(text: &str, at: usize) -> String {
    let at = text.floor_char_boundary(at);
    let line = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let from = text[line..at].char_indices().rev().nth(23).map_or(line, |(n, _)| line + n);
    let words: String = text[from..].chars().take(160).map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    if from > line { format!("…{}", words.trim()) } else { words.trim().to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_words_in_any_order_and_case() {
        assert_eq!(matches("Paste to Slack, then paste", "slack paste"), vec![(0, 5), (9, 14), (21, 26)]);
        assert_eq!(matches("Café crème", "creme cafe"), vec![(0, 5), (6, 12)]);
        assert_eq!(matches("aaaa", "aa a"), vec![(0, 2), (2, 4)]);
        assert_eq!(matches("anything", "  "), vec![]);
        assert_eq!(matches("to be or not to be", "to be\u{1}"), vec![(0, 5), (13, 18)], "a phrase stays one");
        assert_eq!(matches("İstanbul ẞ", "stan"), vec![(2, 6)]);
    }
    #[test]
    fn shows_the_words_around_a_match() {
        assert_eq!(around("one\ntwo three\nfour", 8), "two three four");
        assert_eq!(around("abcdefghijklmnopqrstuvwxyz éé match here", 33), "…hijklmnopqrstuvwxyz éé match here");
    }
}
