//! Copied web pages and documents, read into something Carbon can draw: words with their styles,
//! lists, tables, quotes and pictures, on the ground they came with. The same reading decides
//! whether a copy has any formatting worth keeping, so a plain message sent by a web app is text.
use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// Red, green, blue and how much of it covers what is behind.
pub type Rgba = [u8; 4];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub mono: bool,
    pub ink: Option<Rgba>,
    /// Behind these words only.
    pub mark: Option<Rgba>,
    pub link: Option<String>,
    /// Against the document's usual size.
    pub size: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Run { pub from: usize, pub to: usize, pub style: Style }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub text: String,
    pub runs: Vec<Run>,
    /// 1 to 6 for headings.
    pub level: u8,
    pub centred: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Cell { pub blocks: Vec<Block>, pub head: bool, pub ground: Option<Rgba> }
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Words(Words),
    /// Lines kept as they were typed.
    Code(String),
    Picture { src: String, alt: String, size: Option<(f32, f32)> },
    Rule,
    /// Each entry's own marker, like "•" or "3.", and what stands beside it.
    List(Vec<(String, Vec<Block>)>),
    Quote(Vec<Block>),
    Table(Vec<Vec<Cell>>),
    /// A part with a ground of its own.
    Card(Rgba, Vec<Block>),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc { pub ground: Option<Rgba>, pub blocks: Vec<Block> }

const MOST_HTML: usize = 3 << 20;
const MOST_WORDS: usize = 24_000;
const MOST_NODES: usize = 12_000;
const DEEPEST: usize = 90;

// ---- Reading ----

/// The copied part of a clipboard document, and the page it came from.
fn fragment(html: &str) -> (String, Option<url::Url>, Option<Rgba>) {
    let html = html.replace('\0', "");
    let head = |k: &str| html.lines().take(14).find_map(|l| l.trim().get(..k.len()).filter(|p| p.eq_ignore_ascii_case(k)).map(|_| l.trim()[k.len()..].trim().to_owned()));
    let base = head("SourceURL:").and_then(|u| url::Url::parse(&u).ok());
    // The page's own ground is on the parts around the copied one.
    let around = html.find("<!--StartFragment-->").map_or("", |n| &html[..n]);
    let ground = ["<html", "<body"].iter().rev().find_map(|t| {
        let tag = &around[around.to_ascii_lowercase().rfind(t)?..];
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let inside = |k: &str| { let at = tag.to_ascii_lowercase().find(&format!("{k}="))? + k.len() + 1; let q = tag[at..].chars().next()?; let rest = &tag[at + q.len_utf8()..]; if q == '"' || q == '\'' { Some(rest[..rest.find(q)?].to_owned()) } else { None } };
        inside("style").and_then(|s| ground_of(&css(&s))).or_else(|| inside("bgcolor").and_then(|c| colour(&c)))
    });
    let part = if let (Some(a), Some(b)) = (html.find("<!--StartFragment-->"), html.rfind("<!--EndFragment-->")) && b > a {
        html[a + 20..b].to_owned()
    } else if let (Some(Ok(a)), Some(Ok(b))) = (head("StartFragment:").map(|n| n.parse::<usize>()), head("EndFragment:").map(|n| n.parse::<usize>())) && let Some(x) = html.as_bytes().get(a..b) {
        String::from_utf8_lossy(x).into_owned()
    } else if html.starts_with("Version:") {
        html.find('<').map_or(String::new(), |n| html[n..].to_owned())
    } else { html };
    (part, base, ground)
}

fn css(style: &str) -> Vec<(String, String)> {
    let (mut out, mut from, mut deep, mut quote) = (vec![], 0, 0i32, None);
    let mut take = |s: &str| if let Some((k, v)) = s.split_once(':') {
        let v = v.trim();
        let v = v.to_ascii_lowercase().rfind("!important").map_or(v, |n| v[..n].trim());
        out.push((k.trim().to_ascii_lowercase(), v.to_owned()));
    };
    for (n, c) in style.char_indices() {
        match (c, quote) {
            (c, Some(q)) => if c == q { quote = None },
            ('"' | '\'', _) => quote = Some(c),
            ('(', _) => deep += 1,
            (')', _) => deep -= 1,
            (';', _) if deep <= 0 => { take(&style[from..n]); from = n + 1 }
            _ => {}
        }
    }
    take(&style[from..]);
    out
}
fn value<'a>(s: &'a [(String, String)], k: &str) -> Option<&'a str> { s.iter().rev().find(|x| x.0 == k).map(|x| &*x.1) }
fn ground_of(s: &[(String, String)]) -> Option<Rgba> {
    value(s, "background-color").and_then(colour).or_else(|| value(s, "background").and_then(|v| colour(v).or_else(|| {
        // The colour among the other parts of the shorthand, or the first one of a gradient.
        let at = v.find("rgb").or_else(|| v.find('#')).or_else(|| v.find("hsl"))?;
        let end = if v[at..].starts_with('#') { v[at + 1..].find(|c: char| !c.is_ascii_hexdigit()).map_or(v.len(), |n| at + 1 + n) } else { at + v[at..].find(')')? + 1 };
        colour(&v[at..end])
    })))
}

