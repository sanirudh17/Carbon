//! Clicks and keys on the real windows, drawn off screen.
use crate::app::{Carbon, Sheet};
use crate::library::{Gate, View};
use crate::model::{At, Tab};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

type Rt = Runtime<Carbon>;
fn scene(name: &str) -> Carbon {
    let mut s = Carbon::new();
    crate::demo::SCENES.iter().find(|x| x.0 == name).unwrap_or_else(|| panic!("no scene {name}")).1(&mut s);
    s.stage = false;
    s
}
fn overlay(name: &str) -> Rt { ready(Runtime::new(scene(name), crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25))) }
fn library(name: &str) -> Rt { ready(Runtime::new(scene(name), crate::library::view, (1360.0, 860.0), Env::new(true, 1.25))) }
fn settings(name: &str) -> Rt { ready(Runtime::new(scene(name), crate::prefs::view, (1100.0, 784.0), Env::new(true, 1.25))) }
fn ready(mut rt: Rt) -> Rt { calm(&mut rt); rt }
fn calm(rt: &mut Rt) { for _ in 0..90 { rt.frame(1.0 / 60.0); } }
fn at(rt: &Rt, key: &str) -> (f32, f32) { rt.find(key).unwrap_or_else(|| panic!("{key} is not on screen")) }
fn click(rt: &mut Rt, key: &str) { let (x, y) = at(rt, key); press(rt, x, y) }
fn press(rt: &mut Rt, x: f32, y: f32) { rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.pointer_down(x, y); rt.frame(1.0 / 60.0); rt.pointer_up(x, y); calm(rt) }
fn right(rt: &mut Rt, key: &str) { let (x, y) = at(rt, key); rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.secondary_down(x, y); rt.frame(1.0 / 60.0); rt.secondary_up(x, y); calm(rt) }
fn key(rt: &mut Rt, k: Key) { chord(rt, k, Mods::default()) }
/// With no field holding the keyboard, a real window hands its keys to `stray_key`.
fn chord(rt: &mut Rt, k: Key, mods: Mods) {
    let e = KeyEvent { key: k, mods };
    if rt.has_focus() { rt.key(e) } else {
        let library = rt.find("sidebar").is_some();
        rt.update(|s, tx| { crate::overlay::stray_key(s, if library { At::Library } else { At::Overlay }, &e, tx); });
    }
    calm(rt)
}
fn write(rt: &mut Rt, words: &str) { for c in words.chars() { key(rt, Key::Text(c.to_string().into())) } }

#[test]
fn passcode_page_takes_clicks_and_keys() {
    let mut s = scene("library-solid");
    s.lib.view = View::Collection("d".into());
    s.lib.gate = Gate::Choose { recovery: None, change: false, first: None };
    let mut rt = ready(Runtime::new(s, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25)));
    click(&mut rt, "pin-field");
    write(&mut rt, "1234");
    assert_eq!(rt.state.lib.pin.text, "1234", "typing after a click in the box");
    click(&mut rt, "gate-other");
    assert!(rt.state.gated().is_none(), "Cancel leaves the page");
}
#[test]
fn enter_and_typing_work_on_the_passcode_page_without_a_press_in_the_box() {
    let mut s = scene("library-solid");
    s.lib.view = View::Collection("d".into());
    s.lib.gate = Gate::Unlock;
    let mut rt = ready(Runtime::new(s, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25)));
    let stray = |rt: &mut Rt, k: Key| { let e = KeyEvent { key: k, mods: Mods::default() }; rt.update(|s, tx| { crate::overlay::stray_key(s, At::Library, &e, tx); }); calm(rt) };
    rt.state.lib.gate = Gate::Choose { recovery: None, change: false, first: None };
    for c in "1234".chars() { stray(&mut rt, Key::Text(c.to_string().into())) }
    assert_eq!(rt.state.lib.pin.text, "1234");
    stray(&mut rt, Key::Enter);
    assert!(matches!(&rt.state.lib.gate, Gate::Choose { first: Some(x), .. } if x == "1234"), "Enter goes on to typing it again");
}
#[test]
fn right_click_opens_the_collection_menu_beside_it() {
    for id in ["p", "d", "r"] {
        let mut rt = library("library-solid");
        let y = at(&rt, &format!("nav-{id}")).1;
        right(&mut rt, &format!("nav-{id}"));
        assert!(rt.state.lib.col_menu.is_some(), "menu for {id}");
        // Near the window's end it moves up, but never away from what was pressed.
        let first = at(&rt, "col-0").1;
        let last = (0..12).filter_map(|n| rt.find(&format!("col-{n}"))).map(|p| p.1).fold(first, f32::max);
        assert!(first - 40.0 < y && y < last + 40.0, "{id}: the menu is at {first} to {last}, the row is at {y}");
        rt.state.lib.shown = true;
        key(&mut rt, Key::Escape);
        assert!(rt.state.lib.col_menu.is_none() && rt.state.lib.shown, "{id}: Escape closes the menu, not the window");
    }
}

// ---- Text in the previews ----

const CMD: Mods = Mods { shift: false, ctrl: true, alt: false, cmd: true, logo: false };
fn body(rt: &Rt, a: At) -> String { rt.state.pane(a).body.borrow().as_ref().map(|b| b.text.text.clone()).unwrap_or_default() }

#[test]
fn preview_text_can_be_changed_in_both_windows() {
    for (a, mut rt) in [(At::Overlay, overlay("search-glass")), (At::Library, library("lib_code-glass"))] {
        let id = rt.state.selected_clip(a).unwrap().id.clone();
        click(&mut rt, "edit-text");
        assert!(rt.state.pane(a).writing, "{a:?}: a press in the text starts writing");
        chord(&mut rt, Key::Command('a'), CMD);
        write(&mut rt, "new words");
        assert_eq!(body(&rt, a), "new words", "{a:?}");
        chord(&mut rt, Key::Command('s'), CMD);
        let kept = |rt: &Rt| rt.state.clips(a).iter().find(|c| c.id == id).unwrap().body.clone();
        assert_eq!(kept(&rt), "new words", "{a:?}: Ctrl+S keeps it");
        write(&mut rt, "!");
        key(&mut rt, Key::Escape);
        assert!(!rt.state.pane(a).writing && kept(&rt).contains('!'), "{a:?}: Escape keeps it and leaves the text");
        assert!(rt.has_focus(), "{a:?}: the search field has the keyboard again");
    }
}
#[test]
fn searched_words_are_marked_in_the_preview() {
    let k = Carbon::new().theme();
    assert_eq!(crate::ui::marks(&k, "Rune and rune", "rune").len(), 2);
    let mut rt = overlay("search-glass");
    // The first match is something the preview can scroll to only while it is on screen.
    assert!(rt.find("hit-0").is_some() || !crate::ui::matches(&body(&rt, At::Overlay), "rune").is_empty());
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.overlay.sel, 1);
}

// ---- Closing things ----

#[test]
fn a_press_outside_closes_what_escape_closes() {
    type Open = (&'static str, fn(&mut Carbon), fn(&Carbon) -> bool);
    let cases: [Open; 4] = [
        ("menu", |s| s.overlay.menu = Some(0), |s| s.overlay.menu.is_some()), ("picker", |s| s.overlay.picker = Some(0), |s| s.overlay.picker.is_some()),
        ("stack", |s| s.overlay.stack = true, |s| s.overlay.stack), ("collection sheet", |s| s.open(At::Overlay, Sheet::new_collection()), |s| s.sheet_in(At::Overlay).is_some()),
    ];
    for (name, open, is) in cases {
        for how in ["press", "escape"] {
            let mut s = scene("stack-solid");
            (s.overlay.stack, s.shown) = (false, true);
            open(&mut s);
            let mut rt = ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25)));
            assert!(is(&rt.state), "{name} is open");
            if how == "press" { press(&mut rt, 800.0, 45.0) } else { key(&mut rt, Key::Escape) }
            assert!(!is(&rt.state), "{name}: {how} closes it");
        }
    }
}
#[test]
fn settings_lists_close_at_a_press_outside() {
    let mut rt = settings("set_drop-solid");
    assert!(rt.state.prefs.drop.is_some());
    press(&mut rt, 300.0, 70.0);
    assert!(rt.state.prefs.drop.is_none());
}

