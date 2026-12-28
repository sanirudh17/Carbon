//! The design's own data, so a picture of the app can be laid over a picture of the design.
use crate::app::{Carbon, Page, Sheet};
use crate::library::View;
use crate::icons as i;
use crate::model::{At, Clip, Kind, Snip, Tab};
use rune::hex;

const RUST: &str = "use rune::{col, el, text, El};\n\nfn row(clip: &Clip, on: bool) -> El {\n    el().key(clip.id)\n        .h(38.0).radius(10.0)\n        .fill(if on { t.select }\n              else { t.clear })\n        .child(text(&clip.title))\n}";
const NOTE: &str = "Overlay first, then the library. Keep both windows warm so the hotkey never waits on a frame.";

fn clip(kind: Kind, group: &str, title: &str, app: &str) -> Clip {
    Clip { kind, mono: kind == Kind::Code, app: app.into(), group: group.into(), has_text: !matches!(kind, Kind::Image | Kind::File), ..Clip::plain(title) }
}
fn base(s: &mut Carbon) {
    s.prefs.reads = true;
    s.pics.start(std::sync::Arc::new(|| {}));
    s.pics.wait();
    s.stage = true;
    s.badge = s.pics.load(include_bytes!("../assets/demo/badge.png"));
    if let Some(b) = &s.badge { b.wait().ok(); }
    s.wall = s.pics.load(include_bytes!("../assets/demo/wall.jpg"));
    let metal = s.pics.load(include_bytes!("../assets/demo/liquid-metal.jpg"));
    for i in [&s.wall, &metal].into_iter().flatten() { i.wait().ok(); }
    s.overlay.target = "Slack".into();
    let mono = |c: Clip| Clip { mono: true, ..c };
    s.clips = vec![
        Clip { picture: metal.as_ref().map(|i| i.pixels().clone()), facts: vec![("Source", "Figma".into()), ("Dimensions", "1040 × 624".into()), ("Size", "412 KB".into()), ("Copied", "Today, 6:52 PM".into())], ..clip(Kind::Image, "Today", "Liquid metal study.png", "figma") },
        clip(Kind::Link, "Today", "github.com/anomalyco/rune", "edge"),
        Clip { title: "Overlay first, then the library".into(), ..clip(Kind::Text, "Today", NOTE, "slack") },
        Clip { swatch: hex("#E4572E"), ..clip(Kind::Color, "Today", "#E4572E", "figma") },
        clip(Kind::Code, "Today", "fn view(s: &State, cx: &mut Cx)", "vscode"),
        clip(Kind::File, "Today", "Carbon release notes.md", "files"),
        clip(Kind::Rich, "Yesterday", "Meeting notes, Rune migration", "notion"),
        mono(clip(Kind::Text, "Yesterday", "cargo build --release", "terminal")),
    ];
    let snip = |icon, name: &str, keyword: &str, body: &str| Snip { id: name.into(), icon, icon_name: None, hay: format!("{name}\n{keyword}\n{body}").to_lowercase(), name: name.into(), keyword: keyword.into(), body: body.into(), tags: vec![], used: 22, last_used: "Tuesday, 11:20 AM".into() };
    s.snips = vec![
        snip(&i::MAIL01, "Email sign-off", ";sig", ""),
        snip(&i::FLASH, "Meeting follow-up", ";fu", "Hi {name},\n\nThanks for the time on {date}. Here are the notes:\n\n{clipboard}\n\nI’ll follow up by {date +3d}. {cursor}"),
        snip(&i::CALENDAR01, "Today’s date", "/date", "{date}"),
        snip(&i::CODE, "Bug report", "/bug", ""),
        snip(&i::LOCATION01, "Shipping address", ";addr", ""),
        snip(&i::QUOTE_UP, "Polite decline", ";no", ""),
        snip(&i::LINK04, "Booking link", ";cal", ""),
    ];
}
fn search(s: &mut Carbon) {
    base(s);
    let shot = s.pics.load(include_bytes!("../assets/demo/settings-dark.jpg"));
    if let Some(i) = &shot { i.wait().ok(); }
    s.clips = vec![
        Clip { body: RUST.into(), facts: vec![("Source", "Visual Studio Code".into()), ("Type", "Code, Rust".into()), ("Length", "9 lines, 222 characters".into()), ("Copied", "Today, 4:18 PM".into())], ..clip(Kind::Code, "Today", "use rune::{col, el, text, El};", "vscode") },
        clip(Kind::Link, "Today", "github.com/anomalyco/rune", "edge"),
        clip(Kind::Rich, "Yesterday", "Meeting notes, Rune migration", "notion"),
        Clip { mono: true, ..clip(Kind::Text, "Yesterday", "rune new carbon", "terminal") },
        Clip { picture: shot.as_ref().map(|i| i.pixels().clone()), ..clip(Kind::Image, "This week", "Rune settings window.png", "snip") },
    ];
    s.search(At::Overlay, "rune");
}
const VIEW: &str = "fn view(s: &State, cx: &mut Cx) -> El {\n    let t = cx.theme();\n    let hits = s.clips.iter().filter(|c| c.matches(&s.query));\n\n    // one row per clip, newest first\n    col()\n        .gap(2.0)\n        .children(hits.enumerate().map(|(i, clip)| {\n            row()\n                .key(clip.id)\n                .h(38.0)\n                .radius(10.0)\n                .fill(if i == s.selected { t.select } else { t.clear })\n                .child(thumb(clip))\n                .child(text(&clip.title).ellipsis())\n        }))\n        .empty(text(\"Nothing copied yet\"))\n}";
fn library(s: &mut Carbon) {
    base(s);
    s.page = Page::Library;
    let at = |c: Clip, mins: i64| Clip { when: Some(s.now() - chrono::Duration::minutes(mins)), ..c };
    let chrome = s.clips[0].picture.clone();
    let shot = s.pics.load(include_bytes!("../assets/demo/settings-dark.jpg"));
    if let Some(i) = &shot { i.wait().ok(); }
    let shot = shot.map(|i| i.pixels().clone());
    let mono = |c: Clip| Clip { mono: true, ..c };
    let day = 1440;
    s.lib.clips = vec![
        Clip { picture: chrome, size: Some((1040, 624)), facts: vec![("Source", "Figma".into()), ("Type", "PNG image".into()), ("Dimensions", "1040 × 624".into()), ("Size", "412 KB".into()), ("Copied", "Today, 6:52 PM".into())], ..at(clip(Kind::Image, "Today", "Liquid metal study.png", "figma"), 0) },
        at(clip(Kind::Link, "Today", "github.com/anomalyco/rune", "edge"), 4),
        at(clip(Kind::Text, "Today", "Overlay first, then the library", "slack"), 12),
        Clip { swatch: hex("#E4572E"), ..at(clip(Kind::Color, "Today", "#E4572E", "figma"), 26) },
        Clip { body: VIEW.into(), facts: vec![("Source", "Visual Studio Code".into()), ("Language", "Rust".into()), ("Length", format!("{} lines, {} characters", VIEW.lines().count(), VIEW.chars().count())), ("Copied", "Today, 6:12 PM".into())], ..at(clip(Kind::Code, "Today", "fn view(s: &State, cx: &mut Cx) -> El {", "vscode"), 40) },
        Clip { picture: shot.clone(), ..at(clip(Kind::Image, "Today", "Backoff diff.png", "snip"), 60) },
        at(clip(Kind::File, "Today", "Carbon release notes.md", "files"), 120),
        at(clip(Kind::Rich, "Yesterday", "Meeting notes, Rune migration", "notion"), day),
        mono(at(clip(Kind::Text, "Yesterday", "cargo build --release", "terminal"), day)),
        at(clip(Kind::Email, "Yesterday", "support@carbon.example", "outlook"), day),
        Clip { picture: shot, ..at(clip(Kind::Image, "Yesterday", "Rune settings window.png", "snip"), day) },
        at(clip(Kind::Link, "This week", "tinycast.dev", "edge"), 3 * day),
        at(clip(Kind::Text, "This week", "Pick up the parcel before 6", "whatsapp"), 4 * day),
        at(clip(Kind::Text, "This week", "Ask about the tray icon", "slack"), 5 * day),
    ];
    let col = |id: &str, name: &str, color: &str, is_locked, item_count| carbon_engine::db::Collection { id: id.into(), name: name.into(), color: Some(color.into()), icon: None, is_locked, item_count, created_at: String::new(), session: false, recording: false };
    s.collections = vec![col("p", "Personal", "#ff93a1", true, 4), col("d", "Design references", "#93abff", false, 38), col("r", "Receipts", "#efb64a", false, 11)];
    s.lib.stats = Some(carbon_engine::db::DbStats { total_items: 2065, db_size_bytes: 1_400_000, text_count: 1257, code_count: 9, rich_text_count: 100, image_count: 532, file_count: 37, link_count: 124, email_count: 5, color_count: 1, pinned_count: 20 });
}
const LOG: &str = "   Compiling serde v1.0.219\n   Compiling tokio v1.44.1\n   Compiling hyper v1.6.0\n   Compiling rune v0.4.2\n   Compiling carbon-engine v0.2.0\n   Compiling carbon v0.2.0\nwarning: unused variable: `gap`\n  --> src/ui.rs:88:9\n   |\n88 |     let gap = 4.0;\n   |         ^^^ help: prefix it with an underscore\n\nerror[E0308]: mismatched types\n  --> src/live.rs:512:31\n   |\n512 |         self.stack = queue::list();\n   |                      ^^^^^^^^^^^^^ expected `Vec<Clip>`, found `Vec<String>`\n\nerror: could not compile `carbon` (bin \"carbon\") due to 1 previous error\n";
pub fn lib_log(s: &mut Carbon) { library(s); s.lib.pane.sel = 2; s.lib.pane.menu = Some(1); let c = &mut s.lib.clips[2]; (c.id, c.title, c.body, c.app) = ("log".into(), "cargo build".into(), LOG.into(), "windowsterminal".into()); c.inside = Default::default(); s.pages.insert("log".into(), "https://github.com/anomalyco/rune/actions/runs/91".into()); *s.trail.borrow_mut() = Some(("log".into(), Some("Slack, Today, 2:10 PM".into()))) }
pub fn lib_session(s: &mut Carbon) { library(s); s.collections.push(carbon_engine::db::Collection { id: "w".into(), name: "Landing page ideas".into(), color: Some("#4fa3e0".into()), icon: None, is_locked: false, item_count: 12, created_at: "2026-12-25 09:00:00".into(), session: true, recording: true }) }
fn lib_begin(s: &mut Carbon) { library(s); s.open(At::Library, Sheet::Collection({ let mut d = crate::sheets::CollectionDraft::default(); d.name = rune::TextEdit::new("Session, 25 Dec 4:10 PM"); d.session = Some(vec![]); d })) }
pub fn log(s: &mut Carbon) { base(s); s.overlay.sel = 2; s.overlay.menu = Some(1); let c = &mut s.clips[2]; (c.id, c.title, c.body, c.app) = ("log".into(), "cargo build".into(), LOG.into(), "windowsterminal".into()); c.inside = Default::default(); s.collections = vec![carbon_engine::db::Collection { id: "w".into(), name: "Landing page ideas".into(), color: None, icon: None, is_locked: false, item_count: 12, created_at: "2026-12-25 09:00:00".into(), session: true, recording: true }]; s.pages.insert("log".into(), "https://github.com/anomalyco/rune".into()); }
fn set_fits(s: &mut Carbon) { set_acts(s); s.prefs.set.paste_by_app = [("windowsterminal.exe", "path"), ("slack.exe", "plain")].map(|(a, b)| (a.to_owned(), b.to_owned())).into(); s.prefs.drop = Some(crate::prefs::Drop::Fit(0)) }
fn set_agents(s: &mut Carbon) { set_private(s); s.prefs.set.agents_read = true; s.prefs.reads_by = [("Searched “landing page”", "15:58:00"), ("Read a clip", "15:58:02"), ("Looked at a picture", "11:20:00")].map(|(w, t)| carbon_engine::agents::Read { at: format!("2026-12-25 {t}"), who: "Claude Code".into(), what: w.into() }).into() }
fn lib_code(s: &mut Carbon) { library(s); s.lib.pane.sel = 4 }
fn lib_snippets(s: &mut Carbon) { library(s); s.lib.view = View::Snippets; s.show_tab(At::Library, Tab::Snippets); s.lib.pane.sel = 1; s.overlay.target = "Outlook".into(); for x in &mut s.snips { x.tags = vec!["email".into()] } }
fn lib_locked(s: &mut Carbon) { library(s); s.lib.view = View::Collection("p".into()); s.lib.pin = rune::TextEdit::new("12345") }
fn lib_narrow(s: &mut Carbon) { lib_code(s); s.lib.pane.split = 300.0; s.lib.pane.split_drag = Some(300.0) }
fn lib_wide(s: &mut Carbon) { library(s); s.lib.pane.split = 548.0; s.lib.pane.split_hover = true }
fn lib_snippet(s: &mut Carbon) { lib_snippets(s); let mut d = crate::sheets::SnippetDraft::from_clip("Standup", "", ""); d.from = None; s.open(At::Library, Sheet::Snippet(d)) }
fn lib_collection(s: &mut Carbon) { library(s); s.open(At::Library, Sheet::Collection(crate::sheets::CollectionDraft::travel())) }
fn lib_menu(s: &mut Carbon) { library(s); s.lib.pane.picker = Some(2) }
fn lib_from(s: &mut Carbon) { library(s); s.lib.pane.only = Some("figma".into()); s.lib.clips[0].ocr = Some("Liquid metal study, take 4".into()) }
fn lib_many(s: &mut Carbon) { library(s); s.lib.pane.picked = [0, 1, 2, 3, 6].map(|n: usize| s.lib.clips[n].id.clone()).to_vec() }
fn lib_actions(s: &mut Carbon) { lib_code(s); s.lib.pane.menu = Some(1) }
fn lib_stack(s: &mut Carbon) { library(s); queue(s); s.lib.pane.stack = true; s.lib.pane.stack_over = Some(1) }
fn hide(s: &mut Carbon) { for c in [&mut s.clips[2]].into_iter().chain(s.lib.clips.get_mut(2)) { (c.secret, c.title, c.body) = (true, "sk-••••••Q7r8".into(), "sk-••••••Q7r8".into()) } }
fn masked(s: &mut Carbon) { base(s); hide(s); s.overlay.sel = 2 }
fn unmasked(s: &mut Carbon) { masked(s); s.revealed = Some((s.clips[2].id.clone(), "sk-example-this-is-not-a-real-key".into())) }
fn lib_masked(s: &mut Carbon) { library(s); hide(s); s.lib.pane.sel = 2 }
fn queue(s: &mut Carbon) {
    s.stack = [("github.com/anomalyco/rune", Kind::Link), ("Overlay first, then the library", Kind::Text), ("Carbon release notes.md", Kind::File)].map(|(n, k)| clip(k, "Today", n, "edge")).into();
    s.queued = s.stack.iter().map(|c| c.id.clone()).collect();
    for c in s.clips.iter_mut().filter(|c| c.title.starts_with("Overlay first")) { c.id = "Overlay first, then the library".into() }
}
fn settings(s: &mut Carbon, page: crate::prefs::Page) {
    base(s);
    s.page = Page::Settings;
    s.snips = vec![Snip { keyword: ";sig".into(), name: "Email sign-off".into(), ..s.snips.remove(0) }];
    s.walls = [s.pics.load(include_bytes!("../assets/demo/wall.jpg")), s.pics.load(include_bytes!("../assets/demo/wall-light.jpg"))];
    for i in s.walls.iter().flatten() { i.wait().ok(); }
    let p = &mut s.prefs;
    p.page = page;
    let rule = |id: &str, name: &str, find: &str, with: &str, is_regex, enabled| carbon_engine::settings::CaptureRule { id: id.into(), name: name.into(), pattern: find.into(), replacement: with.into(), is_regex, enabled };
    let x = &mut p.set;
    (x.theme, x.paste_deselect_after, x.clip_merge_enabled, x.snippet_expansion_enabled, x.strip_tracking_params, x.detect_sensitive_data) = ("dark".into(), true, true, true, true, true);
    (x.clip_merge_window_ms, x.retention_days, x.reduce_motion) = (2500, 90, false);
    x.capture_rules = vec![rule("a", "Trim trailing spaces", "\\s+$", "", true, true), rule("b", "Straight quotes", "[“”]", "\"", true, true), rule("c", "US spelling", "colour", "color", false, false)];
    x.ignore_apps.extend(["Signal.exe", "Telegram.exe", "WhatsApp.exe"].map(String::from));
    p.usage = Some((carbon_engine::db::DbStats { total_items: 2065, db_size_bytes: 1_400_000, text_count: 1257, code_count: 9, rich_text_count: 100, image_count: 532, file_count: 37, link_count: 124, email_count: 5, color_count: 1, pinned_count: 20 }, [7_400_000, 800_000, 400_000, 200_000]));
}
fn set_look(s: &mut Carbon) { settings(s, crate::prefs::Page::Appearance) }
fn deck(s: &mut Carbon) { stack(s); inside(&mut s.clips[0]); s.overlay.stack = false }
fn lib_deck(s: &mut Carbon) { lib_stack(s); s.lib.pane.stack = false }
fn folded(s: &mut Carbon) { inspect(s); s.inspect = None }
fn set_size(s: &mut Carbon) { set_look(s); s.prefs.point = Some("Interface size") }
fn set_keys(s: &mut Carbon) { settings(s, crate::prefs::Page::Shortcuts) }
fn set_acts(s: &mut Carbon) { settings(s, crate::prefs::Page::Behavior) }
fn set_rules(s: &mut Carbon) { settings(s, crate::prefs::Page::Rules); s.prefs.rule = Some(crate::prefs::Draft { id: "b".into(), find: rune::TextEdit::new("[“”]"), with: rune::TextEdit::new("\""), name: rune::TextEdit::new("Straight quotes"), sample: rune::TextEdit::new("“Ship it,” she said"), regex: true }) }
fn set_private(s: &mut Carbon) { settings(s, crate::prefs::Page::Privacy) }
fn set_disk(s: &mut Carbon) { settings(s, crate::prefs::Page::Storage) }
fn set_drop(s: &mut Carbon) { set_disk(s); s.prefs.drop = Some(crate::prefs::Drop::Days) }
fn set_mix(s: &mut Carbon) { set_look(s); s.prefs.drop = Some(crate::prefs::Drop::Accent); s.prefs.set.accent_color = "#4FA3E0".into(); s.prefs.mix = [0.57, 0.65, 0.88] }
fn set_press(s: &mut Carbon) { set_keys(s); s.prefs.record = Some(0); s.prefs.refused = Some((1, "Ctrl+Alt+X is taken by another app".into())) }
fn set_new(s: &mut Carbon) {
    settings(s, crate::prefs::Page::About);
    s.prefs.checked = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).and_then(|d| d.and_hms_opt(18, 40, 0));
    s.prefs.update = crate::prefs::Update::Found(carbon_engine::system::Release { version: "1.0.1".into(), url: String::new(), signature: String::new(), notes: ["Drag text into terminals, coding agents and editors", "Open the overlay at the center, caret or pointer", "Web search bars no longer stay highlighted after a paste", "The overlay closes cleanly after every drop"].map(String::from).into() });
}
fn set_latest(s: &mut Carbon) { set_new(s); s.prefs.update = crate::prefs::Update::Latest }
fn asking(s: &mut Carbon) {
    base(s);
    let ask = |n: &str, d: Option<&str>, o: &[&str]| carbon_engine::template::Ask { name: n.into(), default: d.map(String::from), options: o.iter().map(|x| x.to_string()).collect() };
    s.asking = Some(crate::ask::Asking::new(vec![ask("Name", Some("Alex"), &[]), ask("Tone", None, &["Warm", "Plain", "Formal"])], None));
}
fn help(s: &mut Carbon) { base(s); s.overlay.help = true; s.overlay.help_held = true; s.search(At::Overlay, "type:link,text rune") }
fn lib_help(s: &mut Carbon) { library(s); s.lib.pane.help = true; s.lib.pane.help_held = true }
fn close(s: &mut Carbon) { base(s); s.search(At::Overlay, "libary") }
fn rename(s: &mut Carbon) { base(s); s.overlay.sel = 2; let c = &s.clips[2]; let mut name = rune::TextEdit::new(&c.title); (name.focus, name.focused) = (c.title.len(), true); let d = crate::features::RenameDraft { id: c.id.clone(), name, auto: c.auto.clone() }; s.open(At::Overlay, Sheet::Rename(d)) }
fn undone(s: &mut Carbon) { base(s); s.tell_for("Deleted".into(), 6000, true) }
fn typing(s: &mut Carbon) { base(s); s.typing = Some(crate::features::Progress::new(412, 1200)) }
fn set_types(s: &mut Carbon) { set_disk(s); s.prefs.set.retention_by_type.extend([("image".to_owned(), 14), ("link".to_owned(), 0)]) }
fn set_kinds(s: &mut Carbon) { set_types(s); s.prefs.drop = Some(crate::prefs::Drop::Types) }
fn snip_tags(s: &mut Carbon) { snippet(s); s.snips[0].tags = vec!["email".into(), "work".into()]; if let Sheet::Snippet(d) = &mut s.sheet { d.pop = crate::sheets::Pop::Tags } }
fn snip_icons(s: &mut Carbon) { snippet(s); if let Sheet::Snippet(d) = &mut s.sheet { d.pop = crate::sheets::Pop::Icons } }
fn snip_menu(s: &mut Carbon) { snippet(s); if let Sheet::Snippet(d) = &mut s.sheet { d.menu = Some(1) } }
fn snip_more(s: &mut Carbon) { snippet(s); if let Sheet::Snippet(d) = &mut s.sheet { (d.menu, d.all) = (Some(1), true) } }
fn lib_zoom(s: &mut Carbon) { library(s); s.lib.zoom = Some(crate::library::Zoom { scale: 1.5, at: [0.4, 0.4] }) }
fn lib_wide_open(s: &mut Carbon) { library(s); s.lib.side = false }
fn lib_delete(s: &mut Carbon) { library(s); (s.lib.col_menu, s.lib.sure, s.paused) = (Some(("d".into(), 540.0)), true, true) }
fn lib_dark_text(s: &mut Carbon) { library(s); s.lib.pane.sel = 2; s.lib.clips[2].body = "## Release notes\n\n- **Faster** search\n- `Ctrl+K` opens actions\n\n> Nothing leaves this PC.".into() }
fn from(s: &mut Carbon) { base(s); s.overlay.only = Some("figma".into()) }
fn more(s: &mut Carbon) { base(s); s.overlay.sel = 2; s.overlay.menu = Some(0); s.overlay.menu_page = crate::model::Menu::More }
fn formats(s: &mut Carbon) { base(s); s.overlay.sel = 2; s.overlay.menu = Some(1); s.overlay.menu_page = crate::model::Menu::Formats }
fn stack(s: &mut Carbon) { base(s); queue(s); s.overlay.stack = true; s.overlay.stack_over = Some(1) }
fn actions(s: &mut Carbon) { base(s); s.overlay.sel = 2; s.overlay.menu = Some(0) }
fn snippets(s: &mut Carbon) { base(s); s.show_tab(At::Overlay, Tab::Snippets); s.overlay.sel = 1; s.overlay.target = "Outlook".into() }
fn collection(s: &mut Carbon) { base(s); s.overlay.sel = 2; s.open(At::Overlay, Sheet::Collection(crate::sheets::CollectionDraft::travel())) }
fn snippet(s: &mut Carbon) { base(s); let mut d = crate::sheets::SnippetDraft::from_clip("Overlay first, then the library", &format!("{{date}}: {NOTE}\n\n"), "slack"); d.tags = vec!["rune".into()]; s.open(At::Overlay, Sheet::Snippet(d)) }

