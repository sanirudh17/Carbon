//! The quick overlay: 750 by 475, search on top, list and preview, two pills along the bottom.
use crate::ui::Lifted;
use crate::app::{Carbon, Pick, Sheet};
use crate::icons as i;
use crate::model::{Action, At, Menu, Clip, Kind, Row, Snip, Tab, placeholders};
use crate::theme::Theme;
use crate::ui::{self, Behind, BODY, BODY_M, BODY_S, EDGE, FOOT, LABEL, TITLE, fit, hrow, ic, mono, sans, t};
use rune::{Color, El, Icon, Key, KeyEvent, Span, SurfaceFit, Tx, col, el, text, text_input};

pub const W: f32 = 750.0;
pub const H: f32 = 475.0;
/// Room for the shadow around the window: left and right, top, bottom.
pub const MARGIN: [f32; 3] = [60.0, 32.0, 88.0];
pub const TOP: f32 = 48.0;
const LIST_H: f32 = H - TOP;
const ROW: f32 = 36.0;
pub const SPLIT: f32 = 311.0;
pub const SPLIT_MIN: f32 = 240.0;
pub const SPLIT_MAX: f32 = 410.0;

/// "slack.exe" as people write it.
pub fn app_name(app: &str) -> String {
    let a = app.trim_end_matches(".exe").trim_end_matches(".EXE");
    match a.to_ascii_lowercase().as_str() {
        "code" | "vscode" => "Visual Studio Code".into(), "msedge" | "edge" => "Edge".into(), "explorer" => "File Explorer".into(), "windowsterminal" => "Terminal".into(),
        _ => { let mut c = a.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }
    }
}

/// Everything inside the window edge. `behind` picks real glass or, on a drawn desktop, a blur.
pub fn window(s: &Carbon, behind: Behind) -> El {
    let k = &s.theme();
    let o = &s.overlay;
    let bar = stack_room(s);
    let body = match s.sheet_in(At::Overlay) {
        Some(Sheet::Snippet(_)) => ui::popping(crate::sheets::snippet_editor(s, k).key("editor-page"), (0.5, 0.5)),
        _ => el().key("main-page").w_full().h_full().transition_motion(ui::enter(), rune::Anim::INSTANT)
            .child(ui::liquid(k, el().key("under-overlay").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .child(header(s, k, At::Overlay))
                .maybe((bar > 0.0).then(|| stack_bar(s, k, At::Overlay)), |e, x| e.child(x.pin(Some(8.0), Some(TOP), None, None).w(o.split - 16.0)))
                .child(list(s, k).pin(Some(8.0), Some(TOP + bar), None, None).size(o.split - 11.0, LIST_H - bar))
                .child(el().pin(Some(o.split + 1.0), Some(TOP), Some(0.0), Some(FOOT)).child(preview(s, k)))
                .child(split(s, k))))
            .child(foot(tabs(s, k), actions(s, k, At::Overlay)))
            // Anything open closes at a press outside it, as with Escape.
            .maybe((o.stack || o.menu.is_some() || o.picker.is_some() || o.help_held).then_some(()), |e, _| e.child(ui::backdrop(|s, _| s.shut(At::Overlay))))
            .maybe(o.stack.then_some(()), |e, _| e.child(stack(s, k, At::Overlay, o.split - 16.0).pin(Some(8.0), Some(TOP), None, None)))
            .maybe(o.help.then_some(()), |e, _| e.child(syntax(s, k, At::Overlay)))
            .maybe(o.menu, |e, sel| e.child(menu(s, k, At::Overlay, sel)))
            .maybe(o.picker, |e, sel| e.child(picker(s, k, At::Overlay, sel))),
    };
    el().size(W, H).radius(20.0).shadow_outside().box_shadow(ui::drop(28.0, 70.0, -12.0, k.shadow))
        .child(ui::surface(k, 20.0, k.win, behind))
        .child(el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0)).clip_rounded(19.0).child(body)
            .maybe(crate::sheets::over(s, k, At::Overlay, (W - 2.0, H - 2.0)), |e, x| e.child(x))
            .maybe(s.note.as_ref().filter(|_| s.at == At::Overlay), |e, (words, _)| e.child(note(s, k, words, if s.sheet_in(At::Overlay).is_some() { 14.0 } else { ui::OVER + 4.0 }))))
}

/// The two pills along the bottom, as one row: the right one gives way before they could meet.
pub fn foot(left: El, right: El) -> El {
    hrow().key("foot").pin(Some(EDGE), None, Some(EDGE), Some(EDGE)).justify_between().gap(10.0).child(left).child(right.shrink().min_w(0.0))
}
/// A short message, in the middle of its whole window and over everything in it.
/// What was deleted can be brought back from here.
pub fn note(s: &Carbon, k: &Theme, words: &str, up: f32) -> El {
    let undo = s.note_undo.then(|| hrow().key("note-undo").role("button").label("Undo").h_full().gap(7.0).child(t("Undo", BODY_S, k.text)).child(ui::keys(k, &["Ctrl", "Z"], false)).on_press(|s: &mut Carbon, tx: &mut Tx| { let at = s.at; s.undo_delete(at, tx) }));
    hrow().key("note-place").pin(Some(0.0), None, Some(0.0), Some(up)).justify_center().transition(rune::Transition::offset(0.0, 6.0).combined(rune::Transition::opacity())).transition_motion(ui::enter(), ui::leave())
        .child({
            let e = ui::pill(k).key("note").role("status").pl(13.0).pr(if undo.is_some() { 6.4 } else { 13.0 }).child(t(words.to_owned(), BODY, if undo.is_some() { k.text_2 } else { k.text }));
            e.maybe(undo, |e, u| e.child(ui::vline(k).mx(9.0)).child(u))
        })
}

pub trait Maybe: Sized { fn maybe<T>(self, v: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self; }
impl Maybe for El { fn maybe<T>(self, v: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self { match v { Some(v) => f(self, v), None => self } } }

/// Search field and filter, for both windows. The caller adds what follows.
pub fn header(s: &Carbon, k: &Theme, at: At) -> El {
    let p = s.pane(at);
    let clips = p.tab == Tab::Clips;
    let from = p.only.as_ref().filter(|_| clips);
    let hint = match (from, clips) { (Some(a), _) => format!("Search in {}", app_name(a)), (_, true) => "Search clips".into(), _ => "Search snippets".into() };
    let filter = match (&p.filter, &p.only) { (Some(f), _) => f.name().to_owned(), _ if p.starred => "Favorites".into(), (_, Some(x)) if !clips => x.clone(), _ => match (clips, at) { (false, _) => "All tags", (_, At::Overlay) => "All types", _ => "All apps" }.to_owned() };
    let field = el().grow(1.0).min_w(0.0).h(24.0)
        // Drawn here rather than by the field, so the caret stands clear of the first letter.
        .maybe(p.query.text.is_empty().then_some(()), |e, _| e.child(t(hint.clone(), TITLE, k.text_3).absolute(4.0, 0.0)))
        .child(text_input(&p.query, TITLE).key("query").label(hint).single_line().w_full()
            .color(k.text).caret(k.accent, k.accent_wash)
            // What works as a filter shows it.
            .spans(s.found(at).filters.iter().filter(|r| r.end <= p.query.text.len()).map(|r| Span::new(r.start, r.end).color(k.accent)).collect::<Vec<_>>())
            .caret_style(rune::CaretStyle { width: 2.0, radius: 1.0, ..Default::default() })
            .on_edit(move |s: &mut Carbon| &mut s.pane_mut(at).query)
            .on_input_change(move |s: &mut Carbon, tx: &mut Tx| { s.pane_mut(at).sel = 0; s.show_match(at, tx) })
            .on_input_key(move |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| key(s, at, e, tx)));
    let e = hrow().key("search").pin(Some(0.0), Some(0.0), Some(0.0), None).h(TOP).px(16.0).gap(9.0)
        .child(ic(&i::SEARCH01_BOLD, fit(TOP, 15.0), k.text_2)).maybe(from, |e, app| e.child(chip(s, k, at, app))).child(field)
        .maybe((at == At::Overlay).then(|| crate::work::mark(s, k)).flatten(), |e, x| e.child(x))
        // Rests beside the field: pointing at it is enough, and a press keeps the card open.
        .child(hrow().key("search-help").role("button").label("Search syntax").size(24.0, 24.0).radius(7.0).justify_center().fill(if p.help_held { k.select } else { Color::TRANSPARENT }).hover_fill(k.fill).child(ic(&i::HELP_CIRCLE, fit(24.0, 14.0), if p.help { k.text } else { k.text_3 }))
            .on_hover_change(move |s: &mut Carbon, on, _| { let p = s.pane_mut(at); if !p.help_held { p.help = on && p.menu.is_none() && p.picker.is_none() } })
            .on_press(move |s: &mut Carbon, tx: &mut Tx| { let p = s.pane_mut(at); p.help_held = !p.help_held; (p.help, p.menu, p.picker, p.stack) = (p.help_held, None, None, false); tx.focus("query", false) }));
    // The chip already says which app, so the library's app list steps aside for it.
    if at == At::Library && from.is_some() { return e }
    e.child(hrow().key("filter").role("button").label(filter.clone()).h(24.0).px(7.0).mr(-7.0).radius(7.0).gap(5.0).hover_fill(k.fill).press_on_down()
        .child(t(filter, sans(12.0, 450.0, 24.0), k.text_2)).child(ic(&i::ARROW_DOWN01_BOLD, fit(24.0, 11.0), k.text_3))
        .on_press(move |s: &mut Carbon| { let p = s.pane_mut(at); (p.picker, p.menu, p.stack, p.help, p.help_held) = (if p.picker.is_some() { None } else { Some(0) }, None, false, false, false) }))
}

/// "Only from this app", in the search field. The cross clears it, as Backspace does in an empty field.
fn chip(s: &Carbon, k: &Theme, at: At, app: &str) -> El {
    hrow().key("app-chip").h(24.0).pl(7.0).pr(3.0).gap(6.0).radius(7.0).fill(k.select).border(1.0, k.line)
        .child(s.pics.app(app, fit(24.0, 14.0), k)).child(t(app_name(app), sans(12.0, 500.0, 24.0), k.text))
        .child(hrow().key("app-chip-clear").role("button").label("Show every app").size(fit(24.0, 18.0), fit(24.0, 18.0)).radius(5.0).justify_center().hover_fill(k.select).child(ic(&i::CANCEL01, 10.0, k.text_2))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.drop_only(at); tx.focus("query", false) }))
}
/// The logo of the app a clip came from. Pressing it shows everything from that app.
pub fn from_app(s: &Carbon, k: &Theme, at: At, c: &Clip, id: String) -> El {
    let art = s.pics.app(&c.app, 14.0, k);
    if c.app.is_empty() { return art }
    let app = c.app.clone();
    hrow().key(id).role("button").label(format!("Only from {}", app_name(&app))).help(format!("Only from {}", app_name(&app)))
        .size(24.0, 24.0).mx(-5.0).radius(7.0).justify_center().hover_fill(k.select).child(art)
        .on_press(move |s: &mut Carbon, tx: &mut Tx| s.only_from(at, &app, tx))
}

pub fn label(k: &Theme, s: &str, first: bool) -> El {
    let r = hrow().px(8.0).child(t(s.to_owned(), LABEL, k.text_3));
    if first { r.h(24.0) } else { r.h(32.0).pt(8.0) }
}

/// Name with the searched letters in the accent colour.
pub fn name(k: &Theme, s: &str, q: &str, style: rune::TextStyle) -> El {
    text(s.to_owned()).font(style).color(k.text).grow(1.0).shrink().min_w(0.0).truncate().spans(ui::matches(s, q).into_iter().map(|(a, b)| Span::new(a, b).color(k.accent)).collect::<Vec<_>>())
}