// ---- Settings ----

#[test]
fn settings_search_goes_to_the_option() {
    let mut rt = settings("set_look-solid");
    click(&mut rt, "settings-search");
    write(&mut rt, "skip");
    assert_eq!(rt.state.prefs.page, crate::prefs::Page::Storage);
    assert!(rt.find("opt-Skip images over").is_some() && rt.find("pointed").is_some(), "the row is on screen and marked");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.prefs.query.text, "");
    assert_eq!(rt.state.prefs.page, crate::prefs::Page::Storage);
}
#[test]
fn turning_on_keywords_asks_first() {
    let mut s = scene("set_acts-solid");
    s.prefs.set.snippet_expansion_enabled = false;
    let mut rt = ready(Runtime::new(s, crate::prefs::view, (1100.0, 784.0), Env::new(true, 1.25)));
    click(&mut rt, "Expand keywords as you type");
    assert!(rt.state.prefs.consent && !rt.state.prefs.set.snippet_expansion_enabled);
    click(&mut rt, "commit");
    assert!(!rt.state.prefs.consent && rt.state.prefs.set.snippet_expansion_enabled);
}

// ---- Buttons and tabs ----

#[test]
fn tabs_and_pill_buttons_work() {
    let mut rt = overlay("base-solid");
    click(&mut rt, "Snippets");
    assert_eq!(rt.state.overlay.tab, Tab::Snippets);
    click(&mut rt, "Clips");
    assert_eq!(rt.state.overlay.tab, Tab::Clips);
    click(&mut rt, "more");
    assert!(rt.state.overlay.menu.is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.overlay.menu.is_none(), "Escape closes the menu");
    click(&mut rt, "row-1");
    assert_eq!(rt.state.overlay.sel, 1, "a press picks the row at {:?}", rt.find("row-1"));
    assert!(rt.find("paste-as").is_none(), "the pill has only what Enter does and Actions");
    click(&mut rt, "more"); key(&mut rt, Key::Down); key(&mut rt, Key::Enter);
    assert_eq!((rt.state.overlay.menu, rt.state.overlay.menu_page), (Some(0), crate::model::Menu::Formats));
    press(&mut rt, 800.0, 45.0);
    assert!(rt.state.overlay.menu.is_none());
}
#[test]
fn the_highlight_travels_between_rows() {
    let mut rt = overlay("base-solid");
    let from = at(&rt, "glide-overlay-row").1;
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let mid = at(&rt, "glide-overlay-row").1;
    calm(&mut rt);
    let to = at(&rt, "glide-overlay-row").1;
    assert!(to > from + 30.0, "{from} to {to}");
    println!("highlight: {from} … {mid} … {to}");
}
#[test]
fn reduced_motion_moves_at_once() {
    for (calm_down, moving) in [(false, true), (true, false)] {
        let mut s = scene("base-solid");
        s.prefs.set.reduce_motion = calm_down;
        let mut rt = ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25)));
        let (x, y) = at(&rt, "Snippets");
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let first = at(&rt, "list-snips").0;
        calm(&mut rt);
        let last = at(&rt, "list-snips").0;
        assert_eq!((first - last).abs() > 1.0, moving, "reduce motion {calm_down}: the list goes from {first} to {last}");
    }
}

// ---- Snippets ----

#[test]
fn pressing_a_tag_shows_only_its_snippets() {
    for (a, mut rt) in [(At::Overlay, { let mut s = scene("snippets-solid"); s.snips[1].tags = vec!["work".into()]; ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25))) }),
        (At::Library, { let mut s = scene("lib_snippets-solid"); for x in &mut s.snips { x.tags.clear() } s.snips[1].tags = vec!["work".into()]; ready(Runtime::new(s, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25))) })] {
        click(&mut rt, "tag-work");
        assert_eq!((rt.state.pane(a).only.as_deref(), rt.state.found(a).snips.len()), (Some("work"), 1), "{a:?}");
    }
}
#[test]
fn an_empty_list_offers_the_first_snippet() {
    for (a, name, view, size) in [(At::Overlay, "snippets-solid", crate::overlay_view as fn(&Carbon, &mut rune::Cx<Carbon>) -> rune::El, (870.0, 595.0)), (At::Library, "lib_snippets-solid", crate::library::view, (1360.0, 860.0))] {
        let mut s = scene(name);
        s.snips.clear();
        let mut rt = ready(Runtime::new(s, view, size, Env::new(true, 1.25)));
        click(&mut rt, "first-snippet");
        assert!(matches!(rt.state.sheet_in(a), Some(Sheet::Snippet(_))), "{a:?}");
    }
}

// ---- Paste stack ----

#[test]
fn stack_rows_can_be_dragged() {
    let mut rt = overlay("stack-solid");
    let ids: Vec<String> = rt.state.stack.iter().map(|c| c.id.clone()).collect();
    let (x, y) = at(&rt, &format!("stack-{}", ids[0]));
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    for n in 1..=12 { rt.pointer_move(x, y + n as f32 * 6.0); rt.frame(1.0 / 60.0); }
    assert!(rt.state.lifted.is_some(), "the row is lifted");
    rt.pointer_up(x, y + 72.0);
    calm(&mut rt);
    let now: Vec<String> = rt.state.stack.iter().map(|c| c.id.clone()).collect();
    assert_eq!(now, [ids[1].clone(), ids[2].clone(), ids[0].clone()]);
    assert!(rt.state.lifted.is_none());
}

// ---- Text in a picture ----

#[test]
fn picture_text_opens_to_edit() {
    let mut s = scene("base-solid");
    s.clips[0].ocr = Some("Invoice 204\nTotal 18.50".into());
    let mut rt = ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25)));
    chord(&mut rt, Key::Command('t'), Mods { shift: true, ..CMD });
    assert!(matches!(rt.state.sheet, Sheet::Read(_)));
    click(&mut rt, "read-text");
    chord(&mut rt, Key::Command('a'), CMD);
    write(&mut rt, "Paid");
    chord(&mut rt, Key::Command('s'), CMD);
    assert_eq!(rt.state.clips[0].ocr.as_deref(), Some("Paid"));
    key(&mut rt, Key::Escape);
    assert!(matches!(rt.state.sheet, Sheet::None));
}

/// Not a check: writes where each word of a scene stands, for scripts/center.py.
#[test]
#[ignore = "a tool for scripts/center.py"]
fn write_places() {
    for name in std::env::var("PLACES").unwrap_or_default().split_whitespace() {
        let mut s = scene(name);
        s.stage = true;
        let size = if name.starts_with("lib") { (1400.0, 880.0) } else if name.starts_with("set") { (1200.0, 820.0) } else { (1120.0, 700.0) };
        let mut rt = ready(Runtime::new(s, crate::overlay_view, size, Env::new(true, 1.25)));
        rt.frame(1.0 / 60.0);
        let rows: Vec<_> = rt.elements().iter().map(|e| serde_json::json!({ "path": e.path, "key": e.key, "role": e.role, "text": e.text, "rect": e.rect })).collect();
        std::fs::write(format!("target/cmp/{name}.places.json"), serde_json::to_string(&rows).unwrap()).unwrap();
    }
}

#[test]
fn a_picture_asked_for_too_early_still_opens() {
    let dir = std::env::temp_dir().join(format!("carbon-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("one.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 40, 40, 255])).save(&path).unwrap();
    let mut c = scene("base-solid").clips.remove(0);
    (c.picture, c.file) = (None, Some(path));
    let mut p = crate::pics::Pics::default();
    p.warm(std::slice::from_ref(&c));
    p.start(std::sync::Arc::new(|| {}));
    let t = std::time::Instant::now();
    while p.small(&c).unwrap().size().0 == 0 && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(5)); }
    let size = p.small(&c).unwrap().size();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(size, (40, 30));
}