/// A CSS colour. Fully see-through ones are none at all.
pub fn colour(c: &str) -> Option<Rgba> {
    let c = c.trim().to_ascii_lowercase();
    let out = if let Some(h) = c.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) { return None }
        let one = |n: usize| u8::from_str_radix(&h[n..=n], 16).map(|v| v * 17);
        let two = |n: usize| u8::from_str_radix(&h[n..n + 2], 16);
        match h.len() {
            3 | 4 => [one(0).ok()?, one(1).ok()?, one(2).ok()?, if h.len() == 4 { one(3).ok()? } else { 255 }],
            6 | 8 => [two(0).ok()?, two(2).ok()?, two(4).ok()?, if h.len() == 8 { two(6).ok()? } else { 255 }],
            _ => return None,
        }
    } else if let Some((f, rest)) = c.split_once('(') {
        let n: Vec<(f32, bool)> = rest.trim_end_matches(')').split([',', ' ', '/']).map(str::trim).filter(|x| !x.is_empty())
            .map(|x| (x.trim_end_matches(|c: char| c == '%' || c.is_ascii_alphabetic()).parse().unwrap_or(0.0), x.ends_with('%'))).collect();
        if n.len() < 3 { return None }
        let alpha = n.get(3).map_or(255, |&(v, p)| ((if p { v / 100.0 } else { v }).clamp(0.0, 1.0) * 255.0).round() as u8);
        match f {
            "rgb" | "rgba" => { let v = |i: usize| (if n[i].1 { n[i].0 * 2.55 } else { n[i].0 }).round().clamp(0.0, 255.0) as u8; [v(0), v(1), v(2), alpha] }
            "hsl" | "hsla" => {
                let (h, s, l) = (n[0].0.rem_euclid(360.0), (n[1].0 / 100.0).clamp(0.0, 1.0), (n[2].0 / 100.0).clamp(0.0, 1.0));
                let a = s * l.min(1.0 - l);
                let v = |x: f32| { let k = (x + h / 30.0).rem_euclid(12.0); ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8 };
                [v(0.0), v(8.0), v(4.0), alpha]
            }
            _ => return None,
        }
    } else {
        let n: u32 = match &*c {
            "black" | "windowtext" | "canvastext" => 0x000000, "white" | "window" | "canvas" => 0xffffff, "gray" | "grey" => 0x808080, "dimgray" | "dimgrey" => 0x696969,
            "darkgray" | "darkgrey" => 0xa9a9a9, "lightgray" | "lightgrey" => 0xd3d3d3, "silver" => 0xc0c0c0, "gainsboro" => 0xdcdcdc, "whitesmoke" => 0xf5f5f5,
            "red" => 0xff0000, "darkred" => 0x8b0000, "maroon" => 0x800000, "orange" => 0xffa500, "gold" => 0xffd700, "yellow" => 0xffff00, "lightyellow" => 0xffffe0, "olive" => 0x808000,
            "lime" => 0x00ff00, "green" => 0x008000, "darkgreen" => 0x006400, "lightgreen" => 0x90ee90, "aqua" | "cyan" => 0x00ffff, "teal" => 0x008080,
            "blue" => 0x0000ff, "darkblue" => 0x00008b, "navy" => 0x000080, "lightblue" => 0xadd8e6, "royalblue" => 0x4169e1, "steelblue" => 0x4682b4,
            "fuchsia" | "magenta" => 0xff00ff, "purple" => 0x800080, "pink" => 0xffc0cb, "brown" => 0xa52a2a, "beige" => 0xf5f5dc, "ivory" => 0xfffff0, "tomato" => 0xff6347, "crimson" => 0xdc143c,
            _ => return None,
        };
        [(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]
    };
    (out[3] > 7).then_some(out)
}
fn length(v: &str, of: f32) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let at = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(v.len());
    let n: f32 = v[..at].parse().ok()?;
    Some(match &v[at..] { "" | "px" => n, "pt" => n * 4.0 / 3.0, "em" => n * of, "rem" => n * 16.0, "%" => n * of / 100.0, _ => return None })
}

/// What an element hands down to the ones inside it.
#[derive(Clone)]
struct Passed { style: Style, px: f32, kept: bool, centred: bool, level: u8 }

struct Reader { base: Option<url::Url>, words: usize, nodes: usize }

/// Collects the blocks of one container; words gather until something that stands alone.
#[derive(Default)]
struct Out { blocks: Vec<Block>, now: Words, space: bool }
impl Out {
    fn write(&mut self, text: &str, p: &Passed, left: &mut usize) {
        let style = Style { size: p.px, ..p.style.clone() };
        let mut from = self.now.text.len();
        for c in text.chars() {
            if *left == 0 { break }
            if !p.kept && matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') { self.space = true; continue }
            if c == '\r' { continue }
            if self.space && !self.now.text.is_empty() && !self.now.text.ends_with('\n') {
                self.now.text.push(' ');
                // A space before a word isn't part of its underline or colour.
                if from + 1 == self.now.text.len() {
                    match self.now.runs.last_mut() { Some(r) if r.to == from && r.style == style => r.to += 1, _ => {} }
                    from += 1;
                }
            }
            self.space = false;
            self.now.text.push(c);
            *left -= 1;
        }
        let to = self.now.text.len();
        if to == from { return }
        if self.now.runs.is_empty() { (self.now.level, self.now.centred) = (p.level, p.centred) }
        match self.now.runs.last_mut() { Some(r) if r.to == from && r.style == style => r.to = to, _ => self.now.runs.push(Run { from, to, style }) }
    }
    fn line(&mut self) { if !self.now.text.is_empty() { self.now.text.push('\n') } self.space = false }
    fn flush(&mut self) {
        let mut w = std::mem::take(&mut self.now);
        self.space = false;
        let end = w.text.trim_end().len();
        w.text.truncate(end);
        w.runs.retain_mut(|r| { r.to = r.to.min(end); r.from < r.to });
        if !w.text.trim().is_empty() { self.blocks.push(Block::Words(w)) }
    }
    fn stand(&mut self, b: Block) { self.flush(); self.blocks.push(b) }
}