fn line(k: &Theme, n: usize, on: bool) -> El {
    let e = hrow().key(format!("row-{n}")).role("option").h(ROW).pl(7.0).pr(9.0).gap(9.0).radius(9.0).press_on_down()
        .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.select(At::Overlay, n); s.show_match(At::Overlay, tx) })
        .on_secondary_press(move |s: &mut Carbon, _, _| { s.select(At::Overlay, n); (s.overlay.menu, s.overlay.menu_page) = (Some(0), Menu::Actions) })
        .on_double_press(move |s: &mut Carbon, tx: &mut Tx| { s.select(At::Overlay, n); s.act(At::Overlay, Action::Paste, tx) });
    ui::row_motion({ let e = e.child(ui::glide(on, "overlay-row", 9.0, k.select)); if on { e } else { e.hover_fill(k.fill) } })
}

pub fn thumb(p: &crate::pics::Pics, k: &Theme, c: &Clip, size: f32) -> El {
    if let Some(img) = p.small(c) {
        return el().size(size, size).radius(7.0).fill(k.fill).pixels_fit(&img, SurfaceFit::Fill).border(1.0, k.line);
    }
    if let Some(color) = c.swatch {
        return el().size(size, size).radius(7.0).fill(color).border(1.0, Color::WHITE.alpha(0.14));
    }
    ui::icon_slot(k, c.kind.icon(), size)
}

/// A queued clip's place in the paste stack, in a slot of its own before the app icon. The next one
/// to paste is brighter; long numbers widen the slot and shorten the title.
pub fn place(s: &Carbon, k: &Theme, c: &Clip) -> Option<El> {
    let n = s.queued.iter().position(|id| *id == c.id)?;
    Some(turn(k, n).label(format!("{} in the paste stack", n + 1)))
}
/// When a clip's turn comes, on a round counter. The next one is filled.
fn turn(k: &Theme, n: usize) -> El {
    // The line is as tall as the counter and the digits all as wide, so any number stands in its middle.
    let (h, digits) = (20.0, rune::TextStyle { features: "'tnum' 1", ..sans(11.0, if n == 0 { 600.0 } else { 500.0 }, 20.0) });
    let e = hrow().paint_contained_self().min_w(h).h(h).px(if n < 9 { 0.0 } else { 5.0 }).radius(h / 2.0).justify_center();
    let e = if n == 0 { e.fill(k.text) } else { e.border(1.0, k.edge) };
    e.child(t((n + 1).to_string(), digits, if n == 0 { k.sheet.alpha(1.0) } else { k.text_2 }))
}
fn clip_row(s: &Carbon, k: &Theme, n: usize, c: &Clip) -> El {
    let on = n == s.overlay.sel;
    let style = if c.mono { rune::TextStyle { weight: if on { 500.0 } else { 400.0 }, ..mono(12.0, 20.0) } } else if on { ui::BODY_M } else { BODY };
    line(k, n, on).drag_out(move |s: &Carbon| s.carry(At::Overlay, n, false)).child(thumb(&s.pics, k, c, fit(ROW, 24.0))).child(name(k, &c.title, &s.found(At::Overlay).marks, style)).maybe(joined(s, k, c), |e, x| e.child(x)).maybe(star(k, c), |e, x| e.child(x)).maybe(crate::remind::bell(s, k, c, ROW), |e, x| e.child(x)).maybe(place(s, k, c), |e, x| e.child(x)).child(from_app(s, k, At::Overlay, c, format!("from-{n}")).drag_out(move |s: &Carbon| s.carry(At::Overlay, n, false)))
}
fn snip_row(s: &Carbon, k: &Theme, n: usize, x: &Snip) -> El {
    let on = n == s.overlay.sel;
    line(k, n, on).child(ui::icon_slot(k, x.icon, fit(ROW, 24.0)))
        .child(name(k, &x.name, &s.found(At::Overlay).marks, if on { ui::BODY_M } else { BODY }))
        .child(t(x.keyword.clone(), mono(12.0, 20.0), k.text_2))
}

fn list(s: &Carbon, k: &Theme) -> El {
    let clips = s.overlay.tab == Tab::Clips;
    let f = s.found(At::Overlay);
    let count = if clips { f.clip_rows.len() } else { f.snip_rows.len() };
    // Each list keeps to its own rows: while one slides out, the other is already the one on show.
    let row = move |s: &Carbon, i: usize| { let f = s.found(At::Overlay); if clips { f.clip_rows.get(i).cloned() } else { f.snip_rows.get(i).cloned() } };
    let body = if count == 0 {
        let words = if s.overlay.query.text.is_empty() { "Nothing here yet" } else { "No matches" };
        let first = !clips && s.snips.is_empty();
        col().w_full().items_start().child(hrow().h(ROW).px(8.0).child(t(words, BODY, k.text_3))).maybe(first.then_some(()), |e, _| e.child(first_snippet(k, At::Overlay).ml(8.0)))
    } else {
        col().key(if clips { "clip-rows" } else { "snip-rows" }).w_full().pr(8.0).pb(FOOT + 8.0).growth(rune::GrowthSpec::default()).virtual_rows(count, ROW,
            move |s: &Carbon, i| row(s, i).map_or_else(|| format!("gone-{i}"), |r| row_key(&r)).into(),
            move |s: &Carbon, i| {
                let k = &s.theme();
                match row(s, i) {
                    Some(Row::Head(name, first)) => ui::row_motion(label(k, &name, first).key(format!("head-{name}"))),
                    Some(Row::Item(n)) if clips => s.found_clip(At::Overlay, n).map_or_else(el, |c| clip_row(s, k, n, c)),
                    Some(Row::Item(n)) => s.found_snip(At::Overlay, n).map_or_else(el, |x| snip_row(s, k, n, x)),
                    None => el(),
                }
            })
    };
    let side = if clips { "list-clips" } else { "list-snips" };
    ui::fade_bottom(el().key("list").role("listbox").child(ui::sliding(el().key(side).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)), if clips { -18.0 } else { 18.0 }).child(ui::scrolls(k, col().key(format!("{side}-scroll")).w_full().h_full().scroll_padding_sides([24.0, 0.0, FOOT, 0.0]), body))), LIST_H, FOOT + 10.0, 4.0)
}
pub fn row_key(r: &Row) -> String { match r { Row::Head(name, _) => format!("head-{name}"), Row::Item(n) => format!("row-{n}") } }

fn split(s: &Carbon, k: &Theme) -> El {
    let o = &s.overlay;
    ui::divider(k, o.split_hover, o.split_drag.is_some()).key("split").pin(Some(o.split - 5.0), Some(TOP + 4.0), None, Some(FOOT))
        .on_hover_change(|s: &mut Carbon, on, _| s.overlay.split_hover = on)
        .on_drag(|s: &mut Carbon, d, _| {
            let from = *s.overlay.split_drag.get_or_insert(s.overlay.split);
            s.overlay.split = (from + d.dx).round().clamp(SPLIT_MIN, SPLIT_MAX);
            if d.phase == rune::Phase::Up { s.overlay.split_drag = None; s.save_layout() }
        })
        .on_double_press(|s: &mut Carbon| { s.overlay.split = SPLIT; s.save_layout() })
}

/// What is known about a clip: where it came from, then what is inside it. Rows with something to
/// copy carry their own button.
pub fn facts(s: &Carbon, k: &Theme, at: At, c: &Clip) -> El {
    lines(s, at, c).into_iter().enumerate().fold(col().w_full(), |e, (n, (what, v, copy))| {
        let v = ui::value(k, v);
        let v = if what == "Source" {
            let app = c.app.clone();
            hrow().key("source").role("button").label(format!("Only from {}", app_name(&app))).help(format!("Only from {}", app_name(&app))).h(24.0).px(7.0).mr(-7.0).gap(7.0).min_w(0.0).shrink().radius(7.0).hover_fill(k.fill)
                .child(s.pics.app(&c.app, 14.0, k)).child(v).on_press(move |s: &mut Carbon, tx: &mut Tx| s.only_from(at, &app, tx))
        } else if what == "Page" {
            hrow().key("page").role("button").label("Open the page it came from").help(s.pages.get(&c.id).cloned().unwrap_or_default()).h(24.0).px(7.0).mr(-7.0).gap(6.0).min_w(0.0).shrink().radius(7.0).hover_fill(k.fill)
                .child(v).child(ic(&i::ARROW_UP_RIGHT01, fit(24.0, 12.0), k.text_3)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.open_page(at, tx))
        } else if what == "Reminder" {
            hrow().key("reminder").role("button").label("Change the reminder").help("Change the reminder").h(24.0).px(7.0).mr(-7.0).gap(6.0).min_w(0.0).shrink().radius(7.0).hover_fill(k.fill)
                .child(ic(&i::NOTIFICATION01, fit(24.0, 13.0), if s.is_due(c) { k.accent } else { k.text_3 })).child(v).on_press(move |s: &mut Carbon, tx: &mut Tx| s.act(at, Action::Remind, tx))
        } else if let Some(copy) = copy {
            hrow().gap(8.0).min_w(0.0).shrink().child(v).child(hrow().key(format!("copy-{n}")).role("button").label(format!("Copy {}", what.to_lowercase())).help("Copy").size(24.0, 24.0).mr(-5.0).radius(7.0).justify_center().hover_fill(k.fill).child(ic(&i::COPY01, 14.0, k.text_2))
                .on_press(move |s: &mut Carbon, tx: &mut Tx| match &copy { Copy::Do(a) => s.act(at, *a, tx), Copy::Text(x) => s.copy(x, tx) }))
        } else { v };
        // The words found in a picture are only a glimpse here; pressing them opens the whole text.
        let v = if what == "Text" { v.key("open-text").role("button").label("Open the text").cursor(rune::Cursor::Pointer).on_press(move |s: &mut Carbon, tx: &mut Tx| s.read_text(at, tx)) } else { v };
        e.child(ui::info_row(k, what, v))
    })
}
pub enum Copy { Do(Action), Text(String) }
/// The rows under a clip. The overlay has room for five, so there what is inside the clip
/// takes the place of its type and length.
pub fn lines(s: &Carbon, at: At, c: &Clip) -> Vec<(String, String, Option<Copy>)> {
    let found = found_inside(s, at, c);
    let seen = s.insight(c);
    // The bar over the preview already says what it is.
    let mut v: Vec<_> = c.facts.iter().filter(|x| x.0 != "Type").map(|(a, b)| (a.to_string(), b.clone(), None)).collect();
    v.extend(found.into_iter().map(|(a, b, x)| (a.to_owned(), b, Some(Copy::Do(x)))));
    if let Some(x) = s.reminder_line(c) {
        // The overlay has room for five; how large it is can wait.
        if at == At::Overlay && v.len() > 4 { let n = v.iter().position(|x| matches!(&*x.0, "Size" | "Length" | "Dimensions")).unwrap_or(v.len() - 1); v.remove(n); }
        v.push(("Reminder".into(), x, None));
    }
    // Where it came from and went, as far as there is room.
    let room = if at == At::Overlay { 5 } else { usize::MAX };
    if !c.secret && v.len() < room && let Some(p) = s.pages.get(&c.id) { v.push(("Page".into(), crate::work::host(p).to_owned(), None)) }
    if v.len() < room && let Some(x) = s.trail(c) { v.push(("Pasted in".into(), x, None)) }
    if let Some(x) = seen && x.kind == "color" { v.extend(x.rows.iter().map(|(a, b)| (a.clone(), b.clone(), Some(Copy::Text(b.clone()))))) }
    v
}

// ---- Over the preview ----

