//! The snippet editor and the new collection sheet: one component each, used by the overlay and the library.
use crate::ui::Lifted;
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use carbon_engine::template;
use crate::overlay::{PILL_S, PILL_T};
use crate::theme::Theme;
use crate::ui::{self, Behind, BODY, EDGE, FOOT, LABEL, hrow, ic, mono, sans, t};
use rune::{Color, El, Icon, Key, KeyEvent, Span, TextEdit, Tx, col, el, icon, text, text_input};

// ---- Snippet editor ----

/// A small list open in the editor.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Pop { #[default] None, Icons, Tags }

pub struct SnippetDraft {
    pub id: Option<String>,
    pub icon: &'static Icon,
    pub icon_name: Option<String>,
    pub name: TextEdit,
    pub keyword: TextEdit,
    pub body: TextEdit,
    pub tags: Vec<String>,
    pub pop: Pop,
    pub new_tag: TextEdit,
    /// Whether the placeholder list shows every form.
    pub all: bool,
    pub from: Option<String>,
    pub menu: Option<usize>,
}
fn edit(s: &str) -> TextEdit { let mut e = TextEdit::new(s); e.set_caret(s.len()); e }

impl Default for SnippetDraft {
    fn default() -> Self {
        let mut d = SnippetDraft { id: None, icon: &i::FLASH, icon_name: None, name: edit(""), keyword: edit(""), body: edit(""), tags: vec![], pop: Pop::None, new_tag: edit(""), all: false, from: None, menu: None };
        d.name.focused = true;
        d
    }
}
impl SnippetDraft {
    pub fn edit(x: &crate::model::Snip) -> Self {
        SnippetDraft { id: Some(x.id.clone()), icon: x.icon, icon_name: x.icon_name.clone(), name: edit(&x.name), keyword: edit(&x.keyword), body: edit(&x.body), tags: x.tags.clone(), ..Default::default() }
    }
    pub fn from_clip(title: &str, body: &str, app: &str) -> Self {
        let mut d = SnippetDraft { name: edit(title), keyword: edit(&keyword_for(title)), body: edit(body), from: Some(app.into()), ..Default::default() };
        d.name.focused = false;
        d.keyword.focused = true;
        d
    }
}
fn live(body: &str) -> Vec<std::ops::Range<usize>> {
    template::tokens(body).into_iter().filter(|(r, token)| *token && r.len() > 2 && template::known(&body[r.clone()])).map(|(r, _)| r).collect()
}
/// `/overlay-first-th` for "Overlay first, then the library".
pub fn keyword_for(title: &str) -> String {
    let words: String = title.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let slug: String = words.split_whitespace().collect::<Vec<_>>().join("-").chars().take(16).collect();
    format!("/{}", slug.trim_end_matches('-'))
}

type Row = (&'static str, &'static str);
/// Escape and the like when no field of the sheet has the keyboard.
pub fn stray_key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    match &s.sheet {
        Sheet::Snippet(_) => editor_key(s, e, tx),
        Sheet::Read(_) => crate::reader::key(s, e, tx),
        Sheet::Rename(_) => crate::features::rename_key(s, e, tx),
        Sheet::Remind(_) => crate::remind::key(s, e, tx),
        Sheet::Table(_) => crate::grid::key(s, e, tx),
        Sheet::Collection(_) => match e.key { Key::Escape => { s.close_sheet(tx); true } Key::Enter => { s.save_collection(tx); true } _ => false },
        Sheet::None => false,
    }
}
const MENU: [(&str, &[Row]); 3] = [
    ("Text", &[("clipboard", "Latest clip"), ("selection", "Selected text"), ("cursor", "Where typing resumes")]),
    ("Date", &[("date", ""), ("time", ""), ("day", "")]),
    ("More", &[("argument", "Asks each time"), ("snippet", "Another snippet")]),
];
/// The other forms placeholders have. A hint left empty shows what the placeholder gives now.
const MORE: [Row; 16] = [
    ("clipboard offset=1", "The clip before the latest"), ("clipboard | trim", "Without outer spaces"), ("clipboard | uppercase", "In capitals"), ("clipboard | lowercase", "In small letters"),
    ("clipboard | percent-encode", "Ready for a link"), ("clipboard | json-stringify", "Ready for code"),
    ("date +3d", ""), ("date -1w", ""), ("date +1M", ""), ("date format=\"yyyy-MM-dd\"", ""), ("time format=\"HH:mm\"", ""), ("datetime", ""),
    ("argument name=\"City\" default=\"Paris\"", "With a default"), ("argument name=\"Tone\" options=\"Warm, Plain\"", "A choice"), ("snippet:Name", "Another snippet"), ("uuid", "A new ID"),
];
/// The open page's rows. The first page ends with a way to the second.
fn menu_items(all: bool) -> Vec<Row> { if all { MORE.to_vec() } else { MENU.iter().flat_map(|(_, rows)| rows.iter().copied()).chain([("", "")]).collect() } }
fn insert_text(token: &str) -> String {
    match token { "argument" => "{argument: Name}".into(), "snippet" => "{snippet:Name}".into(), x => format!("{{{x}}}") }
}

