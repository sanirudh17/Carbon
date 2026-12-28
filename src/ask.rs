//! The small window that asks for a snippet's `{argument}` values, all of them at once.
use crate::app::Carbon;
use crate::ui::{self, BODY, BODY_M, Behind, LABEL, hrow, sans, t};
use carbon_engine::template::Ask;
use rune::{Color, Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, text_input};
use std::collections::HashMap;
use std::sync::mpsc::Sender;

pub const W: f32 = 360.0;
type Answer = Sender<Option<HashMap<String, String>>>;
pub struct Asking { pub asks: Vec<Ask>, pub fields: Vec<TextEdit>, pub at: usize, pub answer: Option<Answer>, pub window: Option<rune::WindowHandle> }
impl Asking {
    pub fn new(asks: Vec<Ask>, answer: Option<Answer>) -> Self {
        let fields = asks.iter().enumerate().map(|(n, a)| {
            let first = a.default.clone().or_else(|| a.options.first().cloned()).unwrap_or_default();
            let mut e = TextEdit::new(&first);
            // Selected, so typing replaces it.
            (e.anchor, e.focus) = (0, first.len());
            e.focused = n == 0 && a.options.is_empty();
            e
        }).collect();
        Asking { asks, fields, at: 0, answer, window: None }
    }
    pub fn height(&self) -> f32 { 12.0 + self.asks.len() as f32 * 66.0 + ui::FOOT }
}
/// An empty field falls back to the default, as in Carbon 0.1.
fn values(a: &Asking) -> HashMap<String, String> {
    a.asks.iter().zip(&a.fields).map(|(x, f)| (x.name.clone(), if f.text.trim().is_empty() { x.default.clone().unwrap_or_default() } else { f.text.clone() })).collect()
}