/// How much room the bar takes.
pub const BAR: f32 = 36.0;
/// What a clip is, in words.
fn type_name(s: &Carbon, c: &Clip) -> String {
    if c.secret { return "Secret".into() }
    let kind = c.facts.iter().find(|x| x.0 == "Type").map_or_else(|| c.kind.name().to_owned(), |x| x.1.clone());
    if c.kind != Kind::Text { return kind }
    match s.insight(c) {
        Some(x) if x.kind == "json" => "Text (JSON)".into(),
        Some(x) if x.kind == "jwt" => "Text (JWT)".into(),
        _ if c.inside().error.is_some() => "Log".into(),
        _ if crate::model::is_markdown(excerpt(&c.body, "")) => "Text (Markdown)".into(),
        _ => "Text (Plain)".into(),
    }
}
/// The other way a clip can be read, if there is one.
fn better_word(s: &Carbon, c: &Clip) -> Option<&'static str> {
    if c.secret { return None }
    if let Some(x) = s.insight(c) && c.has_text && x.decoded.is_some() { return Some(if x.kind == "json" { "Formatted" } else { "Decoded" }) }
    (c.doc().is_some() || c.formatted().is_some() || (c.kind == Kind::Text && c.inside().error.is_none() && crate::model::is_markdown(excerpt(&c.body, "")))).then_some("Formatted")
}
/// The line over a clip's preview: what it is, how it is shown, and where it opens. Everything else that can
/// be done with a clip is in the menu, Ctrl K.
pub fn preview_bar(s: &Carbon, k: &Theme, at: At, c: &Clip) -> El {
    let raw = s.pane(at).raw || s.pane(at).writing;
    let e = hrow().key("preview-bar").instant_changes().w_full().h(BAR - 8.0).mb(8.0).gap(4.0)
        .child(ic(c.kind.icon(), fit(BAR - 8.0, 14.0), k.text_3)).child(t(type_name(s, c), LABEL, k.text_2).ml(5.0).shrink().min_w(0.0).truncate()).maybe(star(k, c), |e, x| e.child(x.ml(3.0))).child(el().grow(1.0));
    let e = e.maybe(better_word(s, c), |e, word| {
        let (seen, source) = if word == "Decoded" { (&i::EYE, "As copied") } else { (&i::TEXT_FONT, "Plain text") };
        e.child(ui::segments(k, "view-switch", &[(word, Some(seen), !raw), (source, Some(&i::SOURCE_CODE), raw)], move |s, n, _| { s.keep_text(at); s.pane_mut(at).raw = n == 1 }))
    });
    let e = match c.kind {
        Kind::Link if !c.secret => e.child(hrow().key("do-OpenLink").role("button").label("Open").help("Open in the browser, Ctrl O").h(ui::tall(26.0)).paint_contained_self().pl(8.0).pr(10.0).gap(6.0).radius(7.0).lifted(k)
            .child(ic(&i::ARROW_UP_RIGHT01, fit(26.0, 13.0), k.text_2)).child(t("Open", sans(12.0, 450.0, 20.0), k.text)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.choose(at, Action::OpenLink, tx))),
        Kind::File | Kind::Image => e.child(ui::icon_button(k, "do-Reveal", &i::FOLDER_OPEN, "Show in folder, Ctrl Shift F", false).lifted(k).on_press(move |s: &mut Carbon, tx: &mut Tx| s.choose(at, Action::Reveal, tx))),
        _ => e,
    };
    // Only the icon says that there is more to a clip; what it is shows when it is asked for.
    let open = s.inspecting(at);
    e.maybe(detected(s, c), |e, x| e.child(ui::icon_button(k, "do-Inspect", &i::SPARKLES, format!("{}, Ctrl I", if open { "Hide what is inside".to_owned() } else { x.title.clone() }), open).lit(k, 1.0).press_scale(0.97).on_press(move |s: &mut Carbon, tx: &mut Tx| s.choose(at, Action::Inspect, tx))))
}
/// What Carbon found in a clip, except in a color, whose codes are among its facts already.
fn detected(s: &Carbon, c: &Clip) -> Option<std::rc::Rc<carbon_engine::inspect::Inspection>> { s.insight(c).filter(|x| x.kind != "color") }
const FOUND_ROW: f32 = 28.0;
const FOUND_HEAD: f32 = 40.0;
/// What is inside a clip: the parts of a link, a token's claims, a time in words. The card comes out under the
/// text when the icon over it is pressed (or with Ctrl I), and goes the same way. Its button copies the whole
/// thing, a row only its own value. `room` is how much height it may take; also says how much it does.
/// It is always there, folded shut: that way it can spring open from the top and fold back.
pub fn inspector(s: &Carbon, k: &Theme, at: At, c: &Clip, room: f32) -> (Option<El>, f32) {
    let Some(x) = detected(s, c) else { return (None, 0.0) };
    let open = s.inspecting(at);
    let fold = |card: El| {
        let inside = card.opacity(if open { 1.0 } else { 0.0 }).opacity_motion(rune::Curve::tween(if open { 0.16 } else { 0.12 }, rune::Easing::EASE_OUT)).offset(0.0, if open { 0.0 } else { -18.0 }).offset_motion(if open { ui::SPRING.into() } else { ui::fold_back() });
        let e = el().key(format!("fold-{}", c.id)).w_full().shrink_by(0.0).animated_changes().transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
            .animated_height_auto(open, if open { ui::SPRING.into() } else { ui::fold_back() }).child(col().w_full().pb(8.0).child(inside));
        if open { e } else { e.inert().a11y_hidden() }
    };
    let done = s.inspect_copied;
    let whole = x.copy.1.clone();
    let copy = hrow().key("inspect-copy").role("button").label(x.copy.0).help(format!("{}, Ctrl Shift I", x.copy.0)).h(ui::tall(26.0)).paint_contained_self().pl(8.0).pr(10.0).gap(6.0).radius(7.0).lifted(k)
        .child(ic(if done { &i::TICK02 } else { &i::COPY01 }, fit(26.0, 12.0), if done { k.accent } else { k.text_2 })).child(t(if done { "Copied" } else { x.copy.0 }, sans(12.0, 500.0, 20.0), k.text))
        .on_press(move |s: &mut Carbon, tx: &mut Tx| s.copy_found(&whole, tx));
    let head = hrow().w_full().h(FOUND_HEAD).pl(12.0).pr(7.0).gap(8.0).child(ic(&i::SPARKLES, fit(FOUND_HEAD, 13.0), k.accent)).child(t(x.title.clone(), BODY_S, k.text).truncate().shrink().min_w(0.0))
        .maybe(x.badge.as_ref(), |e, (word, _)| e.child(t(word.clone(), LABEL, k.text_2).truncate().shrink().min_w(0.0))).child(el().grow(1.0)).child(copy);
    let rows = x.rows.iter().enumerate().map(|(n, (what, v))| {
        let shown = v.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect::<String>();
        let v = v.clone();
        hrow().key(format!("inspect-{n}")).role("button").label(format!("Copy {what}")).help(format!("Copy {what}")).w_full().h(FOUND_ROW).pl(8.0).pr(9.0).gap(12.0).radius(7.0).hover_fill(k.select)
            .child(t(what.clone(), BODY, k.text_2).w(92.0).truncate()).child(t(shown, BODY_M, k.text).grow(1.0).shrink().min_w(0.0).truncate()).child(ic(&i::COPY01, fit(FOUND_ROW, 12.0), k.text_3))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| s.copy(&v, tx))
    }).collect::<Vec<_>>();
    // A row cut in half says that there are more.
    let most = ((room - FOUND_HEAD - 14.0) / FOUND_ROW).floor().max(1.0);
    let tall = if rows.is_empty() { 0.0 } else { FOUND_ROW * if rows.len() as f32 > most { most - 0.5 } else { rows.len() as f32 } };
    let card = ui::edged(k, col().key("inspector").role("region").label(x.title.clone()).w_full().radius(10.0).fill(k.card), false).child(head);
    let taken = |h: f32| if open { h } else { 0.0 };
    if tall == 0.0 { return (Some(fold(card)), taken(FOUND_HEAD + 8.0)) }
    let list = ui::scrolls(k, col().key("inspect-scroll").w_full().h(tall), col().w_full().children(rows));
    (Some(fold(card.child(ui::hline(k)).child(el().w_full().px(4.0).pt(4.0).pb(4.0).child(list)))), taken(FOUND_HEAD + 1.0 + tall + 8.0 + 8.0))
}
/// The mark of a favorite, beside its name.
pub fn star(k: &Theme, c: &Clip) -> Option<El> { c.favorite.then(|| ic(&i::STAR_FILLED, fit(ROW, 13.0), k.text).key("star").role("image").label("Favorite").transition_motion(ui::enter(), ui::leave())) }
/// Says that a clip is several quick copies in one, as its name shows only the first.
pub fn joined(s: &Carbon, k: &Theme, c: &Clip) -> Option<El> { s.merged.get(&c.id).filter(|_| !c.secret).map(|n| t(format!("{n} copies"), sans(11.0, 450.0, 20.0), k.text_3).key("joined")) }
/// The clip as it reads best: formatted, or decoded. `None` when it is plain already.
fn better(s: &Carbon, at: At, c: &Clip) -> Option<(&'static str, El)> {
    if c.secret { return None }
    let k = &s.theme();
    let f = s.found(at);
    let q = &*f.marks;
    if let Some(x) = s.insight(c) && c.has_text && let Some(d) = &x.decoded { return Some((if x.kind == "json" { "Formatted" } else { "Decoded" }, code(k, excerpt(d, q), q, (12.0, 20.0)))) }
    if let Some(d) = c.doc() { return Some(("Formatted", crate::rich::view(s, k, &d, q, at == At::Overlay, s.pics.large(c)))) }
    let own = c.formatted();
    let md = excerpt(own.or_else(|| (c.kind == Kind::Text && c.inside().error.is_none() && crate::model::is_markdown(excerpt(&c.body, ""))).then_some(&*c.body))?, q);
    // Written by a person, a new line is a new line and `<name>` a word; both would go missing.
    let (md, lines) = if own.is_some() { (md.to_owned(), false) } else { carbon_engine::markdown::shown(md) };
    Some(("Formatted", rune_kit::Markdown::new(md).hard_breaks(lines).html_as_text(own.is_none()).selectable(true).render(&markdown(k)).selection_group(true).highlight_texts(|x| ui::marks(k, x, q))))
}
fn markdown(k: &Theme) -> rune_kit::MarkdownStyle {
    let look = rune_kit::MarkdownStyle::neutral(!k.look.light).text(k.text).muted(k.text_2).link(k.accent).body_font(sans(13.0, 400.0, 21.0))
        .inline_code_bg(k.fill).inline_code_text(k.text).code_block_font(mono(12.0, 20.0)).code_block_text(k.text).rule(k.line).quote_rule(k.edge).strong_weight(600.0).strong_color(k.text).syntax_highlight(false);
    [(17.0, 24.0), (15.0, 22.0), (14.0, 21.0), (13.0, 21.0), (13.0, 21.0), (13.0, 21.0)].into_iter().zip(1..).fold(look, |e, ((size, line), n)| e.heading_font(n, sans(size, 600.0, line)))
}
/// The scroll box a clip's text is in.
pub fn body_key(at: At, id: &str) -> String { format!("{}-{id}", if at == At::Overlay { "preview" } else { "lib-body" }) }
/// Text longer than this shows a part of itself until it is being changed.
const LONG: usize = 20_000;
/// The start of a long text, or the part of it with the searched word in.
fn excerpt<'a>(s: &'a str, q: &str) -> &'a str {
    if s.len() <= LONG { return s }
    let hit = ui::matches(s, q).first().map_or(0, |x| x.0);
    let from = if hit < LONG * 3 / 4 { 0 } else { let near = s.floor_char_boundary(hit - 2000); s[..near].rfind('\n').filter(|n| near - n < 2000).map_or(near, |n| n + 1) };
    &s[from..s.floor_char_boundary(from + LONG)]
}
/// A clip's text: masked, formatted, or its own letters, which can be selected and changed right
/// here. The switch between the last two only appears when they differ.
pub fn text_of(s: &Carbon, k: &Theme, at: At, c: &Clip, scroll: impl FnOnce(El) -> El) -> El {
    let inside = |e: El| el().w_full().px(14.0).pt(6.0).pb(12.0).child(e);
    if c.secret { return ui::ground(k, false, el().w_full().grow(1.0).min_h(0.0).child(scroll(inside(secret(s, k, at, c))).h_full()).child(eye(s, k, at, c).mt(6.0).mr(6.0))) }
    let raw = s.pane(at).raw || s.pane(at).writing;
    let good = if raw { None } else { better(s, at, c) };
    // A very long clip opens with its start; the rest is one press away.
    let cut = !raw && c.body.len() > LONG && c.doc().is_none();
    let own = match good { Some((_, good)) => el().w_full().pt(4.0).child(good), None => written(s, k, at, c) };
    let own = if !cut { own } else { col().w_full().child(own).child(hrow().key("show-all").role("button").label("Show all of it").h(ui::tall(28.0)).paint_contained_self().mt(8.0).px(10.0).radius(7.0).self_start().lifted(k).child(t(format!("Show all {} characters", crate::live::grouped(c.body.chars().count() as u64)), LABEL, k.text))
        .on_press(move |s: &mut Carbon| s.pane_mut(at).raw = true)) };
    ui::ground(k, s.pane(at).writing, scroll(inside(own)))
}
/// Rows for what a picture holds: its text and its QR code. While searching, the part that matches.
pub fn found_inside(s: &Carbon, at: At, c: &Clip) -> Vec<(&'static str, String, Action)> {
    let f = s.found(at);
    let q = &*f.marks;
    let line = |x: &str| match ui::matches(x, q).first() { Some(hit) => ui::around(x, hit.0), None => x.chars().take(400).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") };
    let mut v = vec![];
    if s.reading.as_ref() == Some(&c.id) { v.push(("Text", "Reading…".into(), Action::ReadText)) }
    else if let Some(x) = c.ocr.as_ref().filter(|x| !x.trim().is_empty()) { v.push(("Text", line(x), Action::CopyRead)) }
    if let Some(x) = &c.qr { v.push(("QR code", line(x), Action::CopyQr)) }
    v
}

/// Line numbers beside code.
fn numbered(k: &Theme, src: &str, (size, line): (f32, f32), body: El) -> El {
    let count = src.lines().count().max(1);
    let numbers: Vec<String> = (1..=count).map(|n| n.to_string()).collect();
    let wide = 14.0_f32.max(count.to_string().len() as f32 * (size - 0.5) * 0.62);
    rune::row().w_full().gap(14.0).child(text(numbers.join("\n")).font(mono(size - 0.5, line)).color(k.text_3).w(wide).align(rune::Align::End).wrap())
        // Long lines move sideways; the numbers stay.
        .child(ui::sideways(k, rune::row().key("long-lines").grow(1.0).min_w(0.0), body.shrink_by(0.0).pb(10.0)))
}
/// Code to read and copy from: line numbers, colours, and the searched words marked.
pub fn code(k: &Theme, src: &str, q: &str, size: (f32, f32)) -> El {
    numbered(k, src, size, text(src.to_owned()).font(mono(size.0, size.1)).color(k.text).selectable(true).spans(crate::syntax::spans(k, src)).text_highlights(ui::marks(k, src, q)))
}
/// The clip's own text as a field that looks like text until it is pressed. What is typed is kept as
/// soon as the field is left.
fn written(s: &Carbon, k: &Theme, at: At, c: &Clip) -> El {
    let p = s.pane(at);
    let f = s.found(at);
    let q = &*f.marks;
    // A log is lines, like code, whatever marks are in it.
    let coded = c.kind == Kind::Code || c.kind == Kind::Text && c.inside().error.is_some();
    let size = (12.0, 20.0);
    let style = if coded { mono(size.0, size.1) } else { sans(13.0, 400.0, 22.0) };
    if c.body.len() > LONG && !p.raw && !p.writing {
        let part = excerpt(&c.body, q);
        if coded { return code(k, part, q, size).pt(4.0) }
        return t(part.to_owned(), style, k.text).key("long-text").w_full().wrap_anywhere().pt(4.0).selectable(true).text_highlights(ui::marks(k, part, q));
    }
    let edit = s.body(at, c);
    let field = text_input(&edit, style).key("edit-text").label("Clip text").color(k.text).caret(k.accent, k.accent_wash).caret_style(rune::CaretStyle { width: 2.0, radius: 1.0, ..Default::default() }).return_inserts_newline(true)
        .text_highlights(ui::marks(k, &edit.text, q))
        .on_edit(move |s: &mut Carbon| &mut s.pane_mut(at).body.get_mut().get_or_insert_with(|| crate::model::Body { id: String::new(), was: String::new(), text: Default::default() }).text)
        .on_focus_change(move |s: &mut Carbon, on, _| if on { let p = s.pane_mut(at); (p.writing, p.menu, p.picker, p.stack) = (true, None, None, false) } else { s.keep_text(at); })
        .on_input_key(move |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| writing_key(s, at, e, tx));
    if coded { numbered(k, &edit.text, size, field.nowrap().spans(crate::syntax::spans(k, &edit.text))).pt(4.0) } else { field.w_full().wrap_anywhere().pt(4.0) }
}
/// Keys while a clip's text is being changed. Return makes a new line; Ctrl+Return pastes the text
/// as it is now, Escape goes back to the list, and every other shortcut works as it does there.
fn writing_key(s: &mut Carbon, at: At, e: &KeyEvent, tx: &mut Tx) -> bool {
    let (cmd, shift) = (e.mods.cmd || e.mods.ctrl, e.mods.shift);
    let letter = match &e.key { Key::Command(c) => Some(c.to_ascii_lowercase()), Key::Text(x) if cmd => x.chars().next().map(|c| c.to_ascii_lowercase()), _ => None };
    match (&e.key, letter) {
        (Key::Escape, _) => { s.keep_text(at); tx.focus("query", false) }
        (Key::Enter, _) if cmd || shift => { s.keep_text(at); s.act(at, if shift { Action::Queue } else { Action::Paste }, tx); if shift { tx.focus("query", false) } }
        (_, Some('s')) if !shift => { let kept = s.keep_text(at); s.pane_mut(at).writing = true; if kept { s.say("Saved".into(), tx) } tx.focus("edit-text", false) }
        // Undo, copy and the like belong to the field.
        (_, Some('a' | 'c' | 'v' | 'x' | 'y' | 'z')) if !shift || letter == Some('z') || letter == Some('v') => return false,
        (_, Some(_)) => { s.keep_text(at); tx.focus("query", false); return key(s, at, e, tx) }
        _ => return false,
    }
    true
}

/// A snippet with its `{placeholders}` as quiet chips.
pub fn template(k: &Theme, body: &str, q: &str, style: rune::TextStyle) -> El {
    let (mut plain, mut chips) = (String::new(), Vec::new());
    for (part, chip) in placeholders(body) {
        let a = plain.len();
        plain.push_str(part);
        if chip { chips.push((a, plain.len())) }
    }
    let spans: Vec<Span> = chips.iter().map(|&(a, b)| Span::new(a, b).color(k.text)).collect();
    let marks = ui::marks(k, &plain, q);
    text(plain).font(style).color(k.text).w_full().wrap().spans(spans).selectable(true).text_highlights(marks)
        .span_boxes(chips.into_iter().map(|(a, b)| (a..b, rune::SpanBox::new().bg(k.select).pad_x(6.0, 6.0).radius(5.0))))
}

fn preview(s: &Carbon, k: &Theme) -> El {
    let p = ui::sliding(col().key(if s.overlay.tab == Tab::Clips { "preview-clips" } else { "preview-snips" }).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).pt(2.0).px(14.0), if s.overlay.tab == Tab::Clips { -18.0 } else { 18.0 });
    match s.overlay.tab {
        Tab::Clips => {
            let Some(c) = s.selected_clip(At::Overlay) else { return p };
            if s.shown { s.ahead(At::Overlay); }
            let p = p.child(preview_bar(s, k, At::Overlay, c));
            // The text above keeps a few lines, whatever else there is.
            let card = inspector(s, k, At::Overlay, c, LIST_H - FOOT - BAR - 10.0 - 72.0 - lines(s, At::Overlay, c).len() as f32 * ui::INFO).0;
            let gap = || el().h(8.0);
            let facts = |s, k, at, c| col().w_full().maybe(card, |e, x| e.child(x)).child(facts(s, k, at, c));
            if c.kind == Kind::Image && let Some(img) = s.pics.large(c) {
                let n = s.overlay.sel;
                return p.child(ui::swapping(ui::edged(k, el().key(format!("shot-{}", c.id)).w_full().grow(1.0).min_h(80.0).radius(12.0).fill(k.fill).pixels_fit(&img, SurfaceFit::Fill), false)).drag_out(move |s: &Carbon| s.carry(At::Overlay, n, false)).drag_preview_label(c.title.chars().take(40).collect::<String>()))
                    .child(gap()).child(facts(s, k, At::Overlay, c));
            }
            if c.kind == Kind::Color && !s.overlay.writing { return p.child(ui::edged(k, el().w_full().grow(1.0).min_h(40.0).radius(12.0).fill(c.swatch.unwrap_or(k.fill)), false)).child(gap()).child(facts(s, k, At::Overlay, c)) }
            let scroll = |e: El| ui::scrolls(k, ui::swapping(col().key(body_key(At::Overlay, &c.id))).grow(1.0).min_h(0.0).w_full(), e);
            p.child(text_of(s, k, At::Overlay, c, scroll)).child(gap()).child(facts(s, k, At::Overlay, c))
        }
        Tab::Snippets => {
            let Some(x) = s.selected_snip(At::Overlay) else { return p };
            let rows = col().w_full()
                .child(ui::info_row(k, "Keyword", keyword(s, k, x)))
                .maybe((!x.tags.is_empty()).then_some(()), |e, _| e.child(ui::info_row(k, if x.tags.len() > 1 { "Tags" } else { "Tag" }, tags(k, At::Overlay, x))))
                .child(ui::info_row(k, "Used", ui::value(k, match x.used { 1 => "1 time".to_owned(), n => format!("{n} times") })))
                .child(ui::info_row(k, "Last used", ui::value(k, x.last_used.clone())));
            p.child(ui::ground(k, false, ui::scrolls(k, ui::swapping(col().key(format!("snippet-{}", x.id))).grow(1.0).min_h(0.0).w_full(), el().w_full().px(14.0).pt(8.0).pb(12.0).child(template(k, &x.body, &s.found(At::Overlay).marks, sans(13.0, 400.0, 23.0)))))).child(el().h(8.0)).child(rows)
        }
    }
}
/// A snippet's tags. Pressing one shows everything with it, as an app's icon does for clips.
pub fn tags(k: &Theme, at: At, x: &Snip) -> El {
    if x.tags.is_empty() { return ui::value(k, "None") }
    x.tags.iter().fold(hrow().gap(2.0).mr(-6.0).shrink().min_w(0.0), |e, tag| {
        let only = tag.clone();
        e.child(hrow().key(format!("tag-{tag}")).role("button").label(format!("Only {tag}")).help(format!("Only {tag}")).h(24.0).px(6.0).radius(7.0).hover_fill(k.select).child(ui::value(k, tag.clone()))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| s.only_from(at, &only, tx)))
    })
}
/// What an empty snippet list offers.
pub fn first_snippet(k: &Theme, at: At) -> El {
    hrow().key("first-snippet").role("button").label("New snippet").h(ui::tall(28.0)).paint_contained_self().pl(9.0).pr(11.0).gap(6.0).radius(8.0).lifted(k).child(ic(&i::PLUS_SIGN, 12.0, k.text)).child(t("New snippet", LABEL, k.text))
        .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.open(at, Sheet::new_snippet()); tx.focus("snippet-name", false) })
}
/// A snippet's keyword. Until typing it does something, the way to make it so is right beside it.
pub fn keyword(s: &Carbon, k: &Theme, x: &Snip) -> El {
    if x.keyword.is_empty() { return ui::value(k, "None") }
    let word = t(x.keyword.clone(), mono(12.0, 20.0), k.text);
    if s.prefs.set.snippet_expansion_enabled || (s.engine.is_none() && s.stage) { return word }
    hrow().gap(10.0).child(t(x.keyword.clone(), mono(12.0, 20.0), k.text_3)).child(hrow().key("turn-on-typing").role("button").label("Turn on typing keywords").help("Typing keywords in other apps is off").h(ui::tall(24.0)).paint_contained_self().px(8.0).radius(7.0).lifted(k).child(t("Turn on", LABEL, k.text))
        .on_press(|s: &mut Carbon, _: &mut Tx| s.consent = true))
}

