//! What the windows draw. The database fills this; `demo` fills it with the design's own data.
use rune::{Color, Icon, Pixels, TextEdit};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Text, Code, Rich, Image, File, Link, Email, Color }

impl Kind {
    pub const ALL: [Kind; 8] = [Kind::Text, Kind::Code, Kind::Rich, Kind::Image, Kind::File, Kind::Link, Kind::Email, Kind::Color];
    /// The name the database uses.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Text => "text", Kind::Code => "code", Kind::Rich => "rich_text", Kind::Image => "image",
            Kind::File => "file", Kind::Link => "link", Kind::Email => "email", Kind::Color => "color",
        }
    }
    pub fn parse(s: &str) -> Kind {
        match s {
            "code" => Kind::Code, "rich_text" => Kind::Rich, "image" => Kind::Image, "file" => Kind::File,
            "link" => Kind::Link, "email" => Kind::Email, "color" => Kind::Color, _ => Kind::Text,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "Text", Kind::Code => "Code", Kind::Rich => "Rich text", Kind::Image => "Image",
            Kind::File => "File", Kind::Link => "Link", Kind::Email => "Email", Kind::Color => "Color",
        }
    }
    /// "1 image", "3 links".
    pub fn count(self, n: usize) -> String {
        let one = match self { Kind::Text => "text", Kind::Code => "code", Kind::Rich => "rich text", Kind::Image => "image", Kind::File => "file", Kind::Link => "link", Kind::Email => "email", Kind::Color => "color" };
        if n == 1 || matches!(self, Kind::Text | Kind::Code | Kind::Rich) { format!("{n} {one}") } else { format!("{n} {one}s") }
    }
    pub fn icon(self) -> &'static Icon {
        use crate::icons as i;
        match self {
            Kind::Text => &i::TEXT, Kind::Code => &i::CODE, Kind::Rich => &i::FILE02, Kind::Image => &i::IMAGE02,
            Kind::File => &i::FILE_EMPTY02, Kind::Link => &i::LINK04, Kind::Email => &i::MAIL01, Kind::Color => &i::DROPLET,
        }
    }
}