fn attr(h: &Handle, name: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &h.data else { return None };
    attrs.borrow().iter().find(|a| &*a.name.local == name).map(|a| a.value.trim().to_owned())
}
fn tag(h: &Handle) -> Option<String> { if let NodeData::Element { name, .. } = &h.data { Some(name.local.to_string()) } else { None } }

impl Reader {
    fn within(&mut self, h: &Handle, p: &Passed, deep: usize) -> Vec<Block> {
        let mut out = Out::default();
        self.children(h, p, deep, &mut out);
        out.flush();
        out.blocks
    }
    fn children(&mut self, h: &Handle, p: &Passed, deep: usize, out: &mut Out) {
        for c in h.children.borrow().iter() { self.node(c, p, deep + 1, out) }
    }
    fn address(&self, a: &str) -> String {
        if a.contains("://") || a.starts_with("data:") || a.starts_with("blob:") || a.starts_with("mailto:") { return a.to_owned() }
        self.base.as_ref().and_then(|b| b.join(a).ok()).map_or_else(|| a.strip_prefix("//").map_or_else(|| a.to_owned(), |x| format!("https://{x}")), String::from)
    }
    fn node(&mut self, h: &Handle, p: &Passed, deep: usize, out: &mut Out) {
        self.nodes += 1;
        if deep > DEEPEST || self.nodes > MOST_NODES || self.words == 0 { return }
        if let NodeData::Text { contents } = &h.data { let mut left = self.words; out.write(&contents.borrow(), p, &mut left); self.words = left; return }
        let Some(name) = tag(h) else { return };
        if matches!(&*name, "script" | "style" | "iframe" | "object" | "embed" | "link" | "meta" | "base" | "title" | "template" | "noscript" | "svg" | "video" | "audio" | "canvas" | "source") { return }
        let s = css(&attr(h, "style").unwrap_or_default());
        let gone = |k: &str, v: &[&str]| value(&s, k).is_some_and(|x| v.contains(&&*x.to_ascii_lowercase()));
        if gone("display", &["none"]) || gone("visibility", &["hidden", "collapse"]) || gone("opacity", &["0"]) || attr(h, "hidden").is_some() || attr(h, "aria-hidden").as_deref() == Some("true") && name != "img" && h.children.borrow().is_empty() { return }
        let mut q = p.clone();
        match &*name {
            "b" | "strong" => q.style.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => q.style.italic = true,
            "u" | "ins" => q.style.under = true,
            "s" | "strike" | "del" => q.style.strike = true,
            "code" | "kbd" | "samp" | "tt" => q.style.mono = true,
            "mark" => q.style.mark = Some([255, 226, 120, 255]),
            "small" | "sub" | "sup" => q.px *= 0.85,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { q.level = name.as_bytes()[1] - b'0'; q.style.bold = true; q.px = p.px * [2.0, 1.5, 1.25, 1.1, 1.0, 0.95][q.level as usize - 1] }
            "a" => if let Some(a) = attr(h, "href").filter(|a| !a.is_empty() && !a.starts_with('#')) {
                let a = self.address(&a);
                if ["http://", "https://", "mailto:"].iter().any(|x| a.to_ascii_lowercase().starts_with(x)) { q.style.link = Some(a) }
            },
            "font" => if let Some(c) = attr(h, "color").and_then(|c| colour(&c)) { q.style.ink = Some(c) },
            "center" => q.centred = true,
            _ => {}
        }
        if let Some(v) = value(&s, "font-weight") { q.style.bold = match v { "bold" | "bolder" => true, "normal" | "lighter" => false, n => n.parse::<f32>().map_or(q.style.bold, |n| n >= 600.0) } }
        if let Some(v) = value(&s, "font-style") { q.style.italic = v.starts_with("italic") || v.starts_with("oblique") }
        for k in ["text-decoration", "text-decoration-line"] { if let Some(v) = value(&s, k) {
            // A line drawn by an outer element stays; "none" only undoes this element's own.
            (q.style.under, q.style.strike) = (v.contains("underline") || p.style.under, v.contains("line-through") || p.style.strike);
        } }
        if let Some(v) = value(&s, "font-family") { let v = v.to_ascii_lowercase(); q.style.mono = ["mono", "consolas", "courier", "menlo", "cascadia"].iter().any(|m| v.split(',').next().is_some_and(|f| f.contains(m))) }
        if let Some(v) = value(&s, "font-size").and_then(|v| length(v, p.px)) { if v < 1.0 { return } q.px = v }
        if let Some(c) = value(&s, "color").and_then(colour) { q.style.ink = Some(c) }
        if let Some(v) = value(&s, "white-space") { q.kept = v.starts_with("pre") || v == "break-spaces" }
        if let Some(v) = value(&s, "text-align").map(str::to_owned).or_else(|| attr(h, "align")) { q.centred = v.contains("center") }
        let ground = ground_of(&s).or_else(|| attr(h, "bgcolor").and_then(|c| colour(&c)));
        let shown = value(&s, "display").unwrap_or_default();
        let block = matches!(&*name, "html" | "body" | "div" | "p" | "section" | "article" | "header" | "footer" | "main" | "aside" | "nav" | "figure" | "figcaption" | "address" | "form" | "fieldset" | "details" | "summary" | "center" | "dl" | "dt" | "dd"
            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li") && !shown.starts_with("inline") || matches!(shown, "block" | "flex" | "grid" | "flow-root" | "list-item");
        match &*name {
            "br" => out.line(),
            "hr" => out.stand(Block::Rule),
            "input" => if attr(h, "type").as_deref() == Some("checkbox") { let mark = if attr(h, "checked").is_some() { "☑ " } else { "☐ " }; let kept = Passed { kept: true, ..q }; out.write(mark, &kept, &mut self.words) },
            "img" => self.picture(h, &s, &q, out),
            "pre" => {
                q.kept = true; q.style.mono = true;
                let inner = self.within(h, &q, deep);
                let mut text = String::new();
                plain_into(&inner, &mut text);
                let text = text.trim_matches('\n').trim_end().to_owned();
                if !text.trim().is_empty() { out.stand(Block::Code(text)) }
            }
            "blockquote" => { let b = self.within(h, &q, deep); if !b.is_empty() { out.stand(Block::Quote(card(ground, b))) } }
            "ul" | "ol" | "menu" => {
                let mut n: i64 = attr(h, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                let ordered = name == "ol" && !gone("list-style-type", &["none", "disc", "circle"]);
                let mut rows: Vec<(String, Vec<Block>)> = vec![];
                let loose = Out::default();
                let mut loose = loose;
                for c in h.children.borrow().iter() {
                    match tag(c).as_deref() {
                        Some("li") => {
                            if let Some(v) = attr(c, "value").and_then(|v| v.parse().ok()) { n = v }
                            let b = self.item(c, &q, deep);
                            if !b.is_empty() { rows.push((if ordered { format!("{n}.") } else { "•".into() }, b)); n += 1 }
                        }
                        // Lists put straight inside a list belong to the entry above.
                        Some("ul" | "ol") => { let mut o = Out::default(); self.node(c, &q, deep + 1, &mut o); o.flush(); match rows.last_mut() { Some(r) => r.1.extend(o.blocks), None => rows.push((String::new(), o.blocks)) } }
                        _ => self.node(c, &q, deep + 1, &mut loose),
                    }
                }
                loose.flush();
                if !rows.is_empty() { out.stand(Block::List(rows)) }
                for b in loose.blocks { out.stand(b) }
            }
            "table" => {
                let mut rows = vec![];
                self.rows(h, &q, deep, &mut rows, 0);
                rows.retain(|r| r.iter().any(|c| !c.blocks.is_empty()));
                match rows.iter().map(Vec::len).max() {
                    // Tables that only place things on a page are not tables to a reader.
                    Some(1) => { out.flush(); out.blocks.extend(card(ground, rows.into_iter().flatten().flat_map(|c| card(c.ground, c.blocks)).collect())) }
                    Some(_) => { out.flush(); out.blocks.extend(card(ground, vec![Block::Table(rows)])) }
                    None => {}
                }
            }
            "li" => { let b = self.item(h, &q, deep); if !b.is_empty() { out.stand(Block::List(vec![("•".into(), b)])) } }
            _ if block => {
                out.flush();
                let b = self.within(h, &q, deep);
                if !b.is_empty() { out.blocks.extend(card(ground, b)) }
            }
            _ => {
                if ground.is_some() { q.style.mark = ground }
                self.children(h, &q, deep, out);
                // Cells of a grid made of plain elements would run together.
                if matches!(shown, "table-cell" | "inline-block" | "inline-flex") { out.space = true }
            }
        }
    }
    fn item(&mut self, h: &Handle, p: &Passed, deep: usize) -> Vec<Block> {
        let s = css(&attr(h, "style").unwrap_or_default());
        let mut q = p.clone();
        if let Some(c) = value(&s, "color").and_then(colour) { q.style.ink = Some(c) }
        if let Some(v) = value(&s, "font-size").and_then(|v| length(v, p.px)) { q.px = v }
        if let Some(v) = value(&s, "font-weight") { q.style.bold = matches!(v, "bold" | "bolder" | "600" | "700" | "800" | "900") }
        self.within(h, &q, deep)
    }
    fn rows(&mut self, h: &Handle, p: &Passed, deep: usize, rows: &mut Vec<Vec<Cell>>, nested: usize) {
        if nested > 3 || rows.len() > 400 { return }
        for r in h.children.borrow().iter() {
            match tag(r).as_deref() {
                Some("thead" | "tbody" | "tfoot") => self.rows(r, p, deep, rows, nested + 1),
                Some("tr") => {
                    let mut row = vec![];
                    let own = |h: &Handle| ground_of(&css(&attr(h, "style").unwrap_or_default())).or_else(|| attr(h, "bgcolor").and_then(|c| colour(&c)));
                    let line = own(r);
                    for c in r.children.borrow().iter() {
                        let Some(name) = tag(c).filter(|t| t == "td" || t == "th") else { continue };
                        if row.len() >= 40 { break }
                        let mut q = p.clone();
                        q.style.bold |= name == "th";
                        let blocks = self.item(c, &q, deep);
                        row.push(Cell { blocks, head: name == "th", ground: own(c).or(line) });
                        // Wide cells keep the columns after them in line.
                        for _ in 1..attr(c, "colspan").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).min(20) { row.push(Cell { blocks: vec![], head: name == "th", ground: line }) }
                    }
                    if !row.is_empty() { rows.push(row) }
                }
                Some("caption") => { let b = self.within(r, p, deep); if !b.is_empty() { rows.push(vec![Cell { blocks: b, head: true, ground: None }]) } }
                _ => {}
            }
        }
    }
    fn picture(&mut self, h: &Handle, s: &[(String, String)], p: &Passed, out: &mut Out) {
        let alt = attr(h, "alt").unwrap_or_default();
        let side = |k: &str| value(s, k).and_then(|v| length(v, p.px)).filter(|_| !value(s, k).is_some_and(|v| v.ends_with('%'))).or_else(|| attr(h, k).and_then(|v| length(&v, 0.0).filter(|n| *n > 0.0)));
        let size = side("width").zip(side("height"));
        let wee = |most: f32| [side("width"), side("height")].iter().flatten().any(|n| *n <= most);
        // Beacons and spacers.
        if wee(2.0) { return }
        // An emoji sent as a picture is still a letter.
        let emoji = !alt.is_empty() && alt.chars().count() <= 8 && !alt.chars().any(|c| c.is_ascii_alphanumeric() || c == ' ') && alt.chars().any(|c| c as u32 > 0x203b);
        if emoji && (size.is_none() || wee(64.0)) { return out.write(&alt, p, &mut self.words) }
        let first = |v: String| v.split(',').next().and_then(|x| x.split_whitespace().next().map(str::to_owned));
        let src = attr(h, "src").filter(|x| !x.is_empty()).or_else(|| attr(h, "data-src")).or_else(|| attr(h, "srcset").and_then(first)).or_else(|| attr(h, "data-srcset").and_then(first)).unwrap_or_default();
        // A page's own stand-in while the real picture loads.
        let src = if src.starts_with("data:") && src.len() < 200 && let Some(real) = attr(h, "data-src") { real } else { src };
        if src.is_empty() || src.to_ascii_lowercase().starts_with("javascript") { return }
        out.stand(Block::Picture { src: self.address(&src), alt, size })
    }
}
fn card(ground: Option<Rgba>, b: Vec<Block>) -> Vec<Block> { match ground { Some(g) if !b.is_empty() => vec![Block::Card(g, b)], _ => b } }

fn plain_into(blocks: &[Block], to: &mut String) {
    for b in blocks {
        if !to.is_empty() && !to.ends_with('\n') { to.push('\n') }
        match b {
            Block::Words(w) => to.push_str(&w.text),
            Block::Code(c) => to.push_str(c),
            Block::Picture { alt, .. } => to.push_str(alt),
            Block::Rule => {}
            Block::List(rows) => for (_, b) in rows { plain_into(b, to) },
            Block::Quote(b) | Block::Card(_, b) => plain_into(b, to),
            Block::Table(rows) => for c in rows.iter().flatten() { plain_into(&c.blocks, to) },
        }
    }
}

/// Calls `f` with every run of words, and whether it stands in a quote.
fn each<'a>(blocks: &'a [Block], quoted: bool, f: &mut dyn FnMut(&'a Words, bool)) {
    for b in blocks { match b {
        Block::Words(w) => f(w, quoted),
        Block::List(rows) => for (_, b) in rows { each(b, quoted, f) },
        Block::Quote(b) => each(b, true, f),
        Block::Card(_, b) => each(b, quoted, f),
        Block::Table(rows) => for c in rows.iter().flatten() { each(&c.blocks, quoted, f) },
        Block::Code(_) | Block::Picture { .. } | Block::Rule => {}
    } }
}
fn each_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Words)) {
    for b in blocks { match b {
        Block::Words(w) => f(w),
        Block::List(rows) => for (_, b) in rows { each_mut(b, f) },
        Block::Quote(b) | Block::Card(_, b) => each_mut(b, f),
        Block::Table(rows) => for c in rows.iter_mut().flatten() { each_mut(&mut c.blocks, f) },
        Block::Code(_) | Block::Picture { .. } | Block::Rule => {}
    } }
}
fn letters(s: &str) -> usize { s.chars().filter(|c| !c.is_whitespace()).count() }
fn weight(blocks: &[Block]) -> usize {
    let mut n = 0;
    each(blocks, false, &mut |w, _| n += letters(&w.text));
    fn rest(b: &[Block]) -> usize { b.iter().map(|b| match b { Block::Code(c) => letters(c), Block::List(r) => r.iter().map(|r| rest(&r.1)).sum(), Block::Quote(b) | Block::Card(_, b) => rest(b), Block::Table(r) => r.iter().flatten().map(|c| rest(&c.blocks)).sum(), _ => 0 }).sum() }
    n + rest(blocks)
}