fn tabs(s: &Carbon, k: &Theme) -> El {
    if !s.show_snippets { return el() }
    [(Tab::Clips, "Clips"), (Tab::Snippets, "Snippets")].into_iter().fold(ui::pill(k).key("tabs").role("tablist").px((ui::PILL - fit(ui::PILL, ui::PILL - 6.4)) / 2.0), |e, (tab, name)| {
        let on = s.overlay.tab == tab;
        let h = fit(ui::PILL, ui::PILL - 6.4);
        let part = hrow().key(name).role("tab").label(name).h(h).px(11.0).radius(h / 2.0).press_on_down();
        let part = part.child(ui::glide_up(k, on, "overlay-tab", h / 2.0));
        e.child(part.child(t(name, if on { PILL_S } else { PILL_T }, if on { k.text } else { k.text_2 }))
            .on_press(move |s: &mut Carbon, tx: &mut Tx| { s.show_tab(At::Overlay, tab); tx.focus("query", false) }))
    })
}

/// Words on the pills, and the one that counts.
pub const PILL_T: rune::TextStyle = sans(12.0, 450.0, 20.0);
pub const PILL_S: rune::TextStyle = sans(12.0, 500.0, 20.0);
/// The pill on the right: what Enter does, and the rest behind it. The app’s name is what shortens when there
/// is too little room.
pub fn actions(s: &Carbon, k: &Theme, at: At) -> El {
    let p = s.pane(at);
    let half = |id: &'static str, words: String, style, ink, cap: El| {
        let name = id == "paste" || id == "save-edit";
        let e = hrow().key(id).role("button").label(words.clone()).h_full().gap(6.0).child({ let e = t(words, style, ink); if name { e.max_w(170.0).min_w(0.0).shrink().truncate() } else { e } }).child(cap);
        if name { e.min_w(0.0).shrink() } else { e }
    };
    let pill = ui::pill(k).key("actions").instant_changes().pl(12.0).pr(6.4).gap(5.0);
    let paste = if s.overlay.target.is_empty() { "Paste".to_owned() } else { format!("Paste to {}", s.overlay.target) };
    if p.writing {
        return pill.child(half("cancel-edit", "Done".into(), BODY, k.text_2, ui::key(k, "Esc", false)).on_press(move |s: &mut Carbon, tx: &mut Tx| { s.keep_text(at); tx.focus("query", false) })).child(ui::vline(k))
            .child(half("save-edit", paste, BODY_S, k.text, hrow().gap(4.0).child(ui::key(k, "Ctrl", false)).child(ui::key(k, "↵", true))).on_press(move |s: &mut Carbon, tx: &mut Tx| { s.keep_text(at); s.act(at, Action::Paste, tx) }));
    }
    let page = p.menu.map(|_| p.menu_page);
    let open = page.is_some();
    let more = open;
    let rest = half("more", "Actions".into(), if more { BODY_S } else { BODY }, if more { k.text } else { k.text_2 }, ui::keys(k, &["Ctrl", "K"], false)).press_on_down()
        .on_press(move |s: &mut Carbon| { let p = s.pane_mut(at); (p.menu, p.menu_page, p.picker, p.stack) = (if more { None } else { Some(0) }, Menu::Actions, None, false) });
    let many = s.picked(at);
    if many > 0 && p.confirm {
        return pill.child(half("keep", "Keep".into(), BODY, k.text_2, ui::key(k, "Esc", false)).on_press(move |s: &mut Carbon| s.pane_mut(at).confirm = false)).child(ui::vline(k))
            .child(half("delete-many", format!("Delete {many} clips"), BODY_S, k.danger, ui::key(k, "↵", false)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.act(at, Action::Delete, tx)));
    }
    if many > 0 {
        return pill.child(half("unpick", "Deselect".into(), BODY, k.text_2, ui::key(k, "Esc", false)).on_press(move |s: &mut Carbon| s.unpick(at))).child(ui::vline(k))
            .child(half("queue-many", format!("Stack {many} clips"), BODY_S, k.text, ui::key(k, "↵", !open)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.act(at, Action::Queue, tx))).child(ui::vline(k)).child(rest);
    }
    pill.child(half("paste", paste, BODY_S, if open { k.text_2 } else { k.text }, ui::key(k, "↵", !open)).on_press(move |s: &mut Carbon, tx: &mut Tx| s.act(at, Action::Paste, tx))).child(ui::vline(k)).child(rest)
}