impl Carbon {
    pub fn ask(&mut self, asks: Vec<Ask>, answer: Answer) {
        self.answer(false);
        let Some(e) = &self.engine else { answer.send(None).ok(); return };
        let mut a = Asking::new(asks, Some(answer));
        let ([x, top, _], z) = (crate::overlay::MARGIN, self.size());
        let size = (W, a.height());
        let look = rune::WindowOptions::default().borderless(true).transparent(true).always_on_top(true).resizable(false).windows(|w| w.tool_window(true).undecorated_shadow(false).exclude_from_capture(crate::live::HIDDEN.load(std::sync::atomic::Ordering::SeqCst)));
        let spec = rune::SharedWindowSpec::new("ask", "Carbon", crate::live::outer(size, z), view).options(look).on_key(key)
            .on_close(|s: &mut Carbon, _| s.answer(false));
        let at = carbon_engine::place::origin("caret", (size.0 * z, size.1 * z), (x * z, top * z));
        let w = e.window.open_shared_window(spec);
        w.set_position(at);
        crate::live::settle(e.window.clone(), w.clone(), true, std::sync::Arc::new(crate::live::Gate::new(true)));
        a.window = Some(w);
        self.asking = Some(a);
    }
    /// Sends the values, or `None` when cancelled, and closes the window.
    pub fn answer(&mut self, ok: bool) {
        let Some(mut a) = self.asking.take() else { return };
        if let Some(w) = a.window.take() { w.close() }
        if let Some(to) = a.answer.take() { to.send(ok.then(|| values(&a))).ok(); }
    }
}
fn go_to(s: &mut Carbon, n: usize, tx: &mut Tx) {
    if let Some(a) = &mut s.asking { a.at = n; if let Some(f) = a.fields.get_mut(n) { (f.anchor, f.focus) = (0, f.text.len()) } }
    tx.focus(format!("ask-{n}"), false);
}
fn key(s: &mut Carbon, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(a) = &mut s.asking else { return false };
    let (n, count) = (a.at, a.asks.len());
    let pick = &a.asks[n].options;
    match e.key {
        Key::Escape => s.answer(false),
        Key::Enter if n + 1 < count => go_to(s, n + 1, tx),
        Key::Enter => s.answer(true),
        Key::Tab => go_to(s, if e.mods.shift { (n + count - 1) % count } else { (n + 1) % count }, tx),
        Key::Left | Key::Right if !pick.is_empty() => {
            let now = pick.iter().position(|x| *x == a.fields[n].text).unwrap_or(0);
            let to = if e.key == Key::Right { (now + 1) % pick.len() } else { (now + pick.len() - 1) % pick.len() };
            let to = pick[to].clone();
            a.fields[n].replace_text(to);
        }
        _ => return false,
    }
    true
}
pub fn view(s: &Carbon, cx: &mut Cx<Carbon>) -> El {
    ui::begin(s, cx);
    let [x, top, _] = crate::overlay::MARGIN;
    el().w_full().h_full().child(card(s, Behind::Desktop).absolute(x, top))
}
pub fn card(s: &Carbon, behind: Behind) -> El {
    let Some(a) = &s.asking else { return el() };
    let k = &s.theme();
    let rows = a.asks.iter().zip(&a.fields).enumerate().fold(col().pin(Some(14.0), Some(10.0), Some(14.0), None), |e, (n, (x, f))| {
        let here = a.at == n;
        let input = if x.options.is_empty() {
            hrow().h(32.0).w_full().px(10.0).radius(8.0).fill(k.fill).border(1.0, if here { k.edge } else { k.line })
                .child(text_input(f, sans(13.0, 400.0, 20.0)).key(format!("ask-{n}")).label(x.name.clone()).single_line().w_full().color(k.text).caret(k.accent, k.accent_wash)
                    .on_edit(move |s: &mut Carbon| { let a = s.asking.as_mut().expect("the window is open while it asks"); a.at = n; &mut a.fields[n] }).on_input_key(key))
        } else {
            col().key(format!("ask-{n}")).focusable(true).h(32.0).w_full().scroll(rune::ScrollSpec { stick_bottom: false }).child(x.options.iter().fold(rune::row().w_full().gap(6.0).flex_wrap(), |e, o| {
                let on = f.text == *o;
                let word = o.clone();
                e.child(hrow().key(format!("ask-{n}-{o}")).role("radio").label(o.clone()).h(30.0).px(12.0).radius(8.0).fill(if on { k.select } else { k.fill }).border(1.0, if on && here { k.edge } else { Color::TRANSPARENT })
                    .child(t(o.clone(), if on { BODY_M } else { BODY }, if on { k.text } else { k.text_2 }))
                    .on_press(move |s: &mut Carbon, tx: &mut Tx| { if let Some(a) = &mut s.asking { a.fields[n].replace_text(word.clone()) } go_to(s, n, tx) }))
            }))
        };
        e.child(col().w_full().h(66.0).child(hrow().h(24.0).child(t(x.name.clone(), LABEL, k.text_2))).child(input))
    });
    el().size(W, a.height()).radius(14.0).shadow_outside().box_shadow(ui::drop(24.0, 56.0, -12.0, k.shadow)).child(ui::surface(k, 14.0, k.sheet, behind)).child(rows)
        .child(crate::sheets::footer(k, "Insert", &["↵"], |s, _| s.answer(true), |s, _| s.answer(false)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_fields_use_the_default() {
        let ask = |n: &str, d: Option<&str>, o: &[&str]| Ask { name: n.into(), default: d.map(String::from), options: o.iter().map(|x| x.to_string()).collect() };
        let mut a = Asking::new(vec![ask("City", Some("Paris"), &[]), ask("Tone", None, &["Warm", "Plain"]), ask("Name", None, &[])], None);
        assert_eq!(a.fields.iter().map(|f| &*f.text).collect::<Vec<_>>(), ["Paris", "Warm", ""]);
        a.fields[0].replace_text(" ");
        let v = values(&a);
        assert_eq!((&*v["City"], &*v["Tone"], &*v["Name"]), ("Paris", "Warm", ""));
    }
}