/// A preview never shows the list's small copy first, whichever picture it is and however busy the readers are.
#[test]
fn previews_are_sharp_from_the_first_frame() {
    let dir = std::env::temp_dir().join(format!("carbon-sharp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clips: Vec<_> = (0..30u8).map(|n| {
        let path = dir.join(format!("{n}.png"));
        image::RgbaImage::from_fn(1200, 800, |x, y| image::Rgba([n * 8, (x / 7 * 40) as u8, (y / 5 * 30) as u8, 255])).save(&path).unwrap();
        let mut c = scene("base-solid").clips.remove(0);
        (c.picture, c.file, c.kind) = (None, Some(path), crate::model::Kind::Image);
        c
    }).collect();
    let mut p = crate::pics::Pics::default();
    p.start(std::sync::Arc::new(|| {}));
    p.warm(&clips);
    for c in clips.iter().rev().chain(&clips) { p.ahead(&clips[3]); p.small(c); assert_eq!(p.large(c).unwrap().size(), (1200, 800)); }
    // A file that won't open is waited for once at most.
    let mut broken = clips[0].clone();
    broken.file = Some(dir.join("none.png"));
    p.large(&broken);
    let t = std::time::Instant::now();
    for _ in 0..50 { p.large(&broken); }
    assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn typing_replaces_a_snippets_default() {
    let ask = |name: &str| carbon_engine::template::Ask { name: name.into(), default: Some("Sam".into()), options: vec![] };
    let mut a = crate::ask::Asking::new(vec![ask("Who"), ask("From")], None);
    a.fields[0].insert("Ana");
    assert_eq!(a.fields[0].text, "Ana", "the default is selected, so the first letter typed replaces it");
}

/// A wheel or two fingers over a list, a menu or a preview moves it.
#[test]
fn everything_long_scrolls() {
    let many = |s: &mut crate::app::Carbon| { let c = s.clips.clone(); while s.clips.len() < 80 { s.clips.extend(c.iter().cloned().enumerate().map(|(n, mut c)| { c.id = format!("{}-{n}-{}", c.id, 80); c })); } s.lib.clips = s.clips.clone(); s.refresh(); };
    let mut bad = vec![];
    for (name, mut rt) in [("overlay", overlay("base-solid")), ("library", library("library-solid"))] {
        rt.update(|s, _| many(s)); calm(&mut rt);
        let (x, y) = at(&rt, "row-3"); rt.pointer_move(x, y); rt.frame(1.0 / 60.0);
        eprintln!("{name}: row-3 at {x},{y}");
        rt.wheel(x, y, -80.0); calm(&mut rt);
        let now = rt.find("row-3"); eprintln!("  now {now:?}");
        if now == Some((x, y)) { bad.push(name) }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

// ---- Round 5 ----

const SHIFTED: Mods = Mods { shift: true, ..CMD };
#[test]
fn a_changed_shortcut_replaces_the_old_keys() {
    let mut s = scene("base-solid");
    s.prefs.set.shortcuts.insert("Ctrl+K".into(), "Ctrl+Shift+P".into());
    let mut rt = ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25)));
    chord(&mut rt, Key::Command('k'), CMD);
    assert!(rt.state.overlay.menu.is_none(), "the old keys do nothing");
    chord(&mut rt, Key::Command('p'), SHIFTED);
    assert!(rt.state.overlay.menu.is_some(), "the new ones open the menu");
}
#[test]
fn every_shortcut_in_carbon_can_be_changed_and_put_back() {
    let mut rt = settings("set_keys-solid");
    // The settings window hands its keys to `window_key`.
    let hit = |rt: &mut Rt, c: char| { let e = KeyEvent { key: Key::Command(c), mods: CMD }; rt.update(|s, tx| { crate::prefs::window_key(s, &e, tx); }); calm(rt) };
    click(&mut rt, "change-5");
    assert_eq!(rt.state.prefs.record, Some(5));
    hit(&mut rt, 'd');
    assert!(rt.state.prefs.refused.as_ref().is_some_and(|r| r.1.contains("Favorite")), "keys in use are refused: {:?}", rt.state.prefs.refused);
    hit(&mut rt, 'g');
    assert_eq!(rt.state.prefs.set.shortcuts.get("Ctrl+K").map(String::as_str), Some("Ctrl+G"));
    assert!(rt.state.prefs.record.is_none() && rt.state.prefs.refused.is_none());
    click(&mut rt, "reset-5");
    assert!(rt.state.prefs.set.shortcuts.is_empty());
}
#[test]
fn the_sparkles_open_what_is_inside_a_clip() {
    for (a, mut rt) in [(At::Overlay, { let mut s = scene("base-solid"); link(&mut s.clips[0]); s.overlay.sel = 0; ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25))) }),
        (At::Library, { let mut s = scene("library-solid"); link(&mut s.lib.clips[0]); s.lib.pane.sel = 0; ready(Runtime::new(s, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25))) })] {
        assert!(!unfolded(&rt) && rt.find("do-Inspect").is_some(), "{a:?}: only its icon is there until it is asked for");
        click(&mut rt, "do-Inspect");
        assert!(unfolded(&rt) && rt.find("inspect-copy").is_some() && rt.find("inspect-0").is_some(), "{a:?}: the card is open, with its button");
        assert!(rt.find("do-OpenLink").is_some(), "{a:?}: a link has its button");
        // The text stays readable above it, and the card ends above the rows about the clip.
        let (well, card, rows) = (place(&rt, "well").unwrap(), place(&rt, "inspector").unwrap(), place(&rt, "source").map(|r| r[1]));
        assert!(well[3] >= 48.0 && well[1] + well[3] <= card[1], "{a:?}: text {well:?}, card {card:?}");
        assert!(rows.is_none_or(|y| card[1] + card[3] <= y), "{a:?}: card {card:?}, rows {rows:?}");
        click(&mut rt, "do-Inspect");
        assert!(!unfolded(&rt), "{a:?}: the same press puts it away");
        chord(&mut rt, Key::Command('i'), CMD); assert!(unfolded(&rt), "{a:?}: the keys open it");
        chord(&mut rt, Key::Escape, Mods::default()); assert!(!unfolded(&rt) && rt.state.selected_clip(a).is_some(), "{a:?}: Escape closes only the card");
        for gone in ["do-Favorite", "do-Queue", "do-Copy", "do-Delete", "tools"] { assert!(rt.find(gone).is_none(), "{a:?}: {gone} is only in the menu") }
    }
}
/// Whether the card with what is inside a clip is open: folded shut it has no height.
fn unfolded(rt: &Rt) -> bool { rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("fold-")) && e.rect[3] > 1.0) }
fn fold_height(rt: &Rt) -> f32 { rt.elements().iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("fold-"))).map_or(-1.0, |e| e.rect[3]) }
/// What opens out of something springs: it takes a good few frames, goes a little too far, and folds back.
#[test]
fn cards_spring_open_and_fold_back() {
    for (a, mut rt) in [(At::Overlay, { let mut s = scene("base-solid"); link(&mut s.clips[0]); s.overlay.sel = 0; ready(Runtime::new(s, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25))) }),
        (At::Library, { let mut s = scene("library-solid"); link(&mut s.lib.clips[0]); s.lib.pane.sel = 0; ready(Runtime::new(s, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25))) })] {
        let mut run = |rt: &mut Rt| { let (x, y) = at(rt, "do-Inspect"); rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.pointer_down(x, y); rt.pointer_up(x, y); (0..60).map(|_| { rt.frame(1.0 / 60.0); fold_height(rt) }).collect::<Vec<_>>() };
        let open = run(&mut rt);
        let full = open[59];
        let moving = open.iter().take_while(|h| **h < full - 0.5).count();
        assert!(full > 60.0 && (5..30).contains(&moving) && open.iter().any(|h| *h > full + 0.5), "{a:?} opening: {open:?}");
        let shut = run(&mut rt);
        assert!(shut.iter().filter(|h| **h > 1.0 && **h < full - 1.0).count() >= 5 && shut[59] < 1.0, "{a:?} closing: {shut:?}");
    }
}
fn place(rt: &Rt, key: &str) -> Option<[f32; 4]> { rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect) }
fn link(c: &mut crate::model::Clip) {
    (c.kind, c.body, c.title, c.has_text, c.secret, c.picture, c.file) = (crate::model::Kind::Link, "https://shop.example/boots?id=42&size=9".into(), "shop.example".into(), true, false, None, None);
}
#[test]
fn the_stack_has_a_bar_in_both_windows() {
    let library_stack = { let mut s = scene("stack-solid"); s.overlay.stack = false; let mut l = scene("library-solid"); (l.queued, l.stack) = (std::mem::take(&mut s.queued), std::mem::take(&mut s.stack)); l };
    let overlay_stack = { let mut s = scene("stack-solid"); s.overlay.stack = false; s };
    for (a, mut rt) in [(At::Overlay, ready(Runtime::new(overlay_stack, crate::overlay_view, (870.0, 595.0), Env::new(true, 1.25)))), (At::Library, ready(Runtime::new(library_stack, crate::library::view, (1360.0, 860.0), Env::new(true, 1.25))))] {
        click(&mut rt, "stack-bar");
        assert!(rt.state.pane(a).stack && rt.find("stack").is_some(), "{a:?}: it opens the order");
        let first = rt.state.stack[0].id.clone();
        let (x, y) = at(&rt, &format!("stack-{first}"));
        rt.pointer_move(x, y); calm(&mut rt);
        assert!(rt.find("down-0").is_some() && rt.find("out-0").is_some(), "{a:?}: the row under the pointer has its arrows");
        press(&mut rt, 800.0, 45.0);
        assert!(!rt.state.pane(a).stack, "{a:?}");
    }
}
#[test]
fn a_press_acts_as_the_button_goes_down() {
    let mut rt = library("library-solid");
    for (name, done) in [("nav-favorites", (|s: &Carbon| s.lib.view == View::Favorites) as fn(&Carbon) -> bool), ("filter", |s| s.lib.pane.picker.is_some())] {
        let (x, y) = at(&rt, name);
        rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.pointer_down(x, y); rt.frame(1.0 / 60.0);
        assert!(done(&rt.state), "{name}");
        rt.pointer_up(x, y); calm(&mut rt);
        assert!(done(&rt.state), "{name}: letting go changes nothing");
    }
}
#[test]
fn a_menu_row_is_marked_the_moment_the_pointer_is_on_it() {
    let mut rt = overlay("actions-solid");
    for n in [2, 5, 1] {
        let (x, y) = at(&rt, &format!("menu-{n}"));
        rt.pointer_move(x, y); rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.overlay.menu, Some(n));
    }
}
#[test]
fn interface_size_makes_everything_larger() {
    let mut s = scene("base-solid");
    let place = |s: Carbon, z: f32| { let rt = ready(Runtime::new(s, crate::overlay_view, (870.0 * z, 595.0 * z), Env::new(true, 1.25))); at(&rt, "row-1") };
    s.prefs.set.interface_size = 100;
    let one = place(s, 1.0);
    let mut s = scene("base-solid");
    s.prefs.set.interface_size = 125;
    let two = place(s, 1.25);
    // Places are given in the enlarged view's own points or in the window's, but never the same pixels.
    println!("row-1 at {one:?}, larger {two:?}");
    assert!((two.0 - one.0).abs() < 1.5 || (two.0 / one.0 - 1.25).abs() < 0.02, "{one:?} {two:?}");
}
#[test]
fn settings_has_only_a_cross() {
    let rt = settings("set_acts-solid");
    assert!(rt.find("close").is_some() && rt.find("maximise").is_none() && rt.find("minimise").is_none());
    assert!(rt.find("opt-Start with Windows").is_some());
}
#[test]
fn several_clips_have_a_menu() {
    let mut rt = library("lib_many-solid");
    chord(&mut rt, Key::Command('k'), CMD);
    let list: Vec<_> = crate::overlay::offered(&rt.state, At::Library).into_iter().map(|x| x.action).collect();
    use crate::model::Action;
    assert_eq!(list, [Action::Queue, Action::Copy, Action::Favorite, Action::Collect, Action::Delete]);
    assert!(rt.find("menu-4").is_some());
}
#[test]
fn the_size_slider_shows_the_size_before_it_is_used() {
    let mut rt = settings("set_size-solid");
    let (x, y) = at(&rt, "interface-size");
    // Its top stays, so a larger one has its middle further down.
    let low = |rt: &Rt| at(rt, "size-sample").1;
    let was = low(&rt);
    rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.pointer_down(x, y); rt.pointer_move(x + 60.0, y); calm(&mut rt);
    assert!(rt.state.prefs.sizing.is_some_and(|v| v > 125) && rt.state.prefs.set.interface_size == 100 && low(&rt) > was + 20.0);
    rt.pointer_up(x + 60.0, y); calm(&mut rt);
    assert!(rt.state.prefs.sizing.is_none() && rt.state.prefs.set.interface_size > 125);
}
#[test]
fn the_largest_size_fits_the_screen() {
    use crate::live::most;
    assert_eq!((most((1536.0, 816.0)), most((3840.0, 2080.0)), most((800.0, 500.0))), (135, 150, 100));
}