fn lib_read(s: &mut Carbon) { library(s); reading(s, At::Library) }
fn read(s: &mut Carbon) { base(s); reading(s, At::Overlay) }
fn reading(s: &mut Carbon, at: At) {
    let mut d = crate::reader::ReadDraft::new(&s.clips(at)[0], s.clips(at)[0].picture.clone());
    (d.text, d.busy) = (rune::TextEdit::new("Liquid metal study, take 4\nExposure 1/60, light from the left\n\nKeep the highlight on the ridge."), false);
    s.open(at, Sheet::Read(d));
}
fn mark_times(s: &mut Carbon, at: At) {
    // The titles are the ids here.
    let (now, ids) = (s.now(), s.clips(at).iter().map(|c| c.id.clone()).collect::<Vec<_>>());
    for (n, mins, rang) in [(1, -52, true), (2, 908, false), (5, 95, false), (7, 6000, false)] { s.reminders.insert(ids[n].clone(), (now + chrono::Duration::minutes(mins), rang)); }
    s.refresh();
}
fn remind(s: &mut Carbon) { base(s); mark_times(s, At::Overlay); s.overlay.sel = 2; s.clips[2].facts = vec![("Source", "Slack".into()), ("Length", "93 characters".into()), ("Copied", "Today, 6:40 PM".into())]; (s.overlay.menu, s.overlay.menu_page) = (Some(1), crate::model::Menu::Remind) }
fn remind_due(s: &mut Carbon) { base(s); mark_times(s, At::Overlay); s.overlay.sel = 1; s.clips[1].facts = vec![("Source", "Microsoft Edge".into()), ("Type", "Link".into()), ("Copied", "Today, 6:48 PM".into())] }
fn remind_pick(s: &mut Carbon) { base(s); mark_times(s, At::Overlay); s.overlay.sel = 2; let mut text = rune::TextEdit::new("friday 9am"); (text.focus, text.anchor, text.focused) = (10, 10, true); let id = s.clips[2].id.clone(); s.open(At::Overlay, Sheet::Remind(crate::remind::RemindDraft { id, text })) }
fn lib_remind(s: &mut Carbon) { library(s); mark_times(s, At::Library); s.lib.view = View::Reminders; s.lib.clips = crate::remind::sorted(&s.lib.clips, &s.reminders, s.now()); s.refresh() }
fn quarters(s: &mut Carbon, at: At) {
    let cells = [["Region", "Q1", "Q2", "Q3", "Total"], ["North", "1,204", "1,388", "1,410", "4,002"], ["South", "986", "1,022", "940", "2,948"], ["East", "2,310", "2,275", "2,498", "7,083"], ["West", "745", "801", "866", "2,412"], ["Online", "3,118", "3,402", "3,977", "10,497"]].map(|r| r.map(String::from).to_vec()).to_vec();
    let c = &s.clips(at)[0];
    let d = crate::grid::TableDraft::new(c, c.picture.clone(), Some(&carbon_engine::table::Table { cells }));
    s.open(at, Sheet::Table(d));
}
fn table(s: &mut Carbon) { base(s); s.overlay.target = "Excel".into(); quarters(s, At::Overlay) }
fn table_edit(s: &mut Carbon) { table(s); if let Sheet::Table(d) = &mut s.sheet { d.on = Some((2, 1)); d.text = rune::TextEdit::new("986"); d.text.focused = true } }
fn table_wait(s: &mut Carbon) { table(s); if let Sheet::Table(d) = &mut s.sheet { d.busy = true } }
fn table_none(s: &mut Carbon) { table(s); if let Sheet::Table(d) = &mut s.sheet { d.why = Some("Carbon can’t make out a table in this picture.".into()) } }
fn lib_table(s: &mut Carbon) { library(s); quarters(s, At::Library) }
fn lib_consent(s: &mut Carbon) { lib_snippets(s); (s.at, s.consent) = (At::Library, true) }
fn set_consent(s: &mut Carbon) { set_acts(s); s.prefs.consent = true }
fn set_find(s: &mut Carbon) { settings(s, crate::prefs::Page::Rules); s.prefs.query = rune::TextEdit::new("skip"); s.prefs.typing = true }
fn lib_choose(s: &mut Carbon) { lib_locked(s); s.lib.view = View::Collection("d".into()); s.lib.gate = crate::library::Gate::Choose { recovery: None, change: false, first: None } }
fn lib_found(s: &mut Carbon) { library(s); s.lib.clips[2].body = "Overlay first, then the library. The overlay keeps its size, and the library opens where it was left.\n\nKeep both windows warm so the shortcut never waits on a frame. The library reads the same list as the overlay.".into(); s.lib.clips[2].facts = s.lib.clips[4].facts.clone(); s.search(At::Library, "library") }
/// A first day with the app over a black window: hardly any clips, and nothing behind the glass.
fn inside(c: &mut Clip) {
    (c.kind, c.title, c.body, c.has_text) = (Kind::Link, "shop.example/boots".into(), "https://shop.example/boots?id=42&size=9&color=brown#reviews".into(), true);
    (c.picture, c.html, c.facts) = (None, None, vec![("Source", "Microsoft Edge".into()), ("Type", "Link".into()), ("Length", "57 characters".into()), ("Copied", "Today, 6:48 PM".into())]);
}
fn inspect(s: &mut Carbon) { base(s); inside(&mut s.clips[1]); s.overlay.sel = 1; s.clips[2].favorite = true; s.inspect = Some(s.clips[1].id.clone()) }
fn lib_inspect(s: &mut Carbon) { library(s); inside(&mut s.lib.clips[1]); s.at = At::Library; s.lib.pane.sel = 1; s.lib.clips[2].favorite = true; s.inspect = Some(s.lib.clips[1].id.clone()) }
fn lib_few(s: &mut Carbon) { library(s); s.wall = None; s.lib.clips.truncate(2); s.lib.pane.sel = 1; s.collections.clear(); s.lib.stats = Some(carbon_engine::db::DbStats { total_items: 2, image_count: 1, link_count: 1, text_count: 0, code_count: 0, rich_text_count: 0, file_count: 0, email_count: 0, color_count: 0, ..s.lib.stats.take().unwrap() }) }