#[derive(Clone)]
pub struct Clip {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    /// Shown in mono in lists: code and shell commands.
    pub mono: bool,
    pub app: String,
    pub group: String,
    pub facts: Vec<(&'static str, String)>,
    pub swatch: Option<Color>,
    /// Picture file of an image clip, and the picture itself when it is already in memory.
    pub file: Option<PathBuf>,
    pub picture: Option<Pixels>,
    pub favorite: bool,
    pub when: Option<chrono::NaiveDateTime>,
    /// Pixel size of an image clip.
    pub size: Option<(u32, u32)>,
    /// Text found in the picture, and what its QR code says.
    pub ocr: Option<String>,
    pub qr: Option<String>,
    pub secret: bool,
    /// Has text that can be pasted in another format.
    pub has_text: bool,
    /// Formatted text as it was copied, and as Markdown once somebody looks at it.
    pub html: Option<String>,
    pub rich: std::cell::OnceCell<String>,
    /// The same, read for drawing.
    pub doc: std::cell::OnceCell<std::rc::Rc<carbon_engine::rich::Doc>>,
    /// The error and the pieces in its text, looked for once.
    pub inside: std::cell::OnceCell<crate::work::Inside>,
    pub paths: Vec<String>,
    /// The files a picture was copied from, or the path that was copied as text.
    pub origin: Vec<String>,
    /// Everything a search looks through, in lower case.
    pub hay: String,
    /// Its size, as searches for a size see it.
    pub bytes: u64,
    /// The title Carbon made of its contents, and whether somebody gave it another name.
    pub auto: String,
    pub named: bool,
}

impl Clip {
    /// Plain words with nothing else known about them.
    pub fn plain(body: &str) -> Clip {
        Clip { id: body.into(), kind: Kind::Text, title: body.into(), body: body.into(), mono: false, app: String::new(), group: "Today".into(), facts: vec![], swatch: None, file: None, picture: None, favorite: false, when: None, size: None, ocr: None, qr: None, secret: false, has_text: true, paths: vec![], origin: vec![], html: None, rich: Default::default(), doc: Default::default(), inside: Default::default(), hay: crate::ui::fold(body), bytes: body.len() as u64, auto: body.into(), named: false }
    }
    pub fn doc(&self) -> Option<std::rc::Rc<carbon_engine::rich::Doc>> {
        let html = self.html.as_ref()?;
        Some(self.doc.get_or_init(|| std::rc::Rc::new(carbon_engine::rich::read(html))).clone()).filter(|d| !d.is_empty())
    }
    pub fn formatted(&self) -> Option<&str> {
        let html = self.html.as_ref()?;
        Some(&**self.rich.get_or_init(|| carbon_engine::paste::html_to_markdown(html))).filter(|x| !x.trim().is_empty())
    }
}

pub struct Snip {
    pub id: String,
    pub icon: &'static Icon,
    /// The icon as stored. Carbon 0.1 kept an emoji here.
    pub icon_name: Option<String>,
    pub name: String,
    pub keyword: String,
    pub body: String,
    pub tags: Vec<String>,
    pub used: u64,
    pub last_used: String,
    pub hay: String,
}

/// Icons a snippet can have, by the name they are stored under.
pub const SNIP_ICONS: [(&str, &Icon); 8] = {
    use crate::icons as i;
    [("Flash", &i::FLASH), ("Mail01", &i::MAIL01), ("Calendar01", &i::CALENDAR01), ("Code", &i::CODE), ("Location01", &i::LOCATION01), ("QuoteUp", &i::QUOTE_UP), ("Link04", &i::LINK04), ("File02", &i::FILE02)]
};
pub fn snip_icon(name: Option<&str>) -> &'static Icon {
    let name = match name.unwrap_or_default() { "📅" => "Calendar01", "📝" => "File02", "💬" => "QuoteUp", "📧" | "✉️" => "Mail01", "📍" => "Location01", "🔗" => "Link04", "💻" => "Code", n => n };
    SNIP_ICONS.iter().find(|(n, _)| *n == name).map_or(&crate::icons::FLASH, |(_, i)| i)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab { #[default] Clips, Snippets }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Paste, Queue, PlainText, Copy, Favorite, Collect, SaveSnippet, Duplicate, ReadText, CopyRead, CopyQr, CopyFound, Inspect, OpenLink, Reveal, Uncollect, PasteError, Split, Unmerge, PastePath, Quote, OpenPage, Table, Remind, RemindAt(u8), RemindPick, RemindNone, More, Edit, Formats, Format(u8), Rename, Jump, SaveFile, TypeOut, Delete, Undo }

pub use carbon_engine::markdown::is as is_markdown;

/// A page of the actions menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Menu { #[default] Actions, Formats, More, Remind, Collections }

/// The window something happens in. Both have a search, a list, a menu and a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum At { #[default] Overlay, Library }

pub struct Body { pub id: String, pub was: String, pub text: TextEdit }

/// Search, list and menus of one window.
pub struct Pane {
    pub query: TextEdit,
    pub tab: Tab,
    pub sel: usize,
    /// The open menu's selected row: the clip's actions, or the collections when `collecting`.
    pub menu: Option<usize>,
    pub menu_page: Menu,
    /// Whether the paste stack is open, and the row under the pointer.
    pub stack: bool,
    pub stack_over: Option<usize>,
    pub starred: bool,
    /// Clips selected together, in the order they were picked.
    /// Shows text as it was copied instead of formatted or decoded.
    pub raw: bool,
    pub picked: Vec<String>,
    pub anchor: usize,
    /// Asking whether to delete the picked clips.
    pub confirm: bool,
    /// The text of the clip on show, which can be changed in place. Made while drawing, so no list
    /// change can forget it.
    pub body: std::cell::RefCell<Option<Body>>,
    /// Whether that text has the keyboard.
    pub writing: bool,
    pub filter: Option<Kind>,
    /// Only clips from this app, or snippets with this tag.
    pub only: Option<String>,
    /// The open filter list's selected row.
    pub picker: Option<usize>,
    /// Whether the card about searching is open, and whether a press keeps it so.
    pub help: bool,
    pub help_held: bool,
    /// Width of the list.
    pub split: f32,
    pub split_hover: bool,
    pub split_drag: Option<f32>,
    /// The app the clip will go to, as shown on the main button.
    pub target: String,
}
impl Pane {
    pub fn new(split: f32) -> Self {
        let mut query = TextEdit::new("");
        query.focused = true;
        Pane { query, tab: Tab::Clips, sel: 0, menu: None, menu_page: Menu::Actions, stack: false, stack_over: None, starred: false, raw: false, picked: vec![], anchor: 0, confirm: false, body: Default::default(), writing: false, filter: None, only: None, picker: None, help: false, help_held: false, split, split_hover: false, split_drag: None, target: String::new() }
    }
}

/// One line of a list: a group title or the item with this index.
#[derive(Clone, Debug, PartialEq)]
pub enum Row { Head(String, bool), Item(usize) }

/// A snippet body split into text and `{placeholder}` runs.
pub fn placeholders(body: &str) -> Vec<(&str, bool)> {
    let (mut out, mut rest) = (Vec::new(), body);
    while let Some(a) = rest.find('{') {
        let Some(n) = rest[a..].find('}') else { break };
        if a > 0 { out.push((&rest[..a], false)) }
        out.push((&rest[a + 1..a + n], true));
        rest = &rest[a + n + 1..];
    }
    if !rest.is_empty() { out.push((rest, false)) }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_placeholders() {
        assert_eq!(placeholders("Hi {name},\n{cursor}"), vec![("Hi ", false), ("name", true), (",\n", false), ("cursor", true)]);
        assert_eq!(placeholders("a { b"), vec![("a { b", false)]);
        assert_eq!(placeholders(""), vec![]);
    }
}