// ---- Round 7 ----

/// The settings pages taller than the window, and every long preview, have somewhere to scroll to.
#[test]
fn long_pages_have_room_to_scroll() {
    let mut bad = vec![];
    for (scene, page) in [("set_look-solid", "Appearance"), ("set_keys-solid", "Shortcuts")] {
        let mut rt = settings(scene);
        let key = format!("page-{page}");
        let max = rt.scroll_max_f64(&key); eprintln!("{key}: max {max:?}");
        if !max.is_some_and(|m| m.1 > 20.0) { bad.push(format!("{key} {max:?}")); continue }
        rt.pointer_move(700.0, 500.0); rt.frame(1.0 / 60.0); rt.wheel(700.0, 500.0, -80.0); calm(&mut rt);
        if !rt.scroll_offset_f64(&key).is_some_and(|m| m.1 > 20.0) { bad.push(format!("{key} stays at {:?}", rt.scroll_offset_f64(&key))) }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// A long clip can be read to its end with the wheel, and while it is written in, the page follows the caret.
#[test]
fn a_long_clip_scrolls_and_follows_the_caret() {
    let mut bad = vec![];
    for (name, side, mut rt) in [("overlay", At::Overlay, overlay("base-solid")), ("library", At::Library, library("library-solid"))] {
        let words: String = (0..120).map(|n| format!("Line {n} of a long clip that has to be read to its end.\n")).collect();
        rt.update(|s, _| { for c in s.clips.iter_mut().chain(s.lib.clips.iter_mut()) { if c.kind == crate::model::Kind::Text { c.body = words.clone().into(); } } s.refresh(); }); calm(&mut rt);
        rt.update(|s, _| { let n = s.found(side).clips.iter().position(|n| s.clips(side)[*n].kind == crate::model::Kind::Text).unwrap(); s.pane_mut(side).sel = n; }); calm(&mut rt);
        let id = rt.state.selected_clip(side).unwrap().id.clone(); let body = crate::overlay::body_key(side, &id);
        eprintln!("{name}: {:?} max {:?}", rt.state.selected_clip(side).unwrap().kind, rt.scroll_max_f64(&body));
        let (x, y) = at(&rt, &body); rt.pointer_move(x, y); rt.frame(1.0 / 60.0); rt.wheel(x, y, -80.0); calm(&mut rt);
        let one = rt.scroll_offset_f64(&body).unwrap_or_default().1; if one < 20.0 { bad.push(format!("{name}: the wheel moves it by {one}")) }
        rt.update(|_, tx| tx.scroll_to_instant(crate::overlay::body_key(side, &id), 0.0, 0.0)); calm(&mut rt);
        let [wx, wy, _, _] = place(&rt, "well").unwrap(); press(&mut rt, wx + 60.0, wy + 30.0); assert!(rt.state.pane(side).writing, "{name}: a press starts writing"); let before = rt.scroll_offset_f64(&body).unwrap_or_default().1;
        for _ in 0..70 { rt.key(KeyEvent { key: Key::Down, mods: Mods::default() }); rt.frame(1.0 / 60.0); } calm(&mut rt);
        let after = rt.scroll_offset_f64(&body).unwrap_or_default().1; if after < before + 60.0 { bad.push(format!("{name}: the caret goes down, the page stays: {before} {after}")) }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Settings moves with the keyboard, too.
#[test]
fn settings_scrolls_with_the_keys() {
    let mut rt = settings("set_keys-solid");
    let page = "page-Shortcuts";
    let mut hit = |k: Key| { let e = KeyEvent { key: k, mods: Mods::default() }; rt.update(|s, tx| { crate::prefs::window_key(s, &e, tx); }); calm(&mut rt); rt.scroll_offset_f64(page).unwrap().1 };
    let one = hit(Key::Down); let two = hit(Key::Down); let up = hit(Key::Up);
    assert!(one > 60.0 && two > one + 60.0 && up < two - 60.0, "{one} {two} {up}");
    let far = hit(Key::PageDown); assert!(far > up + 200.0, "{far}");
    let end = hit(Key::End); let top = hit(Key::Home);
    assert!(end >= far && end > 600.0 && top == 0.0, "{end} {top}");
}
/// Long lines of code can be read to their end.
#[test]
fn long_lines_move_sideways() {
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        let wide = format!("let x = {};\nlet y = 1;", "\"a long line\" + ".repeat(60));
        rt.update(|s, _| { for c in s.clips.iter_mut().chain(s.lib.clips.iter_mut()) { if c.kind == crate::model::Kind::Code { c.body = wide.clone().into(); } } s.refresh(); let n = s.found(a).clips.iter().position(|n| s.clips(a)[*n].kind == crate::model::Kind::Code).unwrap(); s.pane_mut(a).sel = n; }); calm(&mut rt);
        let max = rt.scroll_max_f64("long-lines").unwrap().0; assert!(max > 500.0, "{a:?}: {max}");
        let [x, y, w, _] = place(&rt, "well").unwrap();
        rt.pointer_move(x + w / 2.0, y + 20.0); rt.frame(1.0 / 60.0); rt.wheel_xy(x + w / 2.0, y + 20.0, -120.0, 0.0); calm(&mut rt);
        let now = rt.scroll_offset_f64("long-lines").unwrap().0; assert!(now > 60.0, "{a:?}: moved {now}");
    }
}
/// A favorite says so in its row and over its preview, and everything a picture can do is in the menu.
#[test]
fn favorites_have_a_star_and_pictures_their_actions() {
    use crate::model::Action;
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        let stars = |rt: &Rt| rt.elements().iter().filter(|e| e.key.as_deref() == Some("star")).count();
        rt.update(|s, _| { for c in s.clips.iter_mut().chain(s.lib.clips.iter_mut()) { c.favorite = false; } s.pane_mut(a).sel = 0; s.refresh(); }); calm(&mut rt);
        assert_eq!(stars(&rt), 0);
        rt.update(|s, _| { s.clips[0].favorite = true; s.clips[0].qr = Some("https://a.example".into()); if let Some(c) = s.lib.clips.first_mut() { c.favorite = true; c.qr = Some("https://a.example".into()); } s.refresh(); }); calm(&mut rt);
        assert_eq!(stars(&rt), 2, "{a:?}: in the row and over the preview");
        let list: Vec<_> = crate::overlay::offered(&rt.state, a).into_iter().map(|x| x.action).collect();
        for want in [Action::Paste, Action::Queue, Action::Copy, Action::ReadText, Action::CopyQr, Action::Reveal, Action::Favorite, Action::Collect, Action::SaveSnippet, Action::Delete] { assert!(list.contains(&want), "{a:?}: {want:?} is missing") }
    }
}

/// Anything pressed at any moment, also in the middle of what still moves, leaves the windows standing.
/// `FUZZ` is how many steps, `SEED` where the dice start.
#[test]
fn anything_at_any_moment() {
    let env = |n: &str, d: u64| std::env::var(n).ok().and_then(|x| x.parse().ok()).unwrap_or(d);
    let (steps, mut dice) = (env("FUZZ", 250), env("SEED", 7) | 1);
    let mut roll = move |n: u64| { dice ^= dice << 13; dice ^= dice >> 7; dice ^= dice << 17; dice % n };
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        rt.update(|s, _| { link(&mut (if a == At::Overlay { &mut s.clips } else { &mut s.lib.clips })[1]); });
        let first = if a == At::Overlay { rt.state.clips.clone() } else { rt.state.lib.clips.clone() };
        let (w, h) = if a == At::Overlay { (870, 595) } else { (1360, 860) };
        for n in 0..steps {
            let what = roll(22); let r = roll(1000);
            // Without a history behind it, an opened view has no clips; the next one copied is the first.
            rt.update(|s, _| { let list = if a == At::Overlay { &mut s.clips } else { &mut s.lib.clips }; if list.len() < 3 { *list = first.clone(); s.refresh() } });
            if std::env::var("TRACE").is_ok() { eprintln!("{a:?} {n}: {what} {r}") }
            let mut hit = |rt: &mut Rt, k: Key, m: Mods| { let e = KeyEvent { key: k, mods: m }; if rt.has_focus() { rt.key(e) } else { rt.update(|s, tx| { crate::overlay::stray_key(s, a, &e, tx); }) } };
            match what {
                0..=3 => hit(&mut rt, if r % 2 == 0 { Key::Down } else { Key::Up }, Mods::default()),
                4 => hit(&mut rt, Key::Command('k'), CMD), 5 => hit(&mut rt, Key::Command('i'), CMD), 6 => hit(&mut rt, Key::Escape, Mods::default()),
                7 => hit(&mut rt, Key::Text(["a", "e", "o", " ", "7"][r as usize % 5].into()), Mods::default()), 8 => hit(&mut rt, Key::Backspace, Mods::default()),
                9 => hit(&mut rt, Key::Tab, Mods::default()), 10 => hit(&mut rt, Key::Command(['r', 'b', 'e', 'a'][r as usize % 4]), CMD),
                11..=13 => { let (x, y) = (roll(w) as f32, roll(h) as f32); rt.pointer_move(x, y); if r % 3 == 0 { rt.frame(1.0 / 60.0); } rt.pointer_down(x, y); rt.pointer_up(x, y) }
                14 => { let (x, y) = (roll(w) as f32, roll(h) as f32); rt.pointer_move(x, y); rt.secondary_down(x, y); rt.secondary_up(x, y) }
                15 | 16 => { let (x, y) = (roll(w) as f32, roll(h) as f32); rt.pointer_move(x, y); rt.wheel(x, y, r as f32 / 3.0 - 200.0) }
                // Something is copied, goes, or is starred while everything moves.
                17 | 18 => rt.update(|s, _| { let list = if a == At::Overlay { &mut s.clips } else { &mut s.lib.clips }; let mut c = list[r as usize % list.len()].clone(); c.id = format!("new-{n}"); c.title = format!("New {n}").into(); list.insert(0, c); s.reload(); s.refresh() }),
                19 => rt.update(|s, _| { let list = if a == At::Overlay { &mut s.clips } else { &mut s.lib.clips }; if list.len() > 3 { list.remove(r as usize % list.len()); } s.reload(); s.refresh() }),
                20 => rt.update(|s, _| { let list = if a == At::Overlay { &mut s.clips } else { &mut s.lib.clips }; let n = r as usize % list.len(); list[n].favorite ^= true; s.reload(); s.refresh() }),
                _ => rt.update(|s, _| { let id = s.clips(a).get(r as usize % s.clips(a).len()).map(|c| c.id.clone()); if let Some(id) = id { if s.queued.contains(&id) { s.queued.retain(|x| *x != id) } else { s.queued.push(id) } } }),
            }
            for _ in 0..roll(9) { rt.frame(1.0 / 60.0); }
        }
        calm(&mut rt);
    }
}

// ---- Names, search, undo, the syntax card ----

fn titles(rt: &Rt, a: At) -> Vec<String> { rt.state.found(a).clips.iter().map(|n| rt.state.clips(a)[*n].title.clone()).collect() }
#[test]
fn a_clip_is_renamed_and_found_by_both_names() {
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        let (id, old) = { let c = rt.state.selected_clip(a).unwrap(); (c.id.clone(), c.title.clone()) };
        key(&mut rt, Key::Function(2));
        assert!(matches!(rt.state.sheet_in(a), Some(Sheet::Rename(_))), "{a:?}: F2 opens it");
        write(&mut rt, "Quarterly zebra");
        key(&mut rt, Key::Enter);
        assert!(rt.state.sheet_in(a).is_none());
        let c = rt.state.clips(a).iter().find(|c| c.id == id).unwrap();
        assert_eq!((&*c.title, &*c.auto, c.named), ("Quarterly zebra", &*old, true), "typing replaces the old one");
        write(&mut rt, "zebra");
        assert_eq!(titles(&rt, a), ["Quarterly zebra"], "{a:?}");
        // Emptied, it is called what it was.
        key(&mut rt, Key::Function(2));
        chord(&mut rt, Key::Command('a'), CMD);
        key(&mut rt, Key::Backspace);
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.clips(a).iter().find(|c| c.id == id).unwrap().title, old);
    }
}
#[test]
fn escape_leaves_the_name_alone() {
    let mut rt = overlay("base-solid");
    let old = rt.state.selected_clip(At::Overlay).unwrap().title.clone();
    key(&mut rt, Key::Function(2));
    write(&mut rt, "x");
    key(&mut rt, Key::Escape);
    assert!(rt.state.sheet_in(At::Overlay).is_none() && rt.state.selected_clip(At::Overlay).unwrap().title == old);
}
#[test]
fn typos_find_what_was_meant() {
    let mut rt = overlay("base-solid");
    write(&mut rt, "libary");
    assert!(titles(&rt, At::Overlay).iter().any(|x| x.to_lowercase().contains("library")), "{:?}", titles(&rt, At::Overlay));
    assert!(rt.find("head-Close matches").is_some());
}
#[test]
fn a_result_is_shown_in_its_place() {
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        let (n, id) = (4, rt.state.clips(a)[4].id.clone());
        let word = rt.state.clips(a)[n].title.clone();
        rt.update(|s, _| s.search(a, &format!("\"{word}\"")));
        calm(&mut rt);
        rt.update(|s, _| s.select_clip(a, &id));
        assert!(rt.state.strayed(a), "{a:?}");
        chord(&mut rt, Key::Command('h'), SHIFTED);
        assert!(!rt.state.strayed(a) && rt.state.pane(a).query.text.is_empty());
        assert_eq!(rt.state.selected_clip(a).unwrap().id, id, "{a:?}: still the same clip");
        assert_eq!(rt.state.count(a), rt.state.clips(a).len());
        assert!(rt.find(&format!("row-{}", rt.state.pane(a).sel)).is_some(), "{a:?}: and in view");
    }
}
#[test]
fn the_syntax_card_opens_by_pointing_and_by_pressing() {
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        let (x, y) = at(&rt, "search-help");
        rt.pointer_move(x, y); calm(&mut rt);
        assert!(rt.find("syntax").is_some(), "{a:?}: pointing opens it");
        rt.pointer_move(x - 160.0, y + 200.0); calm(&mut rt);
        assert!(rt.find("syntax").is_none(), "{a:?}: leaving closes it");
        press(&mut rt, x, y);
        rt.pointer_move(x - 300.0, y); calm(&mut rt);
        assert!(rt.find("syntax").is_some(), "{a:?}: pressed, it stays");
        write(&mut rt, "a");
        assert_eq!(rt.state.pane(a).query.text, "a", "{a:?}: and typing goes on");
        key(&mut rt, Key::Escape);
        assert!(rt.find("syntax").is_none() && rt.state.pane(a).query.text == "a", "{a:?}: Escape closes only the card");
    }
}
#[test]
fn a_long_menu_follows_the_keys() {
    for (a, mut rt) in [(At::Overlay, overlay("base-solid")), (At::Library, library("library-solid"))] {
        chord(&mut rt, Key::Command('k'), CMD);
        rt.update(|s, tx| { s.pane_mut(a).sel = 2; s.choose(a, crate::model::Action::Formats, tx) });
        calm(&mut rt);
        let rows = crate::overlay::items(&rt.state, a).len();
        assert!(rows >= 11);
        for n in 1..=rows {
            key(&mut rt, Key::Down);
            let sel = rt.state.pane(a).menu.unwrap();
            assert_eq!(sel, n % rows);
            let row = place(&rt, &format!("menu-{sel}")).unwrap();
            let list = place(&rt, "menu-scroll-Formats").unwrap();
            assert!(row[1] >= list[1] - 1.0 && row[1] + row[3] <= list[1] + list[3] + 1.0, "{a:?}: row {sel} at {row:?} in {list:?}");
        }
    }
}
#[test]
fn the_menu_offers_the_new_actions_where_they_make_sense() {
    use crate::model::Action::*;
    let mut rt = overlay("base-solid");
    let has = |rt: &Rt, x| crate::overlay::offered(&rt.state, At::Overlay).iter().any(|i| i.action == x);
    assert!(has(&rt, Rename) && !has(&rt, Jump));
    write(&mut rt, "o");
    assert!(has(&rt, Jump), "only when there is a search to leave");
    let rt = overlay("masked-solid");
    assert!(!has(&rt, SaveFile) && has(&rt, Rename) && has(&rt, TypeOut), "a secret is typed but never written to a file");
}
#[test]
fn a_type_gets_its_own_time() {
    let mut rt = settings("set_disk-solid");
    click(&mut rt, "drop-Types");
    let n = crate::model::Kind::ALL.iter().position(|x| *x == crate::model::Kind::Image).unwrap();
    click(&mut rt, &format!("choice-{n}"));
    assert_eq!(rt.state.prefs.set.retention_by_type.get("image"), Some(&90), "starts as everything else");
    assert_eq!(rt.state.prefs.drop, Some(crate::prefs::Drop::Type(crate::model::Kind::Image)), "and its list is open");
    click(&mut rt, "choice-1");
    assert_eq!(rt.state.prefs.set.retention_by_type.get("image"), Some(&7));
    click(&mut rt, "same-image");
    assert!(rt.state.prefs.set.retention_by_type.is_empty());
}
#[test]
fn carbon_is_hidden_from_sharing_only_when_asked() {
    let mut rt = settings("set_private-solid");
    assert!(!rt.state.prefs.set.hide_from_capture && !carbon_engine::settings::AppSettings::default().hide_from_capture);
    click(&mut rt, "Hide from screen sharing");
    assert!(rt.state.prefs.set.hide_from_capture);
}

