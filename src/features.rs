//! What a clip can do from its menu beyond being pasted: a name of its own, coming back after a delete,
//! its place in the history, a file, and being typed out.
use crate::app::{Carbon, Sheet};
use crate::icons as i;
use crate::library::View;
use crate::live::{Gate, HIDDEN, set_hold, settle, try_hold};
use crate::model::{At, Kind, Tab};
use crate::overlay::{MARGIN, Maybe};
use crate::theme::Theme;
use crate::ui::{self, BODY, BODY_S, Behind, HEAD, hrow, ic, sans, t};
use carbon_engine::{db::Deleted, paste, queue, typing::{self, Typed}};
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, text_input};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

// ---- A name ----

pub const RENAME: (f32, f32) = (380.0, 136.0);
pub struct RenameDraft { pub id: String, pub name: TextEdit, pub auto: String }

impl Carbon {
    pub fn rename(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        let mut name = TextEdit::new(&c.title);
        (name.anchor, name.focus, name.focused) = (0, c.title.len(), true);
        let d = RenameDraft { id: c.id.clone(), name, auto: c.auto.clone() };
        self.open(at, Sheet::Rename(d));
        tx.focus("rename-name", false);
    }
    /// An empty name, or the one it had by itself, leaves the clip without one.
    fn save_name(&mut self, tx: &mut Tx) {
        let Sheet::Rename(d) = &self.sheet else { return };
        let (id, name) = (d.id.clone(), d.name.text.split_whitespace().collect::<Vec<_>>().join(" "));
        let name = Some(name).filter(|n| !n.is_empty() && *n != d.auto);
        let at = self.sheet_at;
        self.close_sheet(tx);
        if let Some(Err(why)) = self.engine.as_ref().map(|e| e.db.rename_entry(&id, name.as_deref())) { return self.say(why, tx) }
        for c in self.clips.iter_mut().chain(&mut self.lib.clips).chain(self.lib.all.iter_mut().flatten()).filter(|c| c.id == id) {
            c.named = name.is_some();
            c.title = name.clone().unwrap_or_else(|| c.auto.clone());
            c.hay = format!("{}\n{}", ui::fold(&c.title), c.hay);
        }
        self.refresh();
        self.reload();
        self.select_clip(at, &id);
    }
}
pub fn rename_key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    match e.key { Key::Escape => s.close_sheet(tx), Key::Enter => s.save_name(tx), _ => return false }
    true
}
pub fn rename_view(k: &Theme, d: &RenameDraft) -> El {
    let field = hrow().h(32.0).w_full().px(10.0).radius(8.0).fill(k.fill).border(1.0, k.edge)
        .child(text_input(&d.name, sans(13.0, 400.0, 20.0)).key("rename-name").label("Name").single_line().w_full().color(k.text).placeholder(d.auto.clone(), k.text_3).caret(k.accent, k.accent_wash)
            .on_edit(|s: &mut Carbon| match &mut s.sheet { Sheet::Rename(d) => &mut d.name, _ => unreachable!("the field is only on screen with its sheet") }).on_input_key(rename_key));
    el().w_full().h_full().child(col().pin(Some(16.0), Some(12.0), Some(16.0), None).gap(8.0).child(t("Rename clip", HEAD, k.text)).child(field))
        .child(crate::sheets::footer(k, "Rename", &["↵"], |s, tx| s.save_name(tx), |s, tx| s.close_sheet(tx)))
}

// ---- Undo ----

/// How long a delete can be taken back.
const LATER: Duration = Duration::from_secs(600);
impl Carbon {
    pub fn remember(&mut self, gone: Deleted, words: String) {
        self.undo.push(gone);
        if self.undo.len() > 20 { self.undo.remove(0); }
        self.tell_for(words, 6000, true);
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(LATER + Duration::from_secs(1));
            window.update(|s: &mut Carbon, _: &mut Tx| s.undo.retain(|g| g.at.is_some_and(|a| a.elapsed() < LATER)));
        });
    }
    /// Brings back what was deleted last, stars, collections and all.
    pub fn undo_delete(&mut self, at: At, tx: &mut Tx) {
        let Some(mut gone) = self.undo.pop() else { return };
        let Some(db) = self.engine.as_ref().map(|e| e.db.clone()) else { return };
        match db.put_back(&mut gone) {
            Ok(0) => return self.say("It can’t be brought back any more".into(), tx),
            Ok(n) => self.say(if n == 1 { "Brought back".into() } else { format!("Brought back {n} clips") }, tx),
            Err(why) => { self.undo.push(gone); return self.say(why, tx) }
        }
        if gone.is_snippet() { carbon_engine::expansion::on_snippets_changed() }
        self.unpick(at);
        self.reload();
        let Some(id) = gone.ids.first() else { return };
        if gone.is_snippet() {
            let n = self.found(at).snips.iter().position(|n| self.snips[*n].id == *id);
            if let (Some(n), Tab::Snippets) = (n, self.pane(at).tab) { self.pane_mut(at).sel = n }
        } else if self.pane(at).tab == Tab::Clips { self.select_clip(at, id) }
        let sel = self.pane(at).sel;
        self.pane_mut(at).anchor = sel;
        tx.scroll_into_view(format!("row-{sel}"));
    }
}