fn draft(s: &mut Carbon) -> &mut SnippetDraft {
    match &mut s.sheet { Sheet::Snippet(d) => d, other => { *other = Sheet::new_snippet(); let Sheet::Snippet(d) = other else { unreachable!() }; d } }
}

/// The width of the editor's panel, and of what is left to write on.
const SIDE: f32 = 264.0;
const PAGE: f32 = crate::overlay::W - 2.0 - SIDE - 8.0;
/// The inside of the editor, 748 by 473. Left a page to write on, a title and the text; right, on a panel like the
/// sidebar's, what belongs to the snippet and what it pastes. Until there is any text, that is what can be put in it.
pub fn snippet_editor(s: &Carbon, k: &Theme) -> El {
    let Sheet::Snippet(d) = &s.sheet else { return el() };
    let key = |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| editor_key(s, e, tx);
    let head = hrow().pin(Some(0.0), Some(16.0), None, None).w(PAGE).h(34.0).pl(18.0).pr(20.0).gap(12.0)
        .child(hrow().key("icon").role("button").label("Choose icon").help("Icon").size(34.0, 34.0).radius(9.0).justify_center().lifted(k).child(ic(d.icon, ui::fit(34.0, 17.0), k.text))
            .on_press(|s: &mut Carbon| { let d = draft(s); (d.pop, d.menu) = (if d.pop == Pop::Icons { Pop::None } else { Pop::Icons }, None) }))
        .child(ui::halo(text_input(&d.name, sans(17.0, 600.0, 24.0)).key("snippet-name").label("Name").single_line().grow(1.0).min_w(0.0).color(k.text).placeholder("New snippet", k.text_3)
            .caret(k.accent, k.accent_wash).on_edit(|s: &mut Carbon| &mut draft(s).name).on_input_key(key)));

    let label = |s| hrow().h(24.0).child(t(s, LABEL, k.text_3));
    let chips = live(&d.body.text);
    let tall = crate::overlay::H - 2.0 - 62.0 - FOOT;
    let field = ui::halo(text_input(&d.body, sans(14.0, 400.0, 24.0)).key("snippet-body").label("Text").w_full().min_h(tall - 16.0).color(k.text)
        .placeholder("Write what it pastes", k.text_3).caret(k.accent, k.accent_wash)
        // Rune ignores padded boxes in a field. Clear braces keep their width, so they are the chip's padding.
        .spans(chips.iter().flat_map(|r| [
            Span::new(r.start, r.start + 1).color(Color::TRANSPARENT).bg(k.select, 0.0),
            Span::new(r.start + 1, r.end - 1).color(k.text).bg(k.select, 0.0),
            Span::new(r.end - 1, r.end).color(Color::TRANSPARENT).bg(k.select, 0.0),
        ]).collect::<Vec<_>>())
        .on_edit(|s: &mut Carbon| &mut draft(s).body).on_input_key(key));
    let left = ui::scrolls(k, col().key("body-scroll").pin(Some(0.0), Some(62.0), None, None).size(PAGE, tall), el().w_full().pl(20.0).pr(20.0).py(4.0).child(field));

    let args = std::collections::HashMap::new();
    let find = |name: &str| s.snips.iter().find(|x| x.name.eq_ignore_ascii_case(name)).map(|x| x.body.clone());
    let cx = template::Context { now: s.now(), recents: &s.recents(), selection: None, args: &args, snippet: &find };
    let result = template::expand(&d.body.text, &cx);
    let (mut plain, mut spans) = (String::new(), Vec::new());
    for p in &result.pieces { let a = plain.len(); plain.push_str(&p.text); if p.filled { spans.push(Span::new(a, plain.len()).color(k.text)) } }
    let word = hrow().h(24.0).w(150.0).px(7.0).mr(-7.0).radius(7.0).fill(if d.keyword.focused { k.fill } else { Color::TRANSPARENT }).hover_fill(k.fill)
        .child(text_input(&d.keyword, mono(12.0, ui::fit(24.0, 20.0))).key("snippet-keyword").label("Keyword").single_line().w_full().align(rune::Align::End).color(k.text).placeholder("/keyword", k.text_3)
            .caret(k.accent, k.accent_wash).on_edit(|s: &mut Carbon| &mut draft(s).keyword).on_input_key(key));
    let mut facts = vec![("Keyword", word), (if d.tags.len() > 1 { "Tags" } else { "Tag" }, hrow().key("tags").role("button").label("Tags").h(24.0).px(7.0).mr(-7.0).gap(4.0).min_w(0.0).shrink().radius(7.0).hover_fill(k.fill)
        .child(t(if d.tags.is_empty() { "None".to_owned() } else { d.tags.join(", ") }, BODY, if d.tags.is_empty() { k.text_3 } else { k.text }).truncate().min_w(0.0).shrink()).child(ic(&i::ARROW_DOWN01_BOLD, ui::fit(24.0, 10.0), k.text_3))
        .on_press(|s: &mut Carbon, tx: &mut Tx| { let d = draft(s); let open = d.pop != Pop::Tags; (d.pop, d.menu) = (if open { Pop::Tags } else { Pop::None }, None); if open { tx.focus("new-tag", false) } }))];
    let asks = template::asks(&d.body.text, &find);
    if !asks.is_empty() { facts.push(("Asks for", ui::value(k, asks.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")))) }
    else if let Some(app) = &d.from { facts.push(("From", hrow().gap(7.0).child(s.pics.app(app, 14.0, k)).child(ui::value(k, crate::overlay::app_name(app))))) }
    let below = if d.body.text.is_empty() {
        let parts = MENU.iter().flat_map(|(_, rows)| rows.iter()).enumerate().fold(col().w_full(), |e, (n, (token, _))| {
            let (name, hint) = match *token {
                "clipboard" => ("Latest clip", cx.recents.first().map_or(String::new(), |s| s.lines().next().unwrap_or("").to_owned())),
                "selection" => ("Selected text", String::new()), "cursor" => ("Cursor", "Typing resumes here".to_owned()),
                "argument" => ("Question", "Asked each time".to_owned()), "snippet" => ("Another snippet", String::new()),
                "date" => ("Date", now(token, &cx)), "time" => ("Time", now(token, &cx)), _ => ("Day", now(token, &cx)),
            };
            e.child(ui::hot(s, k, "part-mark", n, hrow().key(format!("part-{n}")).role("button").label(name).h(28.0).mx(-8.0).px(8.0).gap(14.0).radius(7.0))
                .child(t(name, BODY, k.text)).child(el().grow(1.0)).child(t(hint, BODY, k.text_3).truncate().shrink().min_w(0.0)).on_press(move |s: &mut Carbon, tx: &mut Tx| insert(s, n, tx)))
        });
        col().key("parts").w_full().child(label("Insert")).child(parts)
    } else {
        col().key("result").w_full().grow(1.0).min_h(0.0).child(label("Pastes as"))
            .child(ui::scrolls(k, col().key("result-scroll").w_full().grow(1.0).min_h(0.0), ui::halo(text(plain).font(sans(13.0, 400.0, 22.0)).color(k.text_2)).w_full().pr(10.0).wrap().spans(spans)))
    };
    let right = ui::slab(k, el().key("snippet-side").pin(None, Some(8.0), Some(8.0), Some(FOOT)).w(SIDE), 11.0)
        .child(col().pin(Some(14.0), Some(10.0), Some(14.0), Some(12.0)).children(facts.into_iter().map(|(what, v)| ui::info_row(k, what, v).h(32.0))).child(el().h(10.0)).child(below));

    let open = d.menu.is_some();
    let insert = ui::pill(k).key("insert").role("button").label("Insert placeholder").pin(Some(EDGE), None, None, Some(EDGE)).pl(10.0).pr(6.4).gap(6.0)
        .child(ic(&i::PLUS_SIGN, ui::fit(ui::PILL, 12.0), if open { k.text } else { k.text_2 })).child(t("Insert", if open { PILL_S } else { PILL_T }, if open { k.text } else { k.text_2 })).child(ui::key(k, "{", false))
        .on_press(|s: &mut Carbon| { let d = draft(s); (d.menu, d.all, d.pop) = (if d.menu.is_some() { None } else { Some(0) }, false, Pop::None) });
    let word = if d.id.is_some() { "Save snippet" } else { "Create snippet" };
    let mut e = el().w_full().h_full().child(left).child(head).child(right)
        .child(insert).child(footer(k, word, &["Ctrl", "↵"], |s, tx| s.save_snippet(tx), |s, tx| s.close_sheet(tx)));
    if d.pop != Pop::None || d.menu.is_some() { e = e.child(ui::backdrop(|s, tx| { let d = draft(s); (d.pop, d.menu, d.all) = (Pop::None, None, false); tx.focus("snippet-body", false) })) }
    e = match d.pop { Pop::None => e, Pop::Icons => e.child(icon_pop(k, d)), Pop::Tags => e.child(tag_pop(s, k, d)) };
    if let Some(sel) = d.menu { e = e.child(placeholder_menu(k, sel, d.all, &cx)) }
    e
}

fn sheet(k: &Theme, key: &'static str, w: f32, h: f32, from: (f32, f32)) -> El {
    ui::popping(el(), from).key(key).role("menu").size(w, h).radius(12.0).hit().shadow_outside().box_shadow(ui::drop(20.0, 44.0, -10.0, k.shadow))
        .child(ui::surface(k, 12.0, k.sheet, Behind::App(32.0)))
}
fn icon_pop(k: &Theme, d: &SnippetDraft) -> El {
    let grid = crate::model::SNIP_ICONS.chunks(4).fold(col().pin(Some(6.0), Some(6.0), None, None).gap(4.0), |all, line| all.child(line.iter().fold(hrow().gap(4.0), |r, (name, art)| {
        let on = std::ptr::eq(d.icon, *art);
        r.child(hrow().key(format!("icon-{name}")).role("radio").label(*name).size(32.0, 32.0).radius(7.0).justify_center().fill(if on { k.select } else { Color::TRANSPARENT }).hover_fill(k.select).child(ic(art, ui::fit(32.0, 15.0), if on { k.text } else { k.text_2 }))
            .on_press(move |s: &mut Carbon| { let d = draft(s); (d.icon, d.icon_name, d.pop) = (art, Some((*name).to_owned()), Pop::None) }))
    })));
    sheet(k, "icons", 152.0, 80.0, (0.0, 0.0)).absolute(18.0, 56.0).child(grid)
}
/// Every tag in use, with this snippet's ticked, and a field for a new one.
fn tag_pop(s: &Carbon, k: &Theme, d: &SnippetDraft) -> El {
    let mut all: Vec<&String> = s.snips.iter().flat_map(|x| &x.tags).chain(&d.tags).collect();
    all.sort_by_key(|x| x.to_lowercase());
    all.dedup();
    let shown = (all.len() as f32 * 28.0).min(168.0);
    let rows = all.iter().enumerate().fold(col().w_full(), |e, (n, tag)| {
        let (on, name) = (d.tags.contains(tag), (*tag).clone());
        e.child(ui::hot(s, k, "tag-mark", n, hrow().key(format!("tag-{tag}")).role("checkbox").label(name.clone()).h(28.0).w_full().px(8.0).gap(9.0).radius(7.0)).child(ic(&i::TAG01, ui::fit(28.0, 13.0), k.text_2)).child(t(name.clone(), BODY, k.text).truncate().grow(1.0).shrink().min_w(0.0))
            .children(on.then(|| ic(&i::TICK02, ui::fit(28.0, 12.0), k.text))).on_press(move |s: &mut Carbon| flip_tag(draft(s), &name)))
    });
    let mut list = col().pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0));
    if !all.is_empty() { list = list.child(ui::scrolls(k, col().key("tag-scroll").w_full().h(shown), rows)).child(el().h(1.0).my(5.0).mx(8.0).fill(k.line)) }
    let field = hrow().h(28.0).w_full().px(8.0).gap(9.0).child(ic(&i::PLUS_SIGN, ui::fit(28.0, 13.0), k.text_2)).child(text_input(&d.new_tag, BODY).key("new-tag").label("New tag").single_line().grow(1.0).min_w(0.0).color(k.text).placeholder("New tag", k.text_3).caret(k.accent, k.accent_wash)
        .on_edit(|s: &mut Carbon| &mut draft(s).new_tag).on_input_key(|s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| {
            let d = draft(s);
            match e.key {
                Key::Enter if !(e.mods.cmd || e.mods.ctrl) => { let tag = d.new_tag.text.trim().to_owned(); if tag.is_empty() { d.pop = Pop::None; tx.focus("snippet-body", false) } else { if !d.tags.contains(&tag) { d.tags.push(tag) } d.new_tag.replace_text("") } true }
                Key::Escape => { d.pop = Pop::None; tx.focus("snippet-body", false); true }
                _ => false,
            }
        }));
    let h = if all.is_empty() { 40.0 } else { shown + 51.0 };
    sheet(k, "tag-list", 200.0, h, (1.0, 0.0)).anchored("tags", rune::Side::Bottom, rune::Align::End, 6.0).child(list.child(field))
}
fn flip_tag(d: &mut SnippetDraft, tag: &str) { if let Some(n) = d.tags.iter().position(|x| x == tag) { d.tags.remove(n); } else { d.tags.push(tag.to_owned()) } }

/// What a placeholder gives right now.
fn now(token: &str, cx: &template::Context) -> String { template::expand(&format!("{{{token}}}"), cx).text() }
fn placeholder_menu(k: &Theme, sel: usize, all: bool, cx: &template::Context) -> El {
    let mut list = col().w_full();
    let (mut n, mut height) = (0, 14.0);
    let line = |n: usize, token: &str, hint: String| hrow().key(format!("place-{n}")).role("menuitem").h(28.0).pl(9.0).pr(10.0).gap(12.0).radius(8.0).child(ui::glide(n == sel, "place-row", 8.0, k.select))
        .child(t(token.to_owned(), BODY, k.text)).child(el().grow(1.0)).child(t(hint, BODY, k.text_2).truncate().shrink().min_w(0.0))
        .on_hover_change(move |s: &mut Carbon, over, _| if over { draft(s).menu = Some(n) })
        .on_press(move |s: &mut Carbon, tx: &mut Tx| insert(s, n, tx));
    let now = |token: &str| now(token, cx);
    if all {
        for (n, (token, hint)) in MORE.iter().enumerate() { list = list.child(line(n, token, if hint.is_empty() { now(token) } else { (*hint).to_owned() })) }
        height += 336.0;
    } else {
        for (g, (name, rows)) in MENU.iter().enumerate() {
            let head = hrow().px(8.0).child(t(*name, LABEL, k.text_3));
            list = list.child(if g == 0 { head.h(24.0) } else { head.h(28.0).pt(4.0) });
            height += if g == 0 { 24.0 } else { 28.0 };
            for (token, hint) in rows.iter() {
                list = list.child(line(n, token, match *token {
                    "clipboard" => cx.recents.first().map_or("Latest clip".to_owned(), |s| s.lines().next().unwrap_or("").to_owned()),
                    "date" | "time" | "day" => now(token),
                    _ => (*hint).to_owned(),
                }));
                n += 1;
                height += 28.0;
            }
        }
        list = list.child(el().h(1.0).my(5.0).mx(8.0).fill(k.line)).child(hrow().key(format!("place-{n}")).role("menuitem").h(28.0).pl(9.0).pr(10.0).radius(8.0).child(ui::glide(n == sel, "place-row", 8.0, k.select))
            .child(t("Dates, changes and choices", BODY, k.text).grow(1.0)).child(ic(&i::ARROW_RIGHT01, 14.0, k.text_3))
            .on_hover_change(move |s: &mut Carbon, over, _| if over { draft(s).menu = Some(n) }).on_press(move |s: &mut Carbon, tx: &mut Tx| insert(s, n, tx)));
        height += 39.0;
    }
    sheet(k, "placeholders", if all { 430.0 } else { 304.0 }, height, (0.0, 1.0)).pin(Some(EDGE), None, None, Some(ui::OVER))
        .child(ui::scrolls(k, col().key(if all { "place-all" } else { "place-some" }).pin(Some(7.0), Some(7.0), Some(7.0), Some(7.0)), list))
}

fn insert(s: &mut Carbon, n: usize, tx: &mut Tx) {
    let d = draft(s);
    let Some(&(token, _)) = menu_items(d.all).get(n) else { return };
    if token.is_empty() { (d.all, d.menu) = (true, Some(0)); return }
    let words = if d.all { format!("{{{token}}}") } else { insert_text(token) };
    (d.menu, d.all) = (None, false);
    d.body.insert(&words);
    tx.focus("snippet-body", false);
}

fn editor_key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = e.mods.cmd || e.mods.ctrl;
    let d = draft(s);
    let count = menu_items(d.all).len();
    if d.pop != Pop::None && e.key == Key::Escape { d.pop = Pop::None; return true }
    if let Some(sel) = d.menu {
        match e.key {
            Key::Down | Key::Up => {
                let to = if e.key == Key::Down { (sel + 1) % count } else { (sel + count - 1) % count };
                d.menu = Some(to);
                tx.scroll_into_view(format!("place-{to}"));
            }
            Key::Enter | Key::Tab => insert(s, sel, tx),
            Key::Escape | Key::Left if d.all => (d.all, d.menu) = (false, Some(0)),
            Key::Escape => d.menu = None,
            _ => return false,
        }
        return true;
    }
    match &e.key {
        Key::Enter if cmd => s.save_snippet(tx),
        Key::Escape => s.close_sheet(tx),
        Key::Text(x) if x == "{" && d.body.focused => (d.menu, d.all) = (Some(0), false),
        _ => return false,
    }
    true
}

/// Cancel and commit, the same pill on every sheet.
pub fn footer(k: &Theme, label: &'static str, keys: &'static [&'static str], go: fn(&mut Carbon, &mut Tx), stop: fn(&mut Carbon, &mut Tx)) -> El {
    let caps = keys.iter().enumerate().fold(hrow().gap(3.2), |r, (n, s)| r.child(ui::key(k, s, n + 1 == keys.len())));
    ui::pill(k).pin(None, None, Some(EDGE), Some(EDGE)).pl(12.0).pr(6.4).gap(6.0)
        .child(hrow().key("cancel").role("button").h_full().gap(6.0).child(t("Cancel", PILL_T, k.text_2)).child(ui::key(k, "Esc", false)).on_press(move |s: &mut Carbon, tx: &mut Tx| stop(s, tx)))
        .child(ui::vline(k))
        .child(hrow().key("commit").role("button").h_full().gap(6.0).child(t(label, PILL_S, k.text)).child(caps).on_press(move |s: &mut Carbon, tx: &mut Tx| go(s, tx)))
}

// ---- New collection ----

pub const SIZE: (f32, f32) = (560.0, 326.0);
pub const RAMP: [&str; 16] = ["#ff8f8f", "#ff9a6b", "#efb64a", "#d6c94f", "#9ed36a", "#5fd38a", "#45d3bd", "#4cc6e0", "#5fb0f5", "#93abff", "#bca2ff", "#dd9bf0", "#ff93c4", "#e08a9a", "#c9b49a", "#a9a9ad"];

pub struct CollectionDraft {
    /// Set when changing a collection that exists.
    pub id: Option<String>,
    pub name: TextEdit,
    /// Hue, saturation, brightness, each 0 to 1. Kept apart from the colour so grey keeps its hue.
    pub hsv: [f32; 3],
    pub hex: TextEdit,
    /// It begins a work session, with these clips.
    pub session: Option<Vec<String>>,
}
impl Default for CollectionDraft {
    fn default() -> Self {
        let mut d = CollectionDraft { id: None, name: edit(""), hsv: [0.0; 3], hex: edit(""), session: None };
        d.name.focused = true;
        d.set([79, 163, 224]);
        d
    }
}
impl CollectionDraft {
    pub fn change(c: &carbon_engine::db::Collection) -> Self {
        let mut d = CollectionDraft { id: Some(c.id.clone()), ..Self::default() };
        d.name = edit(&c.name);
        d.name.focused = true;
        if let Some(c) = c.color.as_deref().and_then(parse) { d.set(c) }
        d
    }
    pub fn travel() -> Self { let mut d = Self::default(); d.name = edit("Travel"); d.name.focused = true; d }
    pub fn rgb(&self) -> [u8; 3] { rgb(self.hsv) }
    pub fn hex(&self) -> String { let [r, g, b] = self.rgb(); format!("#{r:02X}{g:02X}{b:02X}") }
    pub fn set(&mut self, c: [u8; 3]) {
        let [h, s, v] = hsv(c);
        self.hsv = [if s > 0.0 && v > 0.0 { h } else { self.hsv[0] }, s, v];
        self.sync();
    }
    fn sync(&mut self) { let h = self.hex(); self.hex.replace_text(h); }
    /// Takes a typed or pasted hex; leaves the colour alone until it is complete.
    pub fn typed(&mut self) { if let Some(c) = parse(&self.hex.text) { if c != self.rgb() { let [h, s, v] = hsv(c); self.hsv = [if s > 0.0 { h } else { self.hsv[0] }, s, v]; } } }
}
pub fn parse(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if !h.is_ascii() { return None }
    let wide = match h.len() { 3 => h.chars().flat_map(|c| [c, c]).collect(), 6 => h.to_owned(), _ => return None };
    let p = |n: usize| u8::from_str_radix(&wide[n..n + 2], 16).ok();
    Some([p(0)?, p(2)?, p(4)?])
}
pub fn hsv([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|x| f32::from(x) / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d == 0.0 { 0.0 } else if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [h / 6.0, if hi == 0.0 { 0.0 } else { d / hi }, hi]
}
pub fn rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let f = |n: f32| { let k = (n + h * 6.0).rem_euclid(6.0); ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8 };
    [f(5.0), f(3.0), f(1.0)]
}
fn color([r, g, b]: [u8; 3]) -> Color { Color::srgb_u8(r, g, b) }
fn mix(c: [u8; 3], with: u8, a: f32) -> String {
    let [r, g, b] = c.map(|x| (f32::from(x) * (1.0 - a) + f32::from(with) * a).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The collection folder in any colour, as drawn in the design.
pub fn folder(c: [u8; 3], width: f32, lock: bool) -> El {
    let [r, g, b] = c;
    let lock_svg = if lock { format!(r##"<g stroke="{}" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"><rect x="45" y="56" width="22" height="17" rx="5"/><path d="M49.5 56v-4.500a6.500 6.500 0 0 1 13 0V56"/></g>"##, mix(c, 0, 0.72)) } else { String::new() };
    let body = format!(r##"<svg viewBox="0 0 112 92" fill="none"><defs><linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient><linearGradient id="b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs><path d="M6 20C6 12.8 9.8 9 17 9h20.5c3.4 0 6.2 1.2 8.4 3.6l4 4.2c1.6 1.7 3.6 2.6 6 2.6H95c7.2 0 11 3.8 11 11V70H6z" fill="url(#a)"/><rect x="15" y="22" width="82" height="30" rx="5" fill="#ffffff" fill-opacity="0.82"/><path d="M3.2 42.6C2.6 35.8 6.4 31 13.4 31h85.2c7 0 10.8 4.8 10.2 11.6l-3.2 36C105 85 101 89 94.6 89H17.4C11 89 7 85 6.4 78.6z" fill="url(#b)"/><path d="M13.4 31.7h85.2c5.6 0 9.2 3.2 9.6 8" stroke="#ffffff" stroke-opacity="0.5" stroke-width="1.2" stroke-linecap="round"/>{lock_svg}</svg>"##,
        mix(c, 0, 0.22), mix(c, 0, 0.42), mix(c, 255, 0.22), mix(c, 0, 0.08));
    let art = icon(rune::OwnedIcon::svg(format!("folder-{r:02x}{g:02x}{b:02x}-{lock}"), body), width);
    hrow().size(width, width * 0.82).justify_center().child(art)
}

fn mixer(s: &mut Carbon) -> Option<&mut CollectionDraft> { if let Sheet::Collection(d) = &mut s.sheet { Some(d) } else { None } }

pub fn scrim(k: &Theme) -> Color { if k.look.light { Color::srgb_u8(40, 38, 34).alpha(if k.look.glass { 0.20 } else { 0.24 }) } else { Color::BLACK.alpha(if k.look.glass { 0.46 } else { 0.50 }) } }
/// Dims a window and centres a sheet in it. A press beside the sheet closes it, as Escape does.
pub fn dialog(k: &Theme, id: &'static str, (w, h): (f32, f32), size: (f32, f32), close: fn(&mut Carbon, &mut Tx), body: El) -> El {
    el().key(id).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition_motion(ui::enter(), ui::leave()).child(ui::backdrop(close).fill(scrim(k)))
        .child(ui::popping(el().key("sheet"), (0.5, 0.5)).absolute(((w - size.0) / 2.0).round(), ((h - size.1) / 2.0).round()).size(size.0, size.1).radius(16.0).shadow_outside().box_shadow(ui::drop(30.0, 70.0, -14.0, k.shadow)).hit()
            .child(ui::surface(k, 16.0, k.sheet, Behind::App(32.0)))
            .child(el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0)).clip_rounded(15.0).child(body)))
}
/// Whatever is open over a window's list, if anything. The overlay shows the snippet editor in its own frame.
pub fn over(s: &Carbon, k: &Theme, at: crate::model::At, room: (f32, f32)) -> Option<El> {
    if s.consent && s.at == at { return Some(consent(k, room)) }
    let (size, body) = match s.sheet_in(at)? {
        Sheet::Collection(_) => (SIZE, collection(s, k)),
        Sheet::Read(_) => (crate::reader::SIZE, crate::reader::view(s, k)),
        Sheet::Rename(d) => (crate::features::RENAME, crate::features::rename_view(k, d)),
        Sheet::Remind(d) => (crate::remind::SIZE, crate::remind::view(s, k, d)),
        Sheet::Table(_) => (crate::grid::SIZE, crate::grid::view(s, k)),
        Sheet::Snippet(_) if at == crate::model::At::Library => ((crate::overlay::W, crate::overlay::H), snippet_editor(s, k)),
        _ => return None,
    };
    Some(dialog(k, "sheet-over", room, size, |s, tx| s.close_sheet(tx), body))
}
/// Said once, before Carbon starts to watch for typed keywords.
pub fn consent(k: &Theme, room: (f32, f32)) -> El {
    let point = |art, words: &'static str| hrow().gap(10.0).items_start().child(hrow().h(20.0).child(ic(art, 14.4, k.text_2))).child(t(words, BODY, k.text_2).wrap().grow(1.0).min_w(0.0));
    let body = el().w_full().h_full()
        .child(col().pin(Some(20.0), Some(16.0), Some(20.0), None).gap(10.0)
            .child(t("Type a keyword, get the snippet", ui::HEAD, k.text)).child(t("Keywords turn into their snippets as you type, in any app.", BODY, k.text).wrap().w_full())
            .child(col().w_full().gap(8.0).pt(4.0).child(point(&i::KEYBOARD, "To notice them, it follows what you type. Only the last 256 characters are held, in memory, and they are never saved."))
                .child(point(&i::SHIELD01, "It can’t work in apps that run as administrator."))))
        .child(footer(k, "Turn on", &["↵"], |s, tx| s.agree(tx), |s, tx| { s.consent = false; tx.focus("query", false) }));
    dialog(k, "consent", room, (420.0, 208.0), |s, tx| { s.consent = false; tx.focus("query", false) }, body)
}

fn collection(s: &Carbon, k: &Theme) -> El {
    let Sheet::Collection(d) = &s.sheet else { return el() };
    let c = d.rgb();
    let key = |s: &mut Carbon, e: &KeyEvent, tx: &mut Tx| match e.key {
        Key::Enter => { s.save_collection(tx); true }
        Key::Escape => { s.close_sheet(tx); true }
        _ => false,
    };
    let left = col().pin(Some(7.0), Some(7.0), None, Some(7.0)).w(196.0).radius(10.0).fill(k.panel)
        .radial_gradient([0.5, 0.38], [150.0, 120.0], [(0.0, color(c).alpha(0.26)), (1.0, color(c).alpha(0.0))])
        .border(1.0, k.line).items_center().justify_center().gap(14.0)
        .child(folder(c, 96.0, false))
        .child(text_input(&d.name, sans(15.0, 600.0, 24.0)).key("collection-name").label("Name").single_line().w(172.0).h(24.0).align(rune::Align::Center)
            .color(k.text).placeholder("Name", k.text_3).caret(k.accent, k.accent_wash)
            .on_edit(|s: &mut Carbon| &mut mixer(s).expect("collection sheet is open").name).on_input_key(key));

    let swatches = RAMP.chunks(8).fold(col().gap(8.0).mx(-8.0), |all, line| all.child(line.iter().fold(hrow().w_full(), |r, hex| {
        let c = parse(hex).unwrap_or_default();
        r.child(hrow().grow(1.0).flex_basis(0.0).justify_center().child(el().key(*hex).role("button").label(*hex).size(20.0, 20.0).radius(10.0).fill(color(c)).border(1.0, Color::BLACK.alpha(0.10))
            .on_press(move |s: &mut Carbon| if let Some(d) = mixer(s) { d.set(c) })))
    })));
    let [h, sat, val] = d.hsv;
    let fill = |e: El| e.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(10.0);
    let knob = |size: f32, c: Color| el().size(size, size).radius(size / 2.0).fill(c).border(2.4, Color::WHITE).box_shadow(ui::drop(2.0, 7.0, 0.0, Color::BLACK.alpha(0.5)));
    let shade = el().key("shade").w_full().h(136.0).radius(10.0).fill(color(rgb([h, 1.0, 1.0]))).cursor(rune::Cursor::Crosshair)
        .child(fill(el()).linear_gradient(ui::RIGHT, [(0.0, Color::WHITE), (1.0, Color::WHITE.alpha(0.0))]))
        .child(fill(el()).linear_gradient(ui::UP, [(0.0, Color::BLACK), (1.0, Color::BLACK.alpha(0.0))]).border(1.0, Color::WHITE.alpha(0.10)))
        .child(knob(18.4, color(c)).pin(None, None, None, None).left_frac(sat).top_frac(1.0 - val).ml(-9.2).mt(-9.2))
        .drag_threshold(0.0)
        .on_drag(|s: &mut Carbon, g, _| if let Some(d) = mixer(s) { d.hsv[1] = (g.x / g.w).clamp(0.0, 1.0); d.hsv[2] = 1.0 - (g.y / g.h).clamp(0.0, 1.0); d.sync() });
    let hue = el().key("hue").grow(1.0).h(12.0).radius(6.0).linear_gradient(ui::RIGHT, ui::hue_stops()).border(1.0, Color::BLACK.alpha(0.12))
        .child(knob(16.8, color(rgb([h, 0.816, 1.0]))).pin(None, Some(-2.4), None, None).left_frac(h).ml(-8.4))
        .drag_threshold(0.0)
        .on_drag(|s: &mut Carbon, g, _| if let Some(d) = mixer(s) { d.hsv[0] = (g.x / g.w).clamp(0.0, 0.9999); d.sync() });
    let hex = hrow().size(80.0, 28.0).radius(8.0).fill(k.fill).justify_center()
        .child(text_input(&d.hex, mono(12.0, 20.0)).key("hex").label("Hex colour").single_line().w(72.0).align(rune::Align::Center).color(k.text).caret(k.accent, k.accent_wash)
            .on_edit(|s: &mut Carbon| &mut mixer(s).expect("collection sheet is open").hex).on_input_key(key));
    let right = col().pin(Some(221.0), Some(18.0), Some(18.0), None).gap(14.0).child(swatches).child(shade)
        .child(hrow().gap(12.0)
            .child(hrow().key("eyedropper").role("button").label("Pick from screen").size(28.0, 28.0).radius(8.0).fill(k.fill).justify_center().child(ic(&i::COLOR_PICKER, ui::fit(28.0, 14.0), k.text)).on_press(|s: &mut Carbon, tx: &mut Tx| s.pick_color(tx)))
            .child(hue).child(hex));
    el().w_full().h_full().child(left).child(right).child(footer(k, if d.session.is_some() { "Start session" } else if d.id.is_some() { "Save collection" } else { "Create collection" }, &["↵"], |s, tx| s.save_collection(tx), |s, tx| s.close_sheet(tx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours_survive_the_mixer() {
        for c in [[79, 163, 224], [0, 0, 0], [255, 255, 255], [1, 2, 3], [254, 0, 77], [128, 128, 128]] { assert_eq!(rgb(hsv(c)), c) }
        let [h, s, v] = hsv([79, 163, 224]);
        assert!((h - 0.570).abs() < 0.001 && (s - 0.647).abs() < 0.001 && (1.0 - v - 0.122).abs() < 0.001);
    }
    #[test]
    fn hex_input() {
        assert_eq!(parse("#4FA3E0"), Some([79, 163, 224]));
        assert_eq!(parse("fff"), Some([255; 3]));
        for bad in ["", "#12", "#gggggg", "éé"] { assert_eq!(parse(bad), None) }
    }
    #[test]
    fn keyword_from_title() { assert_eq!(keyword_for("Overlay first, then the library"), "/overlay-first-th"); assert_eq!(keyword_for("!!"), "/"); }
}