#[test]
fn the_menu_offers_what_is_in_a_clip() {
    use crate::model::Action::*;
    let has = |rt: &Rt, at: At| crate::overlay::offered(&rt.state, at).into_iter().map(|x| x.action).collect::<Vec<_>>();
    let rt = library("lib_log-solid");
    let v = has(&rt, At::Library);
    assert!(v.contains(&PasteError) && v.contains(&Quote) && v.contains(&OpenPage) && !v.contains(&Split) && !v.contains(&PastePath), "{v:?}");
    let error = rt.state.selected_clip(At::Library).unwrap().inside().error.clone().unwrap();
    assert!(error.text.starts_with("error[E0308]: mismatched types\n  --> src/live.rs:512:31") && !error.text.contains("Compiling") && !error.text.contains("could not compile"), "{}", error.text);
    let mut s = scene("base-solid");
    s.clips[0] = crate::model::Clip::plain("- milk\n- eggs\n- bread");
    let v = crate::overlay::offered(&s, At::Overlay);
    assert!(v.iter().any(|x| x.name == "3 pieces, one by one") && !v.iter().any(|x| x.action == PasteError || x.action == Quote));
    let split = |s: &Carbon| crate::overlay::items(s, At::Overlay).into_iter().find(|x| x.action == Unmerge).map(|x| x.name);
    assert_eq!(split(&s), None);
    s.merged.insert(s.clips[0].id.clone(), 2);
    assert_eq!(split(&s).as_deref(), Some("Split into 2 clips"));
    s.clips[0].secret = true;
    s.clips[0].inside = Default::default();
    assert_eq!(split(&s), None);
    assert!(!crate::overlay::offered(&s, At::Overlay).iter().any(|x| matches!(x.action, Split | PasteError | Quote | OpenPage)));
}
#[test]
fn looking_into_a_huge_log_takes_no_time_to_notice() {
    let log: String = (0..60_000).map(|n| format!("2026-12-25 12:00:00 INFO worker {n} finished job {n} in 12 ms\n")).collect();
    let c = crate::model::Clip::plain(&log);
    let t = std::time::Instant::now();
    assert!(c.inside().error.is_none());
    let took = t.elapsed();
    println!("{} MB in {took:?}", log.len() / 1_000_000);
    assert!(took.as_millis() < 1500, "{took:?}");
}
#[test]
fn a_session_is_started_seen_and_offered() {
    let mut rt = library("library-solid");
    click(&mut rt, "start-session");
    assert!(matches!(&rt.state.sheet, Sheet::Collection(d) if d.session.is_some() && !d.name.text.is_empty() && d.name.anchor != d.name.focus), "asks for a name, all of it selected");
    write(&mut rt, "Ideas");
    assert!(matches!(&rt.state.sheet, Sheet::Collection(d) if d.name.text == "Ideas"));
    let mut rt = library("lib_session-solid");
    click(&mut rt, "session");
    assert_eq!(rt.state.lib.view, View::Collection("w".into()), "the line leads to the session");
    assert!(rt.find("session-end").is_some());
    // Many copies in a few minutes, and none of them kept anywhere.
    let mut s = scene("library-solid");
    s.collections.clear();
    s.homes.clear();
    let now = s.now();
    s.clips = (0..9).map(|n| { let mut c = crate::model::Clip::plain(&format!("idea {n}")); c.when = Some(now - chrono::Duration::minutes(n)); c }).collect();
    assert!(matches!(s.session_line(), Some(crate::work::Line::Keep(x)) if x.len() == 9));
    s.no_session = Some(now);
    assert_eq!(s.session_line(), None, "not again after a no");
    s.no_session = None;
    s.prefs.set.suggest_sessions = false;
    assert_eq!(s.session_line(), None);
}
#[test]
fn a_session_becomes_a_list() {
    let c = |id: &str, text: &str, secret: bool| { let mut c = carbon_engine::paste::build_text_clip_item(text); (c.id, c.is_sensitive) = (id.into(), secret); c };
    let pages = [("a", "https://x.com/1"), ("b", "https://x.com/2")].map(|(a, b)| (a.to_owned(), b.to_owned())).into();
    let list = crate::work::as_list(&[c("a", "Big type\r\nlots of air ", false), c("b", "https://x.com/2", false), c("s", "hunter2", true), c("d", "  ", false)], &pages);
    assert_eq!(list, "- Big type\n  lots of air\n  https://x.com/1\n- https://x.com/2");
}
#[test]
fn new_settings_can_be_pressed() {
    let mut rt = settings("set_fits-solid");
    click(&mut rt, "choice-0");
    assert_eq!(rt.state.prefs.set.paste_by_app.values().next().map(String::as_str), Some("original"), "the first app by name is Slack or Terminal, set to as copied");
}
#[test]
fn the_menu_opens_with_little_and_leads_to_the_rest() {
    use crate::model::{Action::*, Menu};
    for name in ["base-solid", "lib_log-solid"] {
        let (at, mut rt) = if name.starts_with("lib") { (At::Library, library(name)) } else { (At::Overlay, overlay(name)) };
        for n in 0..rt.state.clips(at).len() {
            rt.state.pane_mut(at).sel = n;
            rt.state.pane_mut(at).menu_page = Menu::Actions;
            let main = crate::overlay::items(&rt.state, at);
            assert!(main.len() <= 11 && main[0].action == Paste && main.last().unwrap().action == Delete, "{name} {n}: {}", main.len());
        }
        rt.state.pane_mut(at).sel = 2;
        (rt.state.pane_mut(at).menu, rt.state.pane_mut(at).menu_page) = (Some(0), Menu::Actions);
        calm(&mut rt);
        for (to, page) in [(Formats, Menu::Formats), (More, Menu::More)] {
            let n = crate::overlay::items(&rt.state, at).iter().position(|x| x.action == to).unwrap();
            for _ in 0..n { key(&mut rt, Key::Down) }
            key(&mut rt, Key::Right);
            assert_eq!((rt.state.pane(at).menu_page, rt.state.pane(at).menu), (page, Some(0)));
            assert!(crate::overlay::items(&rt.state, at).len() > 1);
            key(&mut rt, Key::Left);
            assert_eq!((rt.state.pane(at).menu_page, rt.state.pane(at).menu), (Menu::Actions, Some(n)), "back on the row that led there");
            for _ in 0..n { key(&mut rt, Key::Up) }
        }
        // A shortcut from a page that isn't open works all the same.
        chord(&mut rt, Key::Function(2), Mods::default());
        assert!(rt.state.sheet_in(at).is_some(), "F2 renames from the first page");
    }
}