// ---- Its place in the history ----

impl Carbon {
    /// Whether the list shows less than the whole history.
    pub fn strayed(&self, at: At) -> bool {
        let p = self.pane(at);
        p.tab == Tab::Clips && (!p.query.text.trim().is_empty() || p.filter.is_some() || p.only.is_some() || p.starred || (at == At::Library && self.lib.view != View::History))
    }
    /// Drops the search and shows the clip among those copied around the same time.
    pub fn jump(&mut self, at: At, tx: &mut Tx) {
        if !self.strayed(at) { return }
        let Some(id) = self.selected_clip(at).map(|c| c.id.clone()) else { return };
        if at == At::Library && self.lib.view != View::History {
            if self.lib.all.as_ref().is_some_and(|all| !all.iter().any(|c| c.id == id)) { return self.say("This clip isn’t in your history".into(), tx) }
            self.go(View::History, tx);
        }
        let p = self.pane_mut(at);
        p.query.replace_text("");
        (p.filter, p.only, p.starred, p.menu, p.picker, p.picked) = (None, None, false, None, None, vec![]);
        self.select_clip(at, &id);
        let sel = self.pane(at).sel;
        self.pane_mut(at).anchor = sel;
        tx.focus("query", false);
        tx.scroll_center(format!("row-{sel}"));
    }
}

// ---- A file ----