pub struct Item { pub icon: &'static Icon, pub name: String, pub keys: &'static [&'static str], pub action: Action, /// Starts a group: a hairline goes above it.
    pub first: bool, /// Said at the end of the row, where others have their keys.
    pub hint: String }

/// Formats a clip can be pasted in, with the letter that goes with Ctrl and Shift.
pub const FORMATS: [(&str, &[&str], carbon_engine::paste::PasteTransform); 10] = {
    use carbon_engine::paste::PasteTransform as P;
    [("Plain text", &["Ctrl", "↵"], P::PlainText), ("Markdown", &["Ctrl", "Shift", "M"], P::Markdown), ("JSON", &["Ctrl", "Shift", "J"], P::Json),
     ("UPPERCASE", &["Ctrl", "Shift", "U"], P::Uppercase), ("lowercase", &["Ctrl", "Shift", "L"], P::Lowercase), ("Title Case", &["Ctrl", "Shift", "T"], P::TitleCase),
     ("Base64 encoded", &["Ctrl", "Shift", "E"], P::Base64Encode), ("Base64 decoded", &["Ctrl", "Shift", "B"], P::Base64Decode),
     ("URL encoded", &["Ctrl", "Shift", "R"], P::UrlEncode), ("URL decoded", &["Ctrl", "Shift", "Y"], P::UrlDecode)]
};

/// The rows of the menu's open page, only those that make sense for the selected item.
pub fn items(s: &Carbon, at: At) -> Vec<Item> {
    let p = s.pane(at);
    let row = |icon, name: &str, keys, action| Item { icon, name: name.into(), keys, action, first: false, hint: String::new() };
    let top = |i: Item| Item { first: true, ..i };
    let paste = if s.overlay.target.is_empty() { "Paste".to_owned() } else { format!("Paste to {}", s.overlay.target) };
    if p.tab == Tab::Snippets {
        return vec![row(&i::CLIPBOARD_PASTE, &paste, &["↵"], Action::Paste), row(&i::KEYBOARD, "Paste by typing", &["Ctrl", "Shift", "V"], Action::TypeOut), row(&i::COPY01, "Copy", &["Ctrl", "C"], Action::Copy),
            top(row(&i::PENCIL_EDIT02, "Edit", &["Ctrl", "E"], Action::Edit)), row(&i::LAYERS01, "Duplicate", &[], Action::Duplicate), top(row(&i::DELETE02, "Delete", &["Del"], Action::Delete))].into_iter().filter(|_| s.selected_snip(at).is_some()).chain(undo(s)).collect();
    }
    let many = s.picked(at);
    if many > 0 {
        let all = p.picked.iter().all(|id| s.clips(at).iter().any(|c| c.id == *id && c.favorite));
        return vec![row(&i::STACK, "Add to paste stack", &["↵"], Action::Queue), row(&i::COPY01, "Copy all text", &["Ctrl", "C"], Action::Copy),
            top(row(&i::STAR, if all { "Remove from favorites" } else { "Add to favorites" }, &["Ctrl", "D"], Action::Favorite)), row(&i::FOLDER_ADD, "Add to collection", &["Ctrl", "Shift", "A"], Action::Collect),
            top(row(&i::DELETE02, &format!("Delete {many} clips"), &["Del"], Action::Delete))];
    }
    let Some(c) = s.selected_clip(at) else { return undo(s).into_iter().collect() };
    match p.menu_page { Menu::Formats => other_ways(s, c), Menu::More => more(s, at, c), Menu::Remind => crate::remind::items(s, c), _ => core(s, at, c, paste) }
}
/// Everything the selected clip can do, whichever page of the menu it is on. Shortcuts go by this.
pub fn offered(s: &Carbon, at: At) -> Vec<Item> {
    let mut v = if s.pane(at).tab == Tab::Clips && s.picked(at) == 0 && let Some(c) = s.selected_clip(at) { let mut v = core(s, at, c, String::new()); v.extend(other_ways(s, c)); v.extend(more(s, at, c)); v } else { items(s, at) };
    let mut seen = vec![];
    v.retain(|x| { let new = !seen.contains(&x.action); seen.push(x.action); new });
    v
}
fn row(icon: &'static Icon, name: impl Into<String>, keys: &'static [&'static str], action: Action) -> Item { Item { icon, name: name.into(), keys, action, first: false, hint: String::new() } }
/// What the menu opens with: what is done with clips every day. The rest is one step further, on two pages.
fn core(s: &Carbon, at: At, c: &Clip, paste: String) -> Vec<Item> {
    let top = |i: Item| Item { first: true, ..i };
    let mut v = vec![row(&i::CLIPBOARD_PASTE, paste, &["↵"], Action::Paste)];
    // A page for a single row would only be in the way.
    let mut ways = other_ways(s, c);
    match ways.len() { 0 => {} 1 => { let x = ways.remove(0); v.push(Item { name: format!("Paste {}", x.name.to_lowercase()), first: false, ..x }) } _ => v.push(row(&i::TEXT_FONT, "Paste as", &[], Action::Formats)) }
    v.push(row(&i::STACK, if s.queued.contains(&c.id) { "Remove from paste stack" } else { "Add to paste stack" }, &["Shift", "↵"], Action::Queue));
    v.push(top(row(&i::COPY01, "Copy", &["Ctrl", "C"], Action::Copy)));
    if s.is_due(c) { v.push(row(&i::TICK02, "Reminder done", &[], Action::RemindNone)) }
    if c.kind == Kind::Link && !c.secret { v.push(row(&i::ARROW_UP_RIGHT01, "Open in the browser", &["Ctrl", "O"], Action::OpenLink)) }
    if !c.secret && s.pages.contains_key(&c.id) { v.push(row(&i::ARROW_UP_RIGHT01, "Open the page it came from", if c.kind == Kind::Link { &[] } else { &["Ctrl", "O"] }, Action::OpenPage)) }
    if c.kind == Kind::Image && s.can_read(c) { v.push(row(&i::SCAN_TEXT, if c.ocr.as_ref().is_some_and(|x| !x.trim().is_empty()) { "Text in this image" } else { "Extract text" }, &["Ctrl", "Shift", "T"], Action::ReadText)) }
    if matches!(c.kind, Kind::File | Kind::Image) { v.push(row(&i::FOLDER_OPEN, "Show in folder", &["Ctrl", "Shift", "F"], Action::Reveal)) }
    if c.has_text && !c.secret && c.kind != Kind::File { v.push(row(&i::PENCIL_EDIT02, "Edit text", &["Ctrl", "E"], Action::Edit)) }
    if let Some(n) = s.merged.get(&c.id).filter(|_| !c.secret) { v.push(row(&i::SCISSOR, format!("Split into {n} clips"), &[], Action::Unmerge)) }
    v.push(top(row(if c.favorite { &i::STAR_FILLED } else { &i::STAR }, if c.favorite { "Remove from favorites" } else { "Add to favorites" }, &["Ctrl", "D"], Action::Favorite)));
    v.push(row(&i::FOLDER_ADD, "Add to collection", &["Ctrl", "Shift", "A"], Action::Collect));
    if at == At::Library && matches!(s.lib.view, crate::library::View::Collection(_)) { v.push(row(&i::REMOVE01, "Remove from this collection", &["Ctrl", "Shift", "X"], Action::Uncollect)) }
    let mut rest = more(s, at, c);
    match rest.len() { 0 => {} 1 => v.push(Item { first: false, ..rest.remove(0) }), _ => v.push(row(&i::MORE_HORIZONTAL, "More", &[], Action::More)) }
    v.push(top(row(&i::DELETE02, "Delete", &["Del"], Action::Delete)));
    v.extend(undo(s));
    v
}
/// Deleting can be taken back for a while after its message is gone, and here is where that is seen.
fn undo(s: &Carbon) -> Option<Item> { (!s.undo.is_empty()).then(|| row(&i::UNDO02, "Undo delete", &["Ctrl", "Z"], Action::Undo)) }
/// "Paste as": first what this very clip offers, then the formats any text has.
fn other_ways(s: &Carbon, c: &Clip) -> Vec<Item> {
    let mut v: Vec<Item> = crate::work::rows(s, c).into_iter().map(|(icon, name, action)| row(icon, name, &[], action)).collect();
    if c.has_text {
        v.push(row(&i::KEYBOARD, "By typing", &["Ctrl", "Shift", "V"], Action::TypeOut));
        v.extend(FORMATS.iter().enumerate().map(|(n, (name, keys, _))| Item { first: n == 0, ..row(&i::TEXT, *name, keys, Action::Format(n as u8)) }));
    }
    v
}
/// "More": what is inside and where it is from, then keeping it elsewhere.
fn more(s: &Carbon, at: At, c: &Clip) -> Vec<Item> {
    let mut v = vec![];
    if detected(s, c).is_some() { v.push(row(&i::SPARKLES, if s.inspecting(at) { "Hide what is inside" } else { "Show what is inside" }, &["Ctrl", "I"], Action::Inspect)) }
    if let Some(x) = s.insight(c) { v.push(row(&i::COPY01, x.copy.0, &["Ctrl", "Shift", "I"], Action::CopyFound)) }
    if c.qr.is_some() { v.push(row(&i::COPY01, "Copy QR code contents", &["Ctrl", "Shift", "Q"], Action::CopyQr)) }
    if s.strayed(at) { v.push(row(&i::CLOCK01, "Show in history", &["Ctrl", "Shift", "H"], Action::Jump)) }
    let found = v.len();
    if !c.secret { v.push(row(&i::NOTIFICATION01, if s.reminder(c).is_some() { "Change the reminder" } else { "Remind me" }, &["Ctrl", "T"], Action::Remind)) }
    if !c.secret && (c.has_text || c.ocr.is_some() || c.qr.is_some()) { v.push(row(&i::FLASH, "Save as snippet", &["Ctrl", "Shift", "S"], Action::SaveSnippet)) }
    if !c.secret && c.kind != Kind::File && (c.has_text || c.file.is_some()) { v.push(row(&i::FILE01, "Save as a file", &["Ctrl", "S"], Action::SaveFile)) }
    v.push(row(&i::TAG01, "Rename", &["F2"], Action::Rename));
    if found > 0 { v[found].first = true }
    v
}
/// Back to the menu's first page, on the row that led away from it.
fn step_back(s: &mut Carbon, at: At) {
    let (from, to) = match s.pane(at).menu_page { Menu::Formats => (Action::Formats, Menu::Actions), Menu::More => (Action::More, Menu::Actions), Menu::Remind => (Action::Remind, Menu::More), _ => (Action::Collect, Menu::Actions) };
    s.pane_mut(at).menu_page = to;
    let n = items(s, at).iter().position(|x| x.action == from).unwrap_or(0);
    s.pane_mut(at).menu = Some(n);
}

/// The menu's shell: rows of 28, over the action pill.
fn popup(k: &Theme, list: El, height: f32) -> El {
    ui::popping(el().key("menu").role("menu").pin(None, None, Some(EDGE), Some(ui::OVER)).size(280.0, height).radius(12.0).hit().frame_motion(ui::SLIDE)
        .shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
        .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0))).child(list), (1.0, 1.0))
}
pub const MENU_ROW: f32 = 28.0;
/// Title of a menu page; pressing it goes back.
fn back(k: &Theme, at: At, name: &'static str) -> El {
    hrow().key("menu-back").role("button").label("Back").h(MENU_ROW).pl(5.0).pr(10.0).gap(7.0).radius(8.0).hover_fill(k.fill).child(ic(&i::ARROW_LEFT01, 14.0, k.text_2)).child(t(name, LABEL, k.text_2))
        .on_press(move |s: &mut Carbon| step_back(s, at))
}
fn collections(s: &Carbon, k: &Theme, at: At, sel: usize) -> El {
    let line = |n: usize, icon: El, name: String, end: El| hrow().key(format!("menu-{n}")).role("menuitem").h(MENU_ROW).pl(8.0).pr(9.0).gap(9.0).radius(7.0)
        .child(ui::mark(n == sel, "menu-mark", k))
        .child(icon).child(t(name, BODY, k.text).truncate().grow(1.0).shrink().min_w(0.0)).child(end)
        .on_hover_change(move |s: &mut Carbon, over, _| if over { s.pane_mut(at).menu = Some(n) })
        .on_press(move |s: &mut Carbon, tx: &mut Tx| s.collect_into(at, n, tx));
    let count = s.collections.len();
    let rows = s.collections.iter().enumerate().fold(col().key("menu-rows").w_full(), |e, (n, c)| {
        e.child(line(n, ic(if c.is_locked { &i::SQUARE_LOCK01 } else { &i::FOLDER01 }, fit(MENU_ROW, 14.0), crate::library::tint(k, c)), c.name.clone(), t(c.item_count.to_string(), sans(12.0, 400.0, 20.0), k.text_3)))
    });
    let shown = (count as f32 * MENU_ROW).min(MENU_ROW * 7.0);
    let mut list = col().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).padding(6.0).child(back(k, at, "Add to collection"));
    if count > 0 { list = list.child(ui::scrolls(k, col().key("menu-scroll").w_full().h(shown), rows)).child(el().h(1.0).my(5.0).mx(8.0).fill(k.line)) }
    popup(k, list.child(line(count, ic(&i::PLUS_SIGN, fit(MENU_ROW, 13.0), k.text_2), "New collection".into(), el())), shown + MENU_ROW * 2.0 + 12.0 + if count > 0 { 11.0 } else { 0.0 })
}

