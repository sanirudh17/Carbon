//! Formatted text drawn as it was copied: its headings, lists, tables, quotes and pictures, on the
//! ground it came with. Colours that would be hard to read there are moved until they aren't.
use crate::theme::Theme;
use crate::ui::{self, hrow, mono, sans, t};
use carbon_engine::rich::{Block, Cell, Doc, Rgba, Words};
use rune::{Color, El, Link, LinkPaint, Pixels, Span, SurfaceFit, col, el, text};

/// Size and line height of ordinary words.
const SIZE: f32 = 13.0;

fn paint([r, g, b, a]: Rgba) -> Color { Color::srgb_u8(r, g, b).alpha(f32::from(a) / 255.0) }
fn over([r, g, b, a]: Rgba, under: [u8; 3]) -> [u8; 3] {
    let mix = |x: u8, u: u8| ((u32::from(x) * u32::from(a) + u32::from(u) * (255 - u32::from(a))) / 255) as u8;
    [mix(r, under[0]), mix(g, under[1]), mix(b, under[2])]
}
fn light([r, g, b]: [u8; 3]) -> f32 {
    let f = |v: u8| { let s = f32::from(v) / 255.0; if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 { let (x, y) = (light(a), light(b)); (x.max(y) + 0.05) / (x.min(y) + 0.05) }
/// The colour itself, or the nearest one toward black or white that reads on `ground`.
pub fn readable(ink: [u8; 3], ground: [u8; 3]) -> [u8; 3] {
    let to = if light(ground) > 0.18 { 0.0 } else { 255.0 };
    (0..=10).map(|n| ink.map(|v| (f32::from(v) + (to - f32::from(v)) * n as f32 / 10.0).round() as u8)).find(|c| contrast(*c, ground) >= 4.5).unwrap_or([to as u8; 3])
}

struct Pen<'a> { s: &'a crate::app::Carbon, k: &'a Theme, q: &'a str, small: bool, next: std::cell::Cell<usize> }
#[derive(Clone, Copy)]
struct On { ground: [u8; 3], own: bool }

impl Pen<'_> {
    fn ink(&self, on: On) -> Color { if on.own { if light(on.ground) > 0.18 { Color::srgb_u8(28, 28, 30) } else { Color::srgb_u8(236, 236, 238) } } else { self.k.text } }
    fn faint(&self, on: On) -> Color { self.ink(on).alpha(0.14) }

    fn words(&self, w: &Words, on: On, quiet: bool) -> El {
        let main = w.runs.iter().max_by_key(|r| r.to - r.from).map_or(1.0, |r| r.style.size);
        let least = [1.0, 1.4, 1.25, 1.12, 1.04, 1.0, 1.0][w.level.min(6) as usize];
        let scale = main.max(least).min(if self.small { 1.5 } else { 1.75 });
        let size = (SIZE * scale * 2.0).round() / 2.0;
        let line = (size * if scale > 1.1 { 1.32 } else { 1.62 }).round();
        let ink = self.ink(on);
        let mut e = text(w.text.clone()).font(sans(size, if w.level > 0 { 600.0 } else { 400.0 }, line)).color(if quiet { ink.alpha(0.78) } else { ink }).w_full().wrap().selectable(true);
        let mut spans = Vec::with_capacity(w.runs.len());
        for (n, r) in w.runs.iter().enumerate() {
            let s = &r.style;
            let mut x = Span::new(r.from, r.to);
            let mark = s.mark.filter(|m| over(*m, on.ground) != on.ground);
            let ground = mark.map_or(on.ground, |m| over(m, on.ground));
            if s.bold && w.level == 0 { x = x.weight(600.0) }
            if s.italic { x = x.italic() }
            if s.mono { x = x.mono().size(size * 0.92); if mark.is_none() { x = x.bg(self.faint(on), 3.0) } }
            if (s.size / main - 1.0).abs() > 0.12 && !s.mono { x = x.size((size * (s.size / main).clamp(0.75, 1.5) * 2.0).round() / 2.0) }
            if let Some(m) = mark { x = x.bg(paint(m), 2.0) }
            let own = s.ink.map(|i| readable(over(i, ground), ground));
            let c = match own { Some([r, g, b]) => Some(Color::srgb_u8(r, g, b)), None if mark.is_some() => { let [r, g, b] = readable(if light(ground) > 0.18 { [28; 3] } else { [236; 3] }, ground); Some(Color::srgb_u8(r, g, b)) } None => None };
            if let Some(c) = c { x = x.color(c) }
            if s.under || s.link.is_some() { x = x.underline(c.unwrap_or(ink).alpha(if s.link.is_some() && !s.under { 0.42 } else { 0.9 })) }
            spans.push(x);
            if s.strike { e = e.strike(r.from, r.to, None) }
            if let Some(to) = &s.link { e = e.link(Link::new(r.from..r.to, format!("link-{}-{n}", self.next.get())).href(to.clone()).help(to.clone()).hover(LinkPaint::new().underline(c.unwrap_or(ink)))) }
        }
        self.next.set(self.next.get() + 1);
        if w.centred { e = e.align(rune::Align::Center) }
        e.spans(spans).text_highlights(ui::marks(self.k, &w.text, self.q))
    }

    fn picture(&self, src: &str, alt: &str, size: Option<(f32, f32)>, on: On) -> El {
        let seen = self.s.pics.web(src);
        if let Some(Some((img, (w, h)))) = &seen {
            // As wide as it was on the page, never wider than there is room for.
            let (w, h) = (*w as f32, *h as f32);
            let wide = size.map_or(w, |s| s.0).max(1.0);
            return el().w_full().max_w(wide).aspect_ratio(w / h).radius(if wide > 40.0 { 8.0 } else { 0.0 }).pixels_fit(img, SurfaceFit::Fit).label(alt.to_owned());
        }
        let ratio = size.map_or(16.0 / 9.0, |(w, h)| (w / h.max(1.0)).clamp(0.4, 5.0));
        let e = hrow().w_full().max_w(size.map_or(f32::MAX, |s| s.0.max(28.0))).radius(8.0).fill(self.faint(on).alpha(0.07)).justify_center().gap(7.0);
        if seen.is_none() { return e.aspect_ratio(ratio) }
        // It couldn't be had: what it showed, in words.
        let words = if alt.trim().is_empty() { "Picture".to_owned() } else { alt.chars().take(160).collect() };
        e.min_h(32.0).px(10.0).py(6.0).justify_start().child(ui::ic(&crate::icons::IMAGE02, 13.0, self.ink(on).alpha(0.55))).child(t(words, sans(12.0, 400.0, 18.0), self.ink(on).alpha(0.6)).min_w(0.0).shrink().wrap())
    }

    fn table(&self, rows: &[Vec<Cell>], on: On) -> El {
        let n = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        fn long(b: &[Block]) -> usize { let d = Doc { ground: None, blocks: b.to_vec() }; d.text().lines().map(|l| l.chars().count()).max().unwrap_or(0) }
        let mut wide = vec![4.0f32; n];
        for r in rows.iter().take(60) { for (at, c) in r.iter().enumerate() { wide[at] = wide[at].max((long(&c.blocks).min(60) as f32).sqrt() * 2.6) } }
        let sum: f32 = wide.iter().sum();
        let line = self.faint(on);
        let body = rows.iter().enumerate().fold(col().w_full().min_w(n as f32 * 78.0).radius(8.0).border(1.0, line).clip_rounded(8.0), |e, (y, r)| {
            let cells = (0..n).fold(rune::row().w_full(), |e, at| {
                let Some(c) = r.get(at) else { return e.child(el().w_frac(wide[at] / sum)) };
                let here = c.ground.map_or(on, |g| On { ground: over(g, on.ground), own: true });
                let mut x = self.stack(&c.blocks, here, false, 4.0).w_frac(wide[at] / sum).px(9.0).py(6.0).border_sides([0.0, if at + 1 < n { 1.0 } else { 0.0 }, 0.0, 0.0], line);
                if let Some(g) = c.ground { x = x.fill(paint(g)) } else if c.head { x = x.fill(line.alpha(0.06)) }
                e.child(x)
            });
            e.child(cells.border_sides([if y > 0 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0], line))
        });
        // Many columns slide sideways rather than squeeze.
        if n > 4 { el().key(format!("table-{}", self.next.replace(self.next.get() + 1))).w_full().scroll_x().child(body) } else { body }
    }

    fn block(&self, b: &Block, on: On, quiet: bool) -> El {
        match b {
            Block::Words(w) => self.words(w, on, quiet),
            Block::Code(c) => el().w_full().radius(8.0).fill(self.faint(on).alpha(0.07)).px(11.0).py(9.0).child(text(c.clone()).font(mono(12.0, 19.0)).color(self.ink(on)).w_full().wrap().selectable(true).text_highlights(ui::marks(self.k, c, self.q))),
            Block::Picture { src, alt, size } => self.picture(src, alt, *size, on),
            Block::Rule => el().w_full().h(1.0).my(4.0).fill(self.faint(on)),
            Block::List(rows) => {
                let wide = if rows.iter().any(|r| r.0.len() > 2) { 24.0 } else { 16.0 };
                rows.iter().fold(col().w_full().gap(4.0), |e, (mark, b)| e.child(rune::row().w_full().gap(7.0)
                    .child(t(mark.clone(), sans(SIZE, 400.0, 21.0), self.ink(on).alpha(0.6)).w(wide).align(rune::Align::End)).child(self.stack(b, on, quiet, 4.0).grow(1.0).min_w(0.0))))
            }
            Block::Quote(b) => rune::row().w_full().gap(11.0).child(el().w(2.0).self_stretch().radius(1.0).fill(self.ink(on).alpha(0.24))).child(self.stack(b, on, true, 7.0).grow(1.0).min_w(0.0)),
            Block::Table(rows) => self.table(rows, on),
            Block::Card(g, b) => self.stack(b, On { ground: over(*g, on.ground), own: true }, quiet, 7.0).w_full().radius(8.0).fill(paint(*g)).px(11.0).py(9.0),
        }
    }
    fn stack(&self, blocks: &[Block], on: On, quiet: bool, gap: f32) -> El {
        blocks.iter().enumerate().fold(col().gap(gap), |e, (n, b)| {
            let x = self.block(b, on, quiet);
            e.child(if n > 0 && matches!(b, Block::Words(w) if w.level > 0) { x.mt(5.0) } else { x })
        })
    }
}