/// A name Windows takes: no signs it keeps for itself, not too long.
fn file_name(title: &str) -> String {
    let line = title.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let clean: String = line.trim_start_matches("https://").trim_start_matches("http://").chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let short: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    let short = short.trim_matches(|c: char| matches!(c, '.' | '…' | ',') || c.is_whitespace());
    let stem = short.split('.').next().unwrap_or_default().trim().to_ascii_lowercase();
    let taken = ["con", "prn", "aux", "nul"].contains(&&*stem) || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if short.is_empty() { "Clip".into() } else if taken { format!("Clip {short}") } else { short.to_owned() }
}
/// The file type of a piece of code, by what only that language writes. Plain text when nothing is certain.
fn code_ext(code: &str) -> (&'static str, &'static str) {
    let s = code.trim_start();
    let low = s[..s.floor_char_boundary(4000)].to_lowercase();
    let has = |all: &[&str]| all.iter().all(|x| low.contains(x));
    let starts = |any: &[&str]| any.iter().any(|x| low.starts_with(x));
    let line = |any: &[&str]| low.lines().any(|l| any.iter().any(|x| l.trim_start().starts_with(x)));
    if starts(&["<!doctype html", "<html"]) { return ("Web page", "html") }
    if starts(&["<svg"]) { return ("SVG picture", "svg") }
    if starts(&["<?xml"]) { return if has(&["<svg"]) { ("SVG picture", "svg") } else { ("XML", "xml") } }
    if starts(&["<?php"]) { return ("PHP", "php") }
    if starts(&["{", "["]) && serde_json::from_str::<serde_json::Value>(s).is_ok() { return ("JSON", "json") }
    if starts(&["#!"]) { let first = low.lines().next().unwrap_or_default(); return if first.contains("python") { ("Python", "py") } else if first.contains("node") { ("JavaScript", "js") } else { ("Shell script", "sh") } }
    if line(&["#include"]) { return if line(&["class ", "template", "namespace ", "using namespace", "std::"]) || has(&["std::"]) { ("C++", "cpp") } else { ("C", "c") } }
    if line(&["package "]) && line(&["func ", "import ("]) { return ("Go", "go") }
    if line(&["fn ", "pub fn ", "impl ", "pub struct ", "use std::", "use crate::", "#[derive"]) && has(&["{"]) { return ("Rust", "rs") }
    if line(&["using system", "namespace "]) && has(&["{"]) { return ("C#", "cs") }
    if has(&["public class "]) || has(&["system.out."]) || line(&["import java"]) { return ("Java", "java") }
    if line(&["param(", "write-host", "get-", "set-", "new-item", "$env:"]) { return ("PowerShell", "ps1") }
    if low.lines().any(|l| { let l = l.trim_start(); (l.starts_with("def ") || l.starts_with("class ")) && l.trim_end().ends_with(':') }) || (line(&["import ", "from "]) && !has(&[";"]) && !has(&["from '"]) && !has(&["from \""])) { return ("Python", "py") }
    if line(&["select ", "insert into", "create table", "update ", "delete from", "alter table"]) && !has(&["=>"]) { return ("SQL", "sql") }
    if line(&["interface ", "export interface ", "type ", "export type ", "enum "]) || [": string", ": number", ": boolean"].iter().any(|x| low.contains(x)) { return ("TypeScript", "ts") }
    if line(&["const ", "let ", "var ", "function ", "export ", "import ", "async function "]) || has(&["=>"]) || has(&["console.log"]) { return ("JavaScript", "js") }
    if low.lines().any(|l| l.trim_end().ends_with('{') && l.trim_start().starts_with(['.', '#', '@', ':', '*']) || l.trim_start().starts_with("body {")) && has(&[":", ";", "}"]) { return ("Style sheet", "css") }
    if starts(&["<"]) && has(&["</"]) { return ("Web page", "html") }
    ("Text", "txt")
}
impl Carbon {
    pub fn save_file(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        if c.secret { return self.say("Secrets can’t be saved as files".into(), tx) }
        let (kind, name, picture) = (c.kind, file_name(&c.title), c.file.clone());
        if kind == Kind::File || !(c.has_text || (kind == Kind::Image && picture.is_some())) { return self.say("There is nothing in this clip to save".into(), tx) }
        let Some(e) = &self.engine else { return };
        let Some(item) = e.db.get_entry_by_id(&c.id).ok().flatten() else { return self.reload() };
        let window = e.window.clone();
        // One dialog at a time. Until it closes, Carbon stays where it is.
        if try_hold() { return }
        std::thread::spawn(move || {
            let text = item.text_content.unwrap_or_default();
            let html = item.html_content.filter(|h| kind == Kind::Rich && !h.trim().is_empty());
            let picture = picture.filter(|_| kind == Kind::Image);
            let (what, ext) = match (&picture, &html) {
                (Some(p), _) => ("Image".to_owned(), p.extension().and_then(|x| x.to_str()).unwrap_or("png").to_lowercase()),
                (_, Some(_)) => ("Web page|html;Text|txt".into(), "html".into()),
                _ if kind == Kind::Code => { let (what, ext) = code_ext(&text); (if ext == "txt" { what.into() } else { format!("{what}|{ext};Text|txt") }, ext.into()) }
                _ => ("Text".into(), "txt".to_owned()),
            };
            let to = carbon_engine::system::ask_file(true, "Save clip", &format!("{name}.{ext}"), &what, &ext);
            let done = to.map(|to| {
                let page = to.extension().is_some_and(|x| x.eq_ignore_ascii_case("html") || x.eq_ignore_ascii_case("htm"));
                let wrote = match (&picture, &html) {
                    (Some(p), _) => std::fs::copy(p, &to).map(|_| ()),
                    // Without this a browser guesses the letters wrong.
                    (_, Some(h)) if page => std::fs::write(&to, if h.to_lowercase().contains("<meta charset") { h.clone() } else { format!("<!doctype html>\n<meta charset=\"utf-8\">\n{h}") }),
                    _ => std::fs::write(&to, &text),
                };
                let file = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match wrote { Ok(()) => format!("Saved {file}"), Err(e) => format!("{file} couldn’t be saved: {e}") }
            });
            set_hold(false);
            window.update(move |s: &mut Carbon, tx: &mut Tx| { if let Some(words) = done { s.say(words, tx) } tx.focus("query", false) });
        });
    }
}

// ---- Typed out ----

/// How a clip that is being typed is getting on.
pub struct Progress { pub at: usize, pub all: usize, pub end: Option<String>, n: u64, pub window: Option<rune::WindowHandle> }
impl Progress { pub fn new(at: usize, all: usize) -> Self { Progress { at, all, end: None, n: 0, window: None } } }
pub const TYPING: (f32, f32) = (264.0, 36.0);
/// Shorter ones are done before there is anything to see.
const LONG: usize = 160;