macro_rules! scenes { ($($f:ident),*) => { &[$(
    (concat!(stringify!($f), "-solid"), |s| $f(s)),
    (concat!(stringify!($f), "-glass"), |s| { $f(s); s.look.glass = true }),
    (concat!(stringify!($f), "-light"), |s| { $f(s); light(s) }),
    (concat!(stringify!($f), "-light-glass"), |s| { $f(s); light(s); s.look.glass = true })
),*] } }
fn light(s: &mut Carbon) {
    s.look.light = true;
    s.prefs.set.theme = "light".into();
    s.wall = s.pics.load(include_bytes!("../assets/demo/wall-light.jpg"));
    if let Some(w) = &s.wall { w.wait().ok(); }
}
pub const SCENES: &[(&str, fn(&mut Carbon))] = scenes!(remind, remind_due, remind_pick, lib_remind, table, table_edit, table_wait, table_none, lib_table, more, lib_log, lib_session, lib_begin, log, set_fits, set_agents, help, lib_help, close, rename, undone, typing, set_types, set_kinds, deck, lib_deck, folded, set_size, inspect, lib_inspect, read, lib_read, lib_consent, set_consent, set_find, lib_choose, lib_found, lib_few, base, search, actions, snippets, collection, snippet, library, lib_code, lib_snippets, lib_locked, lib_narrow, lib_wide, lib_snippet, lib_collection, lib_menu, lib_from, lib_many, lib_actions, lib_stack, from, formats, stack, set_look, set_keys, set_acts, set_rules, set_private, set_disk, set_drop, set_mix, set_press, set_new, set_latest, asking, snip_tags, snip_icons, snip_menu, snip_more, lib_zoom, lib_wide_open, lib_delete, lib_dark_text, masked, unmasked, lib_masked);