/// The whole document. `rest` is the picture Windows made of the copy, for pages whose own can't be had.
pub fn view(s: &crate::app::Carbon, k: &Theme, doc: &Doc, q: &str, small: bool, rest: Option<Pixels>) -> El {
    let plain = if k.look.light { [252, 252, 251] } else { [26, 26, 26] };
    let on = doc.ground.map_or(On { ground: plain, own: false }, |g| On { ground: over(g, plain), own: true });
    let pen = Pen { s, k, q, small, next: Default::default() };
    let mut e = pen.stack(&doc.blocks, on, false, 9.0).w_full();
    let pics = doc.pictures();
    let lost = !pics.is_empty() && pics.iter().all(|p| matches!(s.pics.web(p), Some(None)));
    if let Some(img) = rest.filter(|r| lost && r.size().0 > 0) { let (w, h) = img.size(); e = e.child(el().w_full().max_w(w as f32).aspect_ratio(w as f32 / h.max(1) as f32).radius(8.0).pixels_fit(&img, SurfaceFit::Fit)) }
    let e = e.selection_group(true);
    match doc.ground { Some(g) => e.px(if small { 14.0 } else { 18.0 }).py(if small { 13.0 } else { 16.0 }).radius(12.0).fill(paint(g)).border(1.0, k.line), None => e }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_colour_can_be_read() {
        for ground in [[36u8; 3], [255; 3], [26; 3], [200, 30, 30], [120; 3], [0, 0, 90]] {
            for ink in [[214u8; 3], [0; 3], [255; 3], [90, 90, 240], [250, 220, 0], [36; 3]] { assert!(contrast(readable(ink, ground), ground) >= 4.5, "{ink:?} on {ground:?}") }
        }
        // One that reads already is left as the page had it.
        assert_eq!(readable([214; 3], [36; 3]), [214; 3]);
    }
}