impl Carbon {
    /// Says so when Windows won't let Carbon type into the app in front.
    fn refused(&mut self, tx: &mut Tx) -> bool {
        let Some(target) = paste::peek_target_hwnd().filter(|t| paste::target_needs_elevation_fallback(*t)) else { return false };
        let name = paste::describe_target(target).unwrap_or_else(|| "This app".into());
        self.say(format!("{name} runs as administrator, so Carbon can’t type there"), tx);
        true
    }
    pub fn type_out(&mut self, at: At, tx: &mut Tx) {
        let Some(c) = self.selected_clip(at) else { return };
        let (id, text) = (c.id.clone(), c.has_text);
        let read = c.ocr.clone().filter(|x| !x.trim().is_empty()).or_else(|| c.qr.clone());
        let Some((db, set, window)) = self.engine.as_ref().map(|e| (e.db.clone(), e.settings.get(), e.window.clone())) else { return };
        // The clip itself, as a hidden secret shows only dots here.
        let words = if text { db.get_entry_by_id(&id).ok().flatten().and_then(|x| x.text_content) } else { read };
        let Some(words) = words.filter(|w| !w.trim().is_empty()) else { return self.say("Only text can be typed".into(), tx) };
        if words.chars().count() > typing::MOST { return self.say("This clip is too long to type out".into(), tx) }
        if typing::active() || self.refused(tx) { return }
        if let Some((exe, _)) = paste::target_kind() { db.pasted_into(&id, &exe).ok(); }
        self.put_away(at, tx);
        queue::remove(&id);
        if set.move_to_top_on_paste { db.bump_entry(&id).ok(); }
        typing::start(words, 0, move |how| { window.update(move |s: &mut Carbon, _: &mut Tx| s.typed(how)); });
        self.reload();
    }
    pub fn type_snippet(&mut self, at: At, id: String, body: String, tx: &mut Tx) {
        let Some((db, window)) = self.engine.as_ref().map(|e| (e.db.clone(), e.window.clone())) else { return };
        if typing::active() || self.refused(tx) { return }
        self.put_away(at, tx);
        std::thread::spawn(move || {
            let (recents, all) = (db.get_recent_clip_texts(20).unwrap_or_default(), db.list_snippets().unwrap_or_default());
            let selection = paste::get_selected_text_snapshot();
            let Ok((text, cursor)) = carbon_engine::expansion::expand_snippet(&body, &recents, selection.as_deref(), &all, carbon_engine::expansion::ask) else { return };
            let back = cursor.map_or(0, |n| text.replace("\r\n", "\n").chars().count().saturating_sub(n));
            db.record_snippet_use(&id).ok();
            typing::start(text, back, move |how| { window.update(move |s: &mut Carbon, _: &mut Tx| s.typed(how)); });
        });
    }
    pub fn typed(&mut self, how: Typed) {
        let end = match how {
            Typed::At(at, all) => {
                if all < LONG { return }
                match &mut self.typing { Some(p) if p.end.is_none() => p.at = at, _ => { self.typing_gone(); self.typing = Some(Progress::new(at, all)); self.show_typing() } }
                return;
            }
            Typed::Done => return self.typing_gone(),
            Typed::Stopped(at, all) => format!("Stopped at {} of {}", crate::live::grouped(at as u64), crate::live::grouped(all as u64)),
            Typed::Failed(why) => why,
        };
        self.notes += 1;
        let n = self.notes;
        let p = self.typing.get_or_insert_with(|| Progress::new(0, 0));
        (p.end, p.n) = (Some(end), n);
        if p.window.is_none() { self.show_typing() }
        let Some(window) = self.engine.as_ref().map(|e| e.window.clone()) else { return };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(3200));
            window.update(move |s: &mut Carbon, _: &mut Tx| if s.typing.as_ref().is_some_and(|p| p.end.is_some() && p.n == n) { s.typing_gone() });
        });
    }
    fn typing_gone(&mut self) { if let Some(w) = self.typing.take().and_then(|p| p.window) { w.close() } }
    /// Low on the screen, over everything, and never with the keyboard.
    fn show_typing(&mut self) {
        let z = self.size();
        let Some(e) = &self.engine else { return };
        let look = rune::WindowOptions::default().borderless(true).transparent(true).always_on_top(true).resizable(false)
            .windows(|w| w.tool_window(true).no_activate(true).undecorated_shadow(false).exclude_from_capture(HIDDEN.load(Ordering::SeqCst)));
        let w = e.window.open_shared_window(rune::SharedWindowSpec::new("typing", "Carbon", crate::live::outer(TYPING, z), typing_view).options(look));
        w.set_position(carbon_engine::place::low((TYPING.0 * z, TYPING.1 * z), (MARGIN[0] * z, MARGIN[1] * z)));
        settle(e.window.clone(), w.clone(), false, std::sync::Arc::new(Gate::new(true)));
        if let Some(p) = &mut self.typing { p.window = Some(w) }
    }
}
pub fn typing_view(s: &Carbon, cx: &mut Cx<Carbon>) -> El {
    ui::begin(s, cx);
    el().w_full().h_full().child(typing_card(s, Behind::Desktop).absolute(MARGIN[0], MARGIN[1]))
}
pub fn typing_card(s: &Carbon, behind: Behind) -> El {
    let Some(p) = &s.typing else { return el() };
    let k = &s.theme();
    let (w, h) = TYPING;
    let done = p.at as f32 / p.all.max(1) as f32;
    let row = hrow().pin(Some(12.0), Some(0.0), Some(8.0), Some(0.0)).gap(9.0).child(ic(&i::KEYBOARD, ui::fit(h, 14.0), k.text_2));
    let row = match &p.end {
        Some(words) => row.child(t(words.clone(), BODY, k.text).truncate().grow(1.0).min_w(0.0)),
        None => row.child(t("Typing", BODY_S, k.text)).child(t(format!("{}%", (done * 100.0) as u32), rune::TextStyle { weight: 400.0, ..ui::mono(12.0, 20.0) }, k.text_2).grow(1.0)).child(t("Stop", BODY, k.text_2)).child(ui::key(k, "Esc", false)),
    };
    el().key("typing").role("status").size(w, h).radius(12.0).shadow_outside().box_shadow(ui::drop(14.0, 32.0, -10.0, k.shadow)).child(ui::surface(k, 12.0, k.sheet, behind)).child(row)
        .maybe(p.end.is_none().then_some(()), |e, _| e.child(el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0)).clip_rounded(11.0).child(el().pin(Some(0.0), None, None, Some(0.0)).h(2.0).w((w - 2.0) * done).fill(k.accent))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_windows_takes() {
        for (title, name) in [("Notes: a/b?", "Notes a b"), ("https://x.dev/a?b=1", "x.dev a b=1"), ("  \n ", "Clip"), ("...", "Clip"), ("Cut short, …", "Cut short"), ("con", "Clip con"), ("LPT1.txt", "Clip LPT1.txt"), ("Two\nlines", "Two"), ("Ünïcode 😀", "Ünïcode 😀")] { assert_eq!(file_name(title), name) }
        assert!(file_name(&"long ".repeat(80)).chars().count() <= 60);
    }
    #[test]
    fn code_is_saved_as_what_it_is() {
        for (code, ext) in [("fn main() { println!(\"a\"); }", "rs"), ("def a(x):\n    return x", "py"), ("{\"a\": [1, 2]}", "json"), ("const a = () => 1;", "js"), ("interface A { b: string }", "ts"), ("SELECT * FROM a WHERE b = 1", "sql"),
            ("<!DOCTYPE html><html></html>", "html"), ("#include <stdio.h>\nint main() {}", "c"), ("#!/bin/bash\nls", "sh"), (".a {\n  color: red;\n}", "css"), ("package main\nfunc main() {}", "go"), ("Get-ChildItem | Select Name", "ps1"), ("just words", "txt")] { assert_eq!(code_ext(code).1, ext, "{code}") }
    }
    #[test]
    fn a_long_clip_shows_how_far_it_is() {
        let mut s = Carbon::new();
        s.typed(Typed::At(0, 50));
        assert!(s.typing.is_none(), "short ones just happen");
        s.typed(Typed::At(0, 1000));
        s.typed(Typed::At(400, 1000));
        assert_eq!(s.typing.as_ref().map(|p| (p.at, p.all)), Some((400, 1000)));
        s.typed(Typed::Stopped(412, 1000));
        assert!(s.typing.as_ref().unwrap().end.as_ref().unwrap().contains("412"));
        s.typed(Typed::Done);
        assert!(s.typing.is_none());
    }
}