pub fn menu(s: &Carbon, k: &Theme, at: At, sel: usize) -> El {
    let page = s.pane(at).menu_page;
    if carbon_engine::paths::quiet() {
        // What is on offer, for tests to go through it.
        let rows: Vec<_> = if page == Menu::Collections { s.collections.iter().map(|c| (c.name.clone(), "Into".to_owned())).chain([("New collection".into(), "New".into())]).collect() } else { items(s, at).iter().map(|x| (x.name.clone(), format!("{:?}", x.action))).collect() };
        let id = if s.pane(at).tab == Tab::Clips { s.selected_clip(at).map(|c| c.id.clone()) } else { s.selected_snip(at).map(|x| x.id.clone()) };
        std::fs::write(carbon_engine::paths::data().join("menu.json"), serde_json::json!({"page": format!("{page:?}"), "sel": sel, "id": id, "rows": rows}).to_string()).ok();
    }
    if page == Menu::Collections { return collections(s, k, at, sel) }
    let mut list = col().w_full();
    let mut height = 12.0;
    // Ten formats with one icon each would be ten copies of it, so that page is text only.
    let formats = page == Menu::Formats;
    let tall = MENU_ROW;
    if formats { list = list.child(back(k, at, "Paste as")); height += MENU_ROW }
    if page == Menu::More { list = list.child(back(k, at, "More")); height += MENU_ROW }
    if page == Menu::Remind { list = list.child(back(k, at, "Remind me")); height += MENU_ROW }
    for (n, x) in items(s, at).into_iter().enumerate() {
        if x.first { list = list.child(el().h(1.0).my(5.0).mx(8.0).fill(k.line)); height += 11.0 }
        let (on, bad, action) = (n == sel, x.action == Action::Delete, x.action);
        let row = hrow().key(format!("menu-{n}")).role("menuitem").h(tall).pl(8.0).pr(6.4).gap(9.0).radius(7.0);
        let row = row.child(ui::mark(on, "menu-mark", k));
        let row = if formats { row.pl(26.0) } else { row.child(ic(x.icon, fit(MENU_ROW, 14.0), if bad { k.danger } else { k.text_2 })) };
        list = list.child(row.child(t(x.name, BODY, if bad { k.danger } else { k.text }).grow(1.0))
            .child(if !x.hint.is_empty() { t(x.hint, ui::LABEL, k.text_3).pr(2.0) } else if matches!(action, Action::Formats | Action::More | Action::Remind) && page != Menu::Remind && x.keys.is_empty() { ic(&i::ARROW_RIGHT01, fit(MENU_ROW, 12.0), k.text_3) } else { ui::keys(k, x.keys, on && x.keys == ["↵"]) })
            .on_hover_change(move |s: &mut Carbon, over, _| if over { s.pane_mut(at).menu = Some(n) })
            .on_press(move |s: &mut Carbon, tx: &mut Tx| s.choose(at, action, tx)));
        height += tall;
    }
    // The keys take it along when there is more than fits.
    let most = if at == At::Overlay { 412.0 } else { 520.0 };
    popup(k, ui::scrolls(k, col().key(format!("menu-scroll-{page:?}")).pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)), list), height.min(most))
}

// ---- Paste stack ----