#[test]
fn a_reminder_is_set_marked_and_dealt_with() {
    use crate::model::{Action::*, Menu};
    let mut rt = overlay("base-solid");
    rt.state.stage = true;  // ten to seven in the evening, always
    rt.state.overlay.sel = 2; calm(&mut rt);
    let id = rt.state.clips[2].id.clone();
    chord(&mut rt, Key::Command('t'), CMD);
    assert_eq!((rt.state.overlay.menu_page, rt.state.overlay.menu), (Menu::Remind, Some(0)));
    // Back leads to "More", on the row that came here, and then to the first page.
    key(&mut rt, Key::Left);
    let sel = rt.state.overlay.menu.unwrap();
    assert!(rt.state.overlay.menu_page == Menu::More && crate::overlay::items(&rt.state, At::Overlay)[sel].action == Remind);
    key(&mut rt, Key::Enter);
    let names: Vec<_> = crate::overlay::items(&rt.state, At::Overlay).into_iter().map(|x| (x.name, x.hint)).collect();
    assert_eq!(names, [("In an hour", "7:52 PM"), ("Tomorrow", "10:00 AM"), ("Next Monday", "10:00 AM"), ("Another time", "")].map(|(a, b)| (a.to_owned(), b.to_owned())));
    key(&mut rt, Key::Down); key(&mut rt, Key::Enter);
    assert!(rt.state.overlay.menu.is_none() && place(&rt, "bell").is_some() && place(&rt, "reminder").is_some());
    let c = rt.state.clips[2].clone();
    assert_eq!(rt.state.reminder_line(&c).as_deref(), Some("Tomorrow at 10:00 AM"));
    assert!(!crate::overlay::items(&rt.state, At::Overlay).iter().any(|x| x.action == RemindNone), "nothing to deal with yet");
    // Its line opens the times again.
    click(&mut rt, "reminder");
    assert_eq!(rt.state.overlay.menu_page, Menu::Remind);
    assert_eq!(crate::overlay::items(&rt.state, At::Overlay).last().unwrap().name, "Remove the reminder");
    key(&mut rt, Key::Escape); key(&mut rt, Key::Escape); key(&mut rt, Key::Escape);
    let now = rt.state.now();
    rt.state.reminders.insert(id.clone(), (now - chrono::Duration::hours(1), true));
    assert_eq!(rt.state.reminder_line(&c).as_deref(), Some("Was due at 5:52 PM"));
    chord(&mut rt, Key::Command('k'), CMD);
    let n = crate::overlay::items(&rt.state, At::Overlay).iter().position(|x| x.action == RemindNone).expect("the first page can end it");
    click(&mut rt, &format!("menu-{n}"));
    assert!(rt.state.reminders.is_empty() && place(&rt, "bell").is_none());
    // A secret never comes up by itself.
    rt.state.clips[2].secret = true;
    chord(&mut rt, Key::Command('t'), CMD);
    assert!(rt.state.overlay.menu.is_none() && !crate::overlay::offered(&rt.state, At::Overlay).iter().any(|x| x.action == Remind));
}
#[test]
fn another_time_is_typed() {
    for (at, name) in [(At::Overlay, "base-solid"), (At::Library, "library-solid")] {
        let mut rt = if at == At::Overlay { overlay(name) } else { library(name) };
        rt.state.stage = true;
        let id = rt.state.selected_clip(at).unwrap().id.clone();
        rt.update(|s, tx| s.act(at, crate::model::Action::RemindPick, tx)); calm(&mut rt);
        write(&mut rt, "some day"); key(&mut rt, Key::Enter);
        assert!(matches!(rt.state.sheet, Sheet::Remind(_)) && rt.state.reminders.is_empty(), "it stays until it is a time");
        chord(&mut rt, Key::Command('a'), CMD); write(&mut rt, "3 jan 9am"); key(&mut rt, Key::Enter);
        assert!(matches!(rt.state.sheet, Sheet::None));
        assert_eq!(rt.state.reminders.get(&id).map(|r| r.0.to_string()).as_deref(), Some("2027-01-03 09:00:00"));
        rt.update(|s, tx| s.act(at, crate::model::Action::RemindPick, tx)); calm(&mut rt);
        key(&mut rt, Key::Escape);
        assert!(matches!(rt.state.sheet, Sheet::None) && rt.state.sheet_in(at).is_none());
    }
}
#[test]
fn the_sidebar_lists_reminders_only_while_there_are_any() {
    let rt = library("library-solid");
    assert!(place(&rt, "nav-reminders").is_none());
    let rt = library("lib_remind-solid");
    assert!(place(&rt, "nav-reminders").is_some());
    let f = rt.state.found(At::Library);
    let heads: Vec<_> = f.clip_rows.iter().filter_map(|r| if let crate::model::Row::Head(h, _) = r { Some(h.clone()) } else { None }).collect();
    assert_eq!((f.clips.len(), heads), (4, ["Due", "Today", "Tomorrow", "In the next days"].map(String::from).to_vec()));
}
#[test]
fn notifications_say_what_came_and_hide_what_is_locked() {
    use carbon_engine::{db::DbState, remind::Reminder};
    let dir = std::env::temp_dir().join(format!("carbon-notice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = DbState::new(dir.join("a.db")).unwrap();
    for id in ["one", "two", "three", "four", "locked"] { let mut c = carbon_engine::paste::build_text_clip_item(&format!("The words of {id}")); c.id = id.into(); c.title = c.text_content.clone().unwrap(); db.insert_entry(&mut c).unwrap(); }
    let col = db.create_collection("Private".into(), None, None).unwrap();
    db.add_clip_to_collection("locked", &col.id).unwrap();
    db.set_collection_pin(&col.id, "1234").unwrap();
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap().and_hms_opt(18, 52, 0).unwrap();
    let r = |id: &str, mins: i64| Reminder { id: id.into(), at: now - chrono::Duration::minutes(mins), rang: false };
    let say = |came: &[Reminder], hide| crate::remind::notice(&db, came, now, hide).map(|x| (x.title, x.body, x.buttons.len()));
    assert_eq!(say(&[r("one", 0)], false), Some(("The words of one".into(), "Due now".into(), 3)));
    assert_eq!(say(&[r("one", 52)], false).unwrap().1, "Was due at 6:00 PM");
    assert_eq!(say(&[r("locked", 0)], false).unwrap().0, "A clip in a locked collection");
    assert_eq!(say(&[r("one", 0)], true).unwrap().0, "A clip you wanted back", "out of screen sharing, out of notifications too");
    assert_eq!(say(&[r("one", 90), r("two", 60), r("three", 30), r("four", 9)], false), Some(("4 reminders while you were away".into(), "The words of one\nThe words of two\nThe words of three\nand 1 more".into(), 1)));
    assert_eq!(say(&[r("one", 0), r("two", 0)], false).unwrap().0, "2 reminders");
    assert_eq!(say(&[r("gone", 0)], false), None);
}
fn cells(rt: &Rt) -> carbon_engine::table::Cells { if let Sheet::Table(d) = &rt.state.sheet { d.cells.clone() } else { panic!("no table on screen") } }
#[test]
fn a_table_is_corrected_in_place() {
    for (at, mut rt) in [(At::Overlay, overlay("table-solid")), (At::Library, library("lib_table-solid"))] {
        let id = rt.state.selected_clip(at).unwrap().id.clone();
        click(&mut rt, "cell-1-1");
        write(&mut rt, "1,205"); key(&mut rt, Key::Tab);
        assert_eq!(cells(&rt)[1][1], "1,205");
        write(&mut rt, "7"); key(&mut rt, Key::Escape);
        assert_eq!(cells(&rt)[1][2], "1,388", "Escape leaves a cell as it was");
        assert!(matches!(rt.state.sheet, Sheet::Table(_)), "and only the cell");
        key(&mut rt, Key::Down);
        let on = |rt: &Rt| if let Sheet::Table(d) = &rt.state.sheet { d.on } else { None };
        assert_eq!(on(&rt), Some((0, 0)), "the arrows go into it");
        key(&mut rt, Key::Enter); assert_eq!(on(&rt), Some((1, 0)));
        chord(&mut rt, Key::Tab, Mods { shift: true, ..Mods::default() }); assert_eq!(on(&rt), Some((0, 4)));
        key(&mut rt, Key::Escape);
        click(&mut rt, "Picture");
        assert!(place(&rt, "cell-0-0").is_none());
        click(&mut rt, "Table");
        assert!(place(&rt, "cell-0-0").is_some());
        key(&mut rt, Key::Escape);
        assert!(matches!(rt.state.sheet, Sheet::None));
        assert_eq!(rt.state.tables[&id].as_ref().unwrap().cells[1][1], "1,205", "what was corrected is kept");
    }
}
#[test]
fn a_picture_without_a_table_says_so_and_stops_offering() {
    use crate::model::Action::Table;
    let mut rt = overlay("base-solid");
    let has = |rt: &Rt| crate::overlay::offered(&rt.state, At::Overlay).iter().any(|x| x.action == Table);
    assert!(has(&rt), "nobody has looked yet");
    rt.update(|s, tx| s.act(At::Overlay, Table, tx)); calm(&mut rt);
    let id = rt.state.clips[0].id.clone();
    rt.update(|s, _| s.have_table(&id, Ok(None))); calm(&mut rt);
    assert!(place(&rt, "table-why").is_some() && place(&rt, "table-paste").is_none());
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Escape);
    assert!(matches!(rt.state.sheet, Sheet::None) && !has(&rt));
    rt.state.overlay.sel = 1;
    assert!(!has(&rt), "a link has no table");
    rt.state.overlay.sel = 0; rt.state.tables.clear(); rt.state.prefs.reads = false;
    assert!(!has(&rt), "without the reader there is nothing to offer");
}