pub fn read(html: &str) -> Doc {
    if html.len() > MOST_HTML { return Doc::default() }
    let (part, base, page) = fragment(html);
    let dom = parse_document(RcDom::default(), Default::default()).one(part);
    let mut r = Reader { base, words: MOST_WORDS, nodes: 0 };
    let start = Passed { style: Style::default(), px: 16.0, kept: false, centred: false, level: 0 };
    let mut blocks = r.within(&dom.document, &start, 0);
    // Browsers write the page's ground on every paragraph. The one behind most of the copy is the
    // document's own; the parts that only repeat it are ordinary parts again.
    let mut grounds: Vec<(Rgba, usize)> = vec![];
    fn count(blocks: &[Block], to: &mut Vec<(Rgba, usize)>) {
        for b in blocks { match b {
            Block::Card(g, b) => { let n = weight(b); match to.iter_mut().find(|x| x.0 == *g) { Some(x) => x.1 += n, None => to.push((*g, n)) } }
            Block::Quote(b) => count(b, to),
            Block::List(r) => for (_, b) in r { count(b, to) },
            Block::Words(w) => for x in &w.runs { if let Some(g) = x.style.mark { let n = letters(&w.text[x.from..x.to]); match to.iter_mut().find(|x| x.0 == g) { Some(x) => x.1 += n, None => to.push((g, n)) } } },
            _ => {}
        } }
    }
    count(&blocks, &mut grounds);
    let all = weight(&blocks);
    let ground = grounds.into_iter().max_by_key(|x| x.1).filter(|x| x.1 * 2 > all && x.0[3] > 200).map(|x| x.0).or(page);
    if let Some(g) = ground { blocks = level(blocks, g) }
    // Sizes against the one most of the words have.
    let mut sizes: Vec<(f32, usize)> = vec![];
    each(&blocks, false, &mut |w, _| for r in &w.runs { let n = letters(&w.text[r.from..r.to]); match sizes.iter_mut().find(|x| x.0 == r.style.size) { Some(x) => x.1 += n, None => sizes.push((r.style.size, n)) } });
    let usual = sizes.iter().filter(|_| true).max_by_key(|x| x.1).map_or(16.0, |x| x.0).max(1.0);
    // A lone heading is not the usual size of anything.
    let usual = { let mut plain = false; each(&blocks, false, &mut |w, _| plain |= w.level == 0); if plain { usual } else { usual.min(16.0) } };
    each_mut(&mut blocks, &mut |w| for r in &mut w.runs { r.style.size = (r.style.size / usual).clamp(0.75, 2.2) });
    Doc { ground, blocks }
}
/// Takes away the parts that only repeat the document's ground.
fn level(blocks: Vec<Block>, g: Rgba) -> Vec<Block> {
    blocks.into_iter().flat_map(|b| match b {
        Block::Card(x, b) if x == g => level(b, g),
        Block::Card(x, b) => vec![Block::Card(x, level(b, g))],
        Block::Quote(b) => vec![Block::Quote(level(b, g))],
        Block::List(r) => vec![Block::List(r.into_iter().map(|(m, b)| (m, level(b, g))).collect())],
        Block::Table(r) => vec![Block::Table(r.into_iter().map(|r| r.into_iter().map(|c| Cell { ground: c.ground.filter(|x| *x != g), blocks: level(c.blocks, g), ..c }).collect()).collect())],
        Block::Words(mut w) => { for r in &mut w.runs { if r.style.mark == Some(g) { r.style.mark = None } } vec![Block::Words(w)] }
        b => vec![b],
    }).collect()
}