const DECK: f32 = 46.0;
/// How many cards show behind the top one, and how far each stands out.
fn behind(s: &Carbon) -> usize { s.queued.len().saturating_sub(1).min(2) }
const PEEK: f32 = 5.0;
/// The room the paste stack's bar takes over a list.
pub fn stack_room(s: &Carbon) -> f32 { if s.queued.is_empty() { 0.0 } else { DECK + behind(s) as f32 * PEEK + 9.0 } }
/// While clips wait to be pasted: a small stack of cards over the list. The clip that pastes next is on
/// top, and pressing it lays them all out, in order.
pub fn stack_bar(s: &Carbon, k: &Theme, at: At) -> El {
    let next = s.stack.first();
    let count = s.queued.len();
    let card = hrow().key("stack-bar").role("button").label("Paste stack").help("Change the order").pin(Some(0.0), Some(0.0), Some(0.0), None).h(DECK).pl(10.0).pr(12.0).gap(10.0).radius(11.0).fill(k.fill).hover_fill(k.select).press_on_down()
        .child(match next { Some(c) => thumb(&s.pics, k, c, fit(DECK, 26.0)), None => ui::icon_slot(k, &i::STACK, fit(DECK, 26.0)) })
        .child(col().grow(1.0).shrink().min_w(0.0).child(t(next.map_or("Paste stack".to_owned(), |c| c.title.clone()), sans(13.0, 450.0, 18.0), k.text).truncate())
            .child(t(if count == 1 { "Pastes next".to_owned() } else { format!("Pastes next, then {} more", count - 1) }, sans(12.0, 400.0, 16.0), k.text_2).truncate()))
        .child(ic(&i::STACK, fit(DECK, 15.0), k.accent)).child(ic(&i::ARROW_DOWN01_BOLD, fit(DECK, 10.0), k.text_3))
        .on_press(move |s: &mut Carbon| { let p = s.pane_mut(at); (p.stack, p.menu, p.picker) = (!p.stack, None, None) });
    // Only the lower rim of the cards behind is drawn, as the top one lets things show through.
    let e = (0..behind(s)).fold(el().h(DECK + behind(s) as f32 * PEEK), |e, n| {
        let inset = 10.0 * (n + 1) as f32;
        e.child(el().pin(Some(inset), Some(DECK + n as f32 * PEEK), Some(inset), None).h(PEEK).clip_rounded(0.0)
            .child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(24.0).radius(9.0).fill(k.fill.alpha(k.fill.a * (0.8 - n as f32 * 0.3))).border(1.0, k.edge.alpha(k.edge.a * (1.0 - n as f32 * 0.35)))))
    });
    e.child(ui::edged(k, card, false))
}
const STACK_ROW: f32 = 40.0;
/// Where a lifted row would land.
fn lands(from: usize, dy: f32, count: usize) -> usize { (from as f32 + (dy / STACK_ROW).round()).clamp(0.0, count.saturating_sub(1) as f32) as usize }
/// The clips that paste next, in order. A row can be dragged to another place, or moved with its arrows.
/// The caller pins it over the bar, which is `w` wide.
pub fn stack(s: &Carbon, k: &Theme, at: At, w: f32) -> El {
    type Do = fn(usize);
    let small = |id: String, icon, name: &'static str, on: bool, n: usize, go: Do| {
        let e = hrow().key(id).role("button").label(name).help(name).size(24.0, 24.0).radius(6.0).justify_center().child(ic(icon, 13.0, if on { k.text_2 } else { k.text_3.alpha(0.4) }));
        if on { e.hover_fill(k.select).on_press(move |s: &mut Carbon| { go(n); s.reload(); if s.queued.is_empty() { s.shut(At::Overlay); s.shut(At::Library) } }) } else { e }
    };
    let count = s.stack.len();
    let over = s.pane(at).stack_over;
    let lifted = s.lifted.map(|(from, dy)| (from, dy, lands(from, dy, count)));
    let rows = s.stack.iter().enumerate().fold(col().key("stack-rows").w_full(), |e, (n, c)| {
        // Rows between the lifted one and where it would land make room for it.
        let (held, dy, place) = match lifted {
            Some((from, dy, to)) if from == n => (true, dy.clamp(-(n as f32) * STACK_ROW, (count - 1 - n) as f32 * STACK_ROW), to),
            Some((from, _, to)) if from < n && n <= to => (false, -STACK_ROW, n - 1),
            Some((from, _, to)) if to <= n && n < from => (false, STACK_ROW, n + 1),
            _ => (false, 0.0, n),
        };
        let hot = held || (over == Some(n) && lifted.is_none());
        let row = hrow().key(format!("stack-{}", c.id)).role("listitem").w_full().h(STACK_ROW).pl(8.0).pr(6.0).gap(10.0).radius(9.0).cursor(rune::Cursor::Grab).frame_motion(ui::SLIDE).offset(0.0, dy)
            // One after another, as the list unfolds.
            .transition(rune::Transition::offset(0.0, -14.0).combined(rune::Transition::opacity())).transition_motion(ui::SPRING, rune::Anim::INSTANT).transition_opacity_motion(rune::Curve::tween(0.14, rune::Easing::EASE_OUT), rune::Anim::INSTANT).enter_delay(0.02 * n.min(9) as f32);
        let row = if held { row.raise().fill(k.menu.alpha(1.0)).border(1.0, k.edge).box_shadow(ui::drop(8.0, 18.0, -6.0, k.shadow)).offset_motion(rune::Anim::INSTANT) } else { row.fill(if hot { k.fill } else { Color::TRANSPARENT }).offset_motion(ui::SLIDE) };
        let row = row.child(turn(k, place)).child(thumb(&s.pics, k, c, fit(STACK_ROW, 24.0))).child(t(c.title.clone(), BODY, k.text).truncate().grow(1.0).shrink().min_w(0.0))
            .on_hover_change(move |s: &mut Carbon, on, _| { let p = s.pane_mut(at); if on { p.stack_over = Some(n) } else if p.stack_over == Some(n) { p.stack_over = None } })
            .drag_threshold(4.0).on_drag(move |s: &mut Carbon, d, _| {
                if d.phase != rune::Phase::Up { if count > 1 { s.lifted = Some((n, d.dy)) } return }
                let Some((from, dy)) = s.lifted.take() else { return };
                let to = lands(from, dy, count);
                if d.escaped || to == from { return }
                carbon_engine::queue::shift(from, to);
                // The rows change places now; the engine's own answer comes a moment later.
                if from < s.stack.len() && to < s.stack.len() { let c = s.stack.remove(from); s.stack.insert(to, c); s.pane_mut(at).stack_over = Some(to) }
                s.reload();
            });
        // At rest a row shows that it can be taken hold of; under the pointer, what else can be done with it.
        e.child(if !hot || held { row.child(hrow().size(24.0, 24.0).justify_center().child(ic(&i::DRAG_DROP_VERTICAL, fit(24.0, 14.0), k.text_3))) } else {
            row.child(hrow().gap(0.0)
                .child(small(format!("up-{n}"), &i::ARROW_UP01_BOLD, "Move up", n > 0, n, |n| carbon_engine::queue::shift(n, n - 1)))
                .child(small(format!("down-{n}"), &i::ARROW_DOWN01_BOLD, "Move down", n + 1 < count, n, |n| carbon_engine::queue::shift(n, n + 1)))
                .child(small(format!("out-{n}"), &i::CANCEL01, "Remove", true, n, |n| if let Some(id) = carbon_engine::queue::list().get(n) { carbon_engine::queue::remove(id) })))
        })
    });
    let word = |id: &'static str, name: &'static str, go: Do| hrow().key(id).role("button").label(name).h(24.0).px(8.0).radius(7.0).hover_fill(k.fill).child(t(name, LABEL, k.text_2)).on_press(move |s: &mut Carbon| { go(0); s.reload(); if s.queued.is_empty() { s.pane_mut(at).stack = false } });
    let shown = (count as f32 * STACK_ROW).min(STACK_ROW * if at == At::Overlay { 6.5 } else { 10.5 });
    let paste = ui::keys(k, &["Ctrl", "V"], false);
    ui::unfolding(el().key("stack").role("dialog").label("Paste stack").size(w.max(348.0), shown + 85.0).radius(14.0).hit().shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
        .child(ui::surface(k, 14.0, k.sheet, Behind::App(32.0)))
        .child(col().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).padding(6.0)
            .child(hrow().h(32.0).mb(2.0).pl(10.0).pr(2.0).gap(8.0).child(ic(&i::STACK, fit(32.0, 14.0), k.accent)).child(t("Paste stack", BODY_S, k.text)).child(el().grow(1.0)).maybe((count > 1).then_some(()), |e, _| e.child(word("stack-flip", "Reverse", |_| carbon_engine::queue::reverse()))).child(word("stack-clear", "Clear", |_| carbon_engine::queue::clear())))
            .child(ui::scrolls(k, col().key("stack-scroll").w_full().h(shown), rows))
            .child(el().h(1.0).mt(6.0).mx(8.0).fill(k.line)).child(hrow().h(32.0).pl(10.0).gap(7.0).child(paste).child(t("in any app pastes the next one", sans(12.0, 400.0, 20.0), k.text_2)))))
}

// ---- Secrets ----

/// A secret stays masked until asked for: the eye in the corner shows and hides it.
pub fn secret(s: &Carbon, k: &Theme, at: At, c: &Clip) -> El {
    let open = s.revealed.as_ref().filter(|(id, _)| *id == c.id).map(|x| x.1.clone());
    let seen = open.is_some();
    t(open.unwrap_or_else(|| c.body.clone()), mono(12.0, 20.0), k.text).key(format!("secret-{at:?}")).w_full().wrap().pt(4.0).pr(40.0).selectable(seen)
}
fn eye(s: &Carbon, k: &Theme, at: At, c: &Clip) -> El {
    let open = s.revealed.as_ref().is_some_and(|(id, _)| *id == c.id);
    let word = if open { "Hide" } else { "Reveal" };
    hrow().key("reveal").role("button").label(word).help(word).pin(None, Some(0.0), Some(0.0), None).size(28.0, 28.0).radius(8.0).justify_center().lifted(k)
        .child(ic(if open { &i::VIEW_OFF } else { &i::EYE }, fit(28.0, 14.0), k.text)).on_press(move |s: &mut Carbon| s.reveal(at))
}