impl Doc {
    pub fn is_empty(&self) -> bool { self.blocks.is_empty() }
    pub fn text(&self) -> String { let mut s = String::new(); plain_into(&self.blocks, &mut s); s }
    pub fn pictures(&self) -> Vec<&str> {
        fn find<'a>(b: &'a [Block], to: &mut Vec<&'a str>) {
            for b in b { match b {
                Block::Picture { src, .. } => to.push(src),
                Block::List(r) => for (_, b) in r { find(b, to) },
                Block::Quote(b) | Block::Card(_, b) => find(b, to),
                Block::Table(r) => for c in r.iter().flatten() { find(&c.blocks, to) },
                _ => {}
            } }
        }
        let mut v = vec![];
        find(&self.blocks, &mut v);
        v
    }
    /// Whether anything would be lost by keeping only the words. One style over everything is how
    /// an app draws its text, not something the writer did.
    pub fn formatted(&self) -> bool {
        fn has(b: &[Block]) -> bool {
            b.iter().any(|b| match b {
                Block::Picture { .. } => true,
                Block::Table(r) => r.iter().flatten().filter(|c| !c.blocks.is_empty()).count() > 1,
                Block::List(r) => r.len() > 1 || r.iter().any(|x| has(&x.1)),
                Block::Quote(b) | Block::Card(_, b) => has(b),
                _ => false,
            })
        }
        if has(&self.blocks) { return true }
        // How many letters there are, and how many of them have each kind of formatting.
        let (mut all, mut some, mut link) = (0, [0usize; 8], false);
        each(&self.blocks, false, &mut |w, quoted| for r in &w.runs {
            let s = &w.text[r.from..r.to];
            let n = letters(s);
            all += n;
            for (at, on) in [r.style.bold && w.level == 0, r.style.italic, r.style.under && r.style.link.is_none(), r.style.strike, r.style.mono, r.style.mark.is_some(), quoted, w.level > 0].into_iter().enumerate() { if on { some[at] += n } }
            // An address that links to itself says nothing the words don't.
            if let Some(to) = &r.style.link && n > 0 { let bare = |x: &str| x.trim().trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("mailto:").trim_start_matches("www.").trim_end_matches('/').to_lowercase(); link |= bare(s) != bare(to) }
        });
        fn code(b: &[Block]) -> usize { b.iter().map(|b| match b { Block::Code(c) => letters(c), Block::Quote(b) | Block::Card(_, b) => code(b), Block::List(r) => r.iter().map(|x| code(&x.1)).sum(), _ => 0 }).sum() }
        let code = code(&self.blocks);
        link || code > 0 && all > 0 || some.iter().any(|&n| n > 0 && n < all)
    }
}

// ---- The pictures in a copy ----

/// Where fetched pictures are kept, so a copy looks the same tomorrow without asking the web again.
fn kept() -> std::path::PathBuf { crate::paths::data().join("web") }
/// The largest picture file, and how much all of them may take.
const MOST_FILE: u64 = 15 << 20;
const MOST_ALL: u64 = 200 << 20;

/// The file with this picture in, and its size in pixels: from the copy itself, from this PC, from
/// earlier, or from the web. Slow; never call it on the interface's thread.
pub fn picture(src: &str) -> Option<(std::path::PathBuf, (u32, u32))> {
    use sha2::Digest;
    let low = src.get(..8).unwrap_or(src).to_ascii_lowercase();
    if low.starts_with("file:") {
        // Office keeps its pictures beside the copy. Only real drives: a share would send this PC's name out.
        let p = url::Url::parse(src).ok()?.to_file_path().ok()?;
        let drive = p.to_str()?.as_bytes().get(1..3) == Some(b":\\");
        return drive.then(|| size(&p).map(|s| (p, s)))?;
    }
    let name = hex::encode(&sha2::Sha256::digest(src.as_bytes())[..16]);
    let path = kept().join(name);
    if let Some(s) = size(&path) { return Some((path, s)) }
    let bytes = if low.starts_with("data:") {
        use base64::Engine;
        let (head, body) = src.split_once(',')?;
        if !head.ends_with(";base64") { return None }
        let body: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(body.replace("%2B", "+").replace("%2F", "/").replace("%3D", "=")).ok()?
    } else { crate::net::get(src, None, MOST_FILE, &mut |_| true).map_err(|e| crate::paste::log_diag(&format!("[RICH] a picture didn't come: {e}"))).ok()? };
    std::fs::create_dir_all(kept()).ok()?;
    std::fs::write(&path, bytes).ok()?;
    let s = size(&path);
    if s.is_none() { std::fs::remove_file(&path).ok(); }
    s.map(|s| (path, s))
}
fn size(p: &std::path::Path) -> Option<(u32, u32)> {
    let s = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
    (s.0 > 0 && s.1 > 0 && u64::from(s.0) * u64::from(s.1) < 80_000_000).then_some(s)
}
/// Lets go of pictures nobody has looked at for a month, and of the oldest when there are too many.
pub fn tidy() {
    let mut all: Vec<_> = std::fs::read_dir(kept()).into_iter().flatten().flatten().filter_map(|f| { let m = f.metadata().ok()?; Some((m.modified().ok()?, m.len(), f.path())) }).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut sum = 0;
    for (when, len, path) in all {
        sum += len;
        if sum > MOST_ALL || when.elapsed().is_ok_and(|t| t.as_secs() > 30 * 86400) { std::fs::remove_file(path).ok(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn words(d: &Doc) -> Vec<String> { let mut v = vec![]; each(&d.blocks, false, &mut |w, _| v.push(w.text.clone())); v }

    #[test]
    fn a_chat_message_is_plain_text() {
        // Microsoft Teams: paragraphs, spans, an empty invisible slant.
        assert!(!read("<html><body>\r\n<!--StartFragment--><p>Hi, can we move it to <span>4 pm</span>?</p><i style=\"display:none\"></i><p>&nbsp;</p><p>Thanks</p><!--EndFragment-->\r\n</body></html>").formatted());
        // One style over everything, a page ground, a lone wrapping quote.
        assert!(!read("<span style=\"font-weight:600;color:rgb(20,20,20);background-color:rgb(255,255,255)\">All of it</span>").formatted());
        assert!(!read("<blockquote><p>Quoted by the app</p></blockquote>").formatted());
        assert!(!read("<p>See <a href=\"https://carbon.app/\">https://carbon.app</a></p>").formatted());
        assert!(!read("<p>Nice <img alt=\"😀\" width=\"20\" height=\"20\" src=\"https://x.com/e.png\"></p>").formatted());
        assert!(!read("<div style=\"font-family:Consolas;white-space:pre\"><div><span style=\"color:#00f\">let</span> x</div></div>").formatted());
    }
    #[test]
    fn formatting_the_writer_chose_is_kept() {
        for h in ["<b>Important:</b> check this", "<a href=\"https://a.com\">Visit us</a>", "<ul><li>One</li><li>Two</li></ul>", "<table><tr><td>a</td><td>b</td></tr></table>", "<h2>Title</h2><p>Body</p>",
            "<p>x</p><img src=\"https://a.com/p.jpg\">", "<p>Run <code>ls</code> now</p>", "<p>a <span style=\"text-decoration: line-through\">b</span></p>", "<p>a <span style=\"background-color:yellow\">b</span></p>"] { assert!(read(h).formatted(), "{h}") }
    }
    #[test]
    fn an_article_keeps_its_picture_and_its_ground() {
        let d = read("Version:0.9\r\nSourceURL:https://www.msn.com/en/news/a\r\n<html><body><!--StartFragment--><h1 style=\"color: rgb(255,255,255); background-color: rgb(36, 36, 36); font-size: 32px\">Title</h1><button style=\"background: none\"><img src=\"/img/p.jpg\" alt=\"A dog\"></button><p style=\"color: rgb(214,214,214); background-color: rgb(36, 36, 36); font-size: 18px\">A long paragraph of the article itself.</p><!--EndFragment--></body></html>");
        assert_eq!(d.ground, Some([36, 36, 36, 255]));
        assert_eq!(d.pictures(), ["https://www.msn.com/img/p.jpg"]);
        assert!(matches!(&d.blocks[0], Block::Words(w) if w.level == 1 && w.runs[0].style.size > 1.5), "{:?}", d.blocks);
        assert!(matches!(&d.blocks[2], Block::Words(w) if w.runs[0].style.size == 1.0 && w.runs[0].style.ink == Some([214, 214, 214, 255])));
    }
    #[test]
    fn spaces_fold_like_a_browser() {
        assert_eq!(words(&read("<p>\n  one <b> two</b>\n three </p>\n<p>four<br>five</p>")), ["one two three", "four\nfive"]);
        assert_eq!(words(&read("<div style=\"white-space: pre-wrap\">a  b\nc</div>")), ["a  b\nc"]);
        assert_eq!(read("<pre>\nfn a() {\n    1\n}\n</pre>").blocks, [Block::Code("fn a() {\n    1\n}".into())]);
    }
    #[test]
    fn a_space_before_a_word_has_no_style() {
        let d = read("<p>see<a href=\"https://a.com\"> the notes</a> and <mark>this</mark></p>");
        let Block::Words(w) = &d.blocks[0] else { panic!() };
        let of = |f: &dyn Fn(&Style) -> bool| w.runs.iter().filter(|r| f(&r.style)).map(|r| &w.text[r.from..r.to]).collect::<Vec<_>>();
        assert_eq!(w.text, "see the notes and this");
        assert_eq!((of(&|s| s.link.is_some()), of(&|s| s.mark.is_some())), (vec!["the notes"], vec!["this"]));
    }
    #[test]
    fn lists_tables_and_hidden_things() {
        let d = read("<ol start=3><li>a<ul><li>b</li></ul></li><li>c</li></ol><script>no()</script><p style=\"display:none\">no</p><img width=1 height=1 src=\"https://t.co/x\">");
        let Block::List(r) = &d.blocks[0] else { panic!("{d:?}") };
        assert_eq!((d.blocks.len(), &*r[0].0, &*r[1].0, r[0].1.len()), (1, "3.", "4.", 2));
        let d = read("<table><thead><tr><th>H</th><th colspan=2>I</th></tr></thead><tr><td bgcolor=\"#eee\">1</td><td>2</td><td>3</td></tr></table>");
        let Block::Table(r) = &d.blocks[0] else { panic!("{d:?}") };
        assert_eq!((r.len(), r[0].len(), r[0][0].head, r[1][0].ground), (2, 3, true, Some([238, 238, 238, 255])));
        // One column only places things.
        assert_eq!(words(&read("<table><tr><td><p>x</p></td></tr></table>")), ["x"]);
    }
    #[test]
    fn colours() {
        assert_eq!(colour("rgb(36 36 36 / 50%)"), Some([36, 36, 36, 128]));
        assert_eq!(colour("#FFF"), Some([255; 4]));
        assert_eq!(colour("hsl(120, 100%, 25%)"), Some([0, 128, 0, 255]));
        assert_eq!((colour("transparent"), colour("rgba(0,0,0,0)"), colour("var(--x)")), (None, None, None));
        assert_eq!(ground_of(&css("background: #fff url(a;b.png) no-repeat !important")), Some([255; 4]));
    }
    #[test]
    fn hostile_input_ends() {
        read(&"<div>".repeat(20_000));
        read(&"<b><i>".repeat(5_000));
        read("<table><tr><td><table><tr><td>");
        read("Version:0.9\r\nStartFragment:99999\r\nEndFragment:3\r\n<p>é");
    }
}