/// Keys that reach the window because no field has them, after a click or a drag: they act as if the
/// search field had them, and typing goes into it.
pub fn stray_key(s: &mut Carbon, at: At, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.consent { if e.key == Key::Escape { s.consent = false } else if e.key == Key::Enter { s.agree(tx) } return true }
    if s.sheet_in(at).is_some() {
        return crate::sheets::stray_key(s, e, tx);
    }
    if at == At::Library && s.gated().is_some() {
        match &e.key {
            Key::Escape => s.gate_back(tx),
            Key::Enter => s.gate_go(tx),
            // Typing goes to the passcode wherever the last press was.
            Key::Text(x) if !(e.mods.ctrl || e.mods.cmd || e.mods.logo) && !matches!(s.lib.gate, crate::library::Gate::Code(_)) => { s.lib.wrong = false; s.lib.pin.insert(x); tx.focus("pin", false) }
            _ => return false,
        }
        return true;
    }
    if s.pane(at).writing { return e.key == Key::Escape && writing_key(s, at, e, tx) }
    if !key(s, at, e, tx) {
        let Key::Text(x) = &e.key else { return false };
        if e.mods.ctrl || e.mods.cmd || e.mods.logo { return false }
        let p = s.pane_mut(at);
        p.query.insert(x);
        p.sel = 0;
    }
    if s.sheet_in(at).is_none() && !s.pane(at).writing { tx.focus("query", false) }
    true
}
/// Every key of the overlay. Returns true when it was used, so typing falls through.
pub fn key(s: &mut Carbon, at: At, e: &KeyEvent, tx: &mut Tx) -> bool {
    // A shortcut that was changed acts as the one it was; the old keys then do nothing.
    match crate::prefs::translate(s, e) { Some(e) => own_key(s, at, &e, tx), None => true }
}
fn own_key(s: &mut Carbon, at: At, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.consent { return stray_key(s, at, e, tx) }
    // A collection's menu is open: Escape closes only that, and Enter doesn't paste behind it.
    if at == At::Library && s.lib.col_menu.take().is_some() && matches!(e.key, Key::Escape | Key::Enter) { return true }
    let (cmd, shift) = (e.mods.cmd || e.mods.ctrl, e.mods.shift);
    let empty = s.pane(at).query.text.is_empty();
    let over = at == At::Overlay;
    if let Some(sel) = s.pane(at).picker {
        let all = s.choices(at);
        match e.key {
            Key::Down | Key::Up => { let to = (sel + if e.key == Key::Down { 1 } else { all.len() - 1 }) % all.len(); s.pane_mut(at).picker = Some(to); tx.scroll_into_view(format!("pick-{to}")) }
            Key::Enter => if let Some(c) = all.into_iter().nth(sel) { s.pick(at, c.1) },
            Key::Escape => s.pane_mut(at).picker = None,
            _ => return false,
        }
        return true;
    }
    let letter = match &e.key { Key::Command(c) => Some(c.to_ascii_lowercase()), Key::Text(x) if cmd => x.chars().next().map(|c| c.to_ascii_lowercase()), _ => None };
    if let Some(sel) = s.pane(at).menu {
        let page = s.pane(at).menu_page;
        let list = items(s, at);
        let rows = if page == Menu::Collections { s.collections.len() + 1 } else { list.len().max(1) };
        match e.key {
            Key::Down | Key::Up => { let to = (sel + if e.key == Key::Down { 1 } else { rows - 1 }) % rows; s.pane_mut(at).menu = Some(to); tx.scroll_into_view(format!("menu-{to}")); return true }
            Key::Enter if page == Menu::Collections => { s.collect_into(at, sel, tx); return true }
            Key::Enter if !(cmd || shift) => { if let Some(x) = list.get(sel) { s.choose(at, x.action, tx) } return true }
            Key::Right if list.get(sel).is_some_and(|x| matches!(x.action, Action::Formats | Action::More | Action::Collect | Action::Remind)) => { let a = list[sel].action; s.choose(at, a, tx); return true }
            Key::Escape | Key::Left if page != Menu::Actions => { step_back(s, at); return true }
            Key::Escape => { s.pane_mut(at).menu = None; return true }
            _ if letter == Some('k') => { s.pane_mut(at).menu = None; return true }
            // Any shortcut on show works while the menu is open.
            _ if cmd || matches!(e.key, Key::Enter | Key::Delete | Key::Function(2)) => { let p = s.pane_mut(at); (p.menu, p.menu_page) = (None, Menu::Actions) }
            _ => return false,
        }
    }
    let many = s.picked(at) > 0;
    let clips = s.pane(at).tab == Tab::Clips;
    if cmd && shift && clips && let Some(c) = letter {
        let image = s.selected_clip(at).is_some_and(|c| c.kind == Kind::Image);
        let has = |s: &Carbon, a: Action| offered(s, at).iter().any(|x| x.action == a);
        let format = match c { 'm' => 1, 'j' => 2, 'u' => 3, 'l' => 4, 't' if !image => 5, 'e' => 6, 'b' => 7, 'r' => 8, 'y' => 9, _ => 0 };
        let action = match c { 't' if image => Action::ReadText, 'q' => Action::CopyQr, 'i' => Action::CopyFound, 'x' => Action::Uncollect, 'f' => Action::Reveal, 'a' => Action::Collect, 's' => Action::SaveSnippet, 'h' => Action::Jump, 'v' => Action::TypeOut, _ if format > 0 => Action::Format(format), _ => return false };
        if has(s, if format > 0 { Action::Formats } else { action }) || (many && action == Action::Collect) { s.choose(at, action, tx) }
        return true;
    }
    match (&e.key, letter) {
        (Key::Escape, _) if s.pane(at).help_held => { let p = s.pane_mut(at); (p.help, p.help_held) = (false, false) }
        (Key::Escape, _) if s.inspecting(at) => s.inspect = None,
        // With words in the field, taking back typing comes first, unless the message on show is about a delete.
        (_, Some('z')) if !shift && !s.undo.is_empty() && (empty || s.note_undo) => s.undo_delete(at, tx),
        (_, Some('v')) if shift => s.act(at, Action::TypeOut, tx),
        (_, Some('s')) if clips && !many => if offered(s, at).iter().any(|x| x.action == Action::SaveFile) { s.act(at, Action::SaveFile, tx) },
        (Key::Function(2), _) if clips && !many => s.act(at, Action::Rename, tx),
        (_, Some('t')) if clips && !many => if offered(s, at).iter().any(|x| x.action == Action::Remind) { s.act(at, Action::Remind, tx) },
        (Key::Escape, _) if s.pane(at).stack => s.pane_mut(at).stack = false,
        (Key::Escape, _) if s.pane(at).confirm => s.pane_mut(at).confirm = false,
        (Key::Escape, _) if !over && s.lib.zoom.is_some() => s.lib.zoom = None,
        (Key::Escape, _) if many => s.unpick(at),
        (Key::Enter, _) if many => { let a = if s.pane(at).confirm { Action::Delete } else { Action::Queue }; s.act(at, a, tx) }
        (Key::Enter, _) => s.act(at, if shift { Action::Queue } else if cmd { Action::PlainText } else { Action::Paste }, tx),
        (Key::Escape, _) if !empty => s.search(at, ""),
        (Key::Escape, _) if s.pane(at).only.is_some() => s.drop_only(at),
        (Key::Escape, _) => s.put_away(at, tx),
        (Key::Backspace, _) if empty && s.pane(at).only.is_some() => s.drop_only(at),
        (Key::Right | Key::Left | Key::Up | Key::Down, _) if s.lib.zoom.is_some() && !over && !cmd => { let d = 120.0; match e.key { Key::Right => s.pan(d, 0.0), Key::Left => s.pan(-d, 0.0), Key::Up => s.pan(0.0, -d), _ => s.pan(0.0, d) } }
        (Key::Down, _) => s.step(at, 1, tx),
        (Key::Up, _) => s.step(at, -1, tx),
        (Key::Right, _) if empty && over && s.show_snippets => s.show_tab(at, Tab::Snippets),
        (Key::Left, _) if empty && over => s.show_tab(at, Tab::Clips),
        (Key::Tab, _) if over && s.show_snippets => s.show_tab(at, if clips { Tab::Snippets } else { Tab::Clips }),
        (Key::Delete, _) if empty => s.act(at, Action::Delete, tx),
        (_, Some('k')) => { s.inspect = None; let p = s.pane_mut(at); (p.menu, p.menu_page, p.stack, p.picker, p.help, p.help_held) = (Some(0), Menu::Actions, false, None, false, false) }
        (_, Some('a')) if empty && !over && clips => s.pick_all(at),
        // Letters selected in the preview are what Ctrl+C is about.
        (_, Some('c')) if tx.text_selection().is_some_and(|x| !x.text.is_empty()) => { let x = tx.text_selection().map(|x| x.text.clone()).unwrap_or_default(); s.copy(&x, tx) }
        (_, Some('c')) if s.pane(at).query.selected().is_empty() => s.act(at, Action::Copy, tx),
        (_, Some('d')) if clips => s.act(at, Action::Favorite, tx),
        (_, Some('e')) => s.act(at, Action::Edit, tx),
        (_, Some('b')) if !over => s.flip_side(),
        (_, Some('r')) if !over && s.selected_clip(at).is_some_and(|c| c.kind == Kind::Image) => s.flip_zoom(),
        (_, Some(c @ ('=' | '+' | '-' | '_' | '0'))) if !over && s.selected_clip(at).is_some_and(|c| c.kind == Kind::Image) => match c { '0' => s.lib.zoom = None, '-' | '_' => s.zoom_step(false), _ => s.zoom_step(true) },
        (_, Some('r')) if clips => { let p = s.pane_mut(at); p.raw = !p.raw }
        (_, Some(',')) => s.open_settings(tx),
        (_, Some('i')) if clips => if s.selected_clip(at).is_some_and(|c| detected(s, c).is_some()) { s.act(at, Action::Inspect, tx) },
        (_, Some('o')) if clips => if s.selected_clip(at).is_some_and(|c| c.kind == Kind::Link) { s.act(at, Action::OpenLink, tx) } else { s.act(at, Action::OpenPage, tx) },
        (_, Some('n')) => { let snip = !clips; s.open(at, if snip { Sheet::new_snippet() } else { Sheet::new_collection() }); tx.focus(if snip { "snippet-name" } else { "collection-name" }, false) }
        (_, Some(d @ '1'..='9')) => { let n = d as usize - '1' as usize; if n < s.count(at) { s.select(at, n); s.act(at, Action::Paste, tx) } }
        // Typing goes to the field; the best match is the first one again.
        _ => { if matches!(e.key, Key::Text(_) | Key::Backspace) { s.pane_mut(at).sel = 0 } return false }
    }
    true
}

/// What a search understands, under the "?" beside the field: what to type, and what that finds.
pub fn syntax(s: &Carbon, k: &Theme, at: At) -> El {
    let p = s.pane(at);
    let list = if p.tab == Tab::Clips { crate::query::HELP } else { crate::query::HELP_SNIPPETS };
    let rows = list.iter().fold(col().w_full(), |e, (typed, means)| e.child(hrow().h(24.0).w_full().gap(12.0)
        .child(t(*typed, mono(12.0, 20.0), k.text).w(116.0)).child(t(*means, sans(12.0, 400.0, 20.0), k.text_2).truncate().grow(1.0).min_w(0.0))));
    let right = if at == At::Overlay { EDGE } else { 112.0 };
    let e = ui::popping(el().key("syntax").role("tooltip").label("Search syntax").pin(None, Some(TOP - 6.0), Some(right), None).size(316.0, 28.0 + 14.0 + 10.0 + list.len() as f32 * 24.0).radius(12.0)
        .shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
        .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0)))
        .child(col().pin(Some(14.0), Some(10.0), Some(14.0), None).child(hrow().h(28.0).pb(4.0).child(t("Search syntax", BODY_S, k.text))).child(rows)), (1.0, 0.0));
    // Only pointed at, it never comes between the pointer and what is under it.
    if p.help_held { e.hit() } else { e.inert() }
}

/// The filter's list: 224 wide under the filter button.
pub fn picker(s: &Carbon, k: &Theme, at: At, sel: usize) -> El {
    let p = s.pane(at);
    let all = s.choices(at);
    let height = (all.len() as f32 * MENU_ROW).min(MENU_ROW * 11.0);
    let on = |pick: &Pick| match pick { Pick::All => p.filter.is_none() && p.only.is_none() && !p.starred, Pick::Starred => p.starred, Pick::Kind(x) => p.filter == Some(*x), Pick::Only(x) => p.only.as_ref() == Some(x) };
    let rows = all.iter().enumerate().fold(col().key("picker-rows").w_full(), |e, (n, (name, pick))| {
        let art = match pick {
            Pick::All => ic(&i::LAYERS01, fit(MENU_ROW, 14.0), k.text_2),
            Pick::Starred => ic(&i::STAR, fit(MENU_ROW, 14.0), k.text_2),
            Pick::Kind(x) => ic(x.icon(), fit(MENU_ROW, 14.0), k.text_2),
            Pick::Only(x) if p.tab == Tab::Clips => s.pics.app(x, fit(MENU_ROW, 14.0), k),
            Pick::Only(_) => ic(&i::TAG01, fit(MENU_ROW, 14.0), k.text_2),
        };
        let choice = pick.clone();
        e.child(hrow().key(format!("pick-{n}")).role("option").h(MENU_ROW).pl(8.0).pr(9.0).gap(9.0).radius(7.0).child(ui::mark(n == sel, "pick-mark", k))
            .child(art).child(t(name.clone(), BODY, k.text).truncate().grow(1.0).shrink().min_w(0.0))
            .maybe(on(pick).then_some(()), |e, _| e.child(ic(&i::TICK02, fit(MENU_ROW, 12.0), k.text)))
            .on_hover_change(move |s: &mut Carbon, over, _| if over { s.pane_mut(at).picker = Some(n) })
            .on_press(move |s: &mut Carbon| s.pick(at, choice.clone())))
    });
    let right = if at == At::Overlay { EDGE } else { 112.0 };
    ui::popping(el().key("picker").role("listbox").pin(None, Some(TOP - 6.0), Some(right), None).size(204.0, height + 12.0).radius(12.0).hit()
        .shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
        .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0)))
        .child(ui::scrolls(k, col().key("picker-scroll").pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)), rows)), (1.0, 0.0))
}
