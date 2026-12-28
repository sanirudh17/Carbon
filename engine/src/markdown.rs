//! Whether words are written in Markdown, and how they are read then.
use regex::Regex;
use std::borrow::Cow;
use std::sync::OnceLock;

macro_rules! re { ($p:literal) => {{ static X: OnceLock<Regex> = OnceLock::new(); X.get_or_init(|| Regex::new($p).expect("a pattern of our own")) }}; }

/// Whether it is worth showing formatted: something in it only means something in Markdown. One line that happens
/// to begin with a number or a dash doesn't, nor do the comments of a script.
pub fn is(s: &str) -> bool {
    thread_local!(static LAST: std::cell::Cell<(u64, bool)> = const { std::cell::Cell::new((0, false)) });
    let (at, (was, yes)) = (mark(s), LAST.get());
    if at == was { return yes }
    let yes = score(s) >= 2;
    LAST.set((at, yes));
    yes
}
/// Whether it is a document in Markdown beyond doubt, also with code in it.
pub fn surely(s: &str) -> bool { score(s) >= 3 }

/// `tidy` words and whether their lines count, kept while the same clip is on show: it is drawn many times a second.
pub fn shown(s: &str) -> (String, bool) {
    thread_local!(static LAST: std::cell::RefCell<(u64, String, bool)> = const { std::cell::RefCell::new((0, String::new(), false)) });
    let at = mark(s);
    LAST.with_borrow_mut(|x| {
        if x.0 != at { *x = (at, tidy(s).into_owned(), lines_count(s)) }
        (x.1.clone(), x.2)
    })
}
fn mark(s: &str) -> u64 { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); s.hash(&mut h); h.finish() | 1 }

/// How much speaks for Markdown: from 3 it is certain, below 2 it is chance.
fn score(s: &str) -> usize {
    let t = s.trim();
    if t.is_empty() || t.starts_with("#!") || diff(t) { return 0 }
    if fenced(t) { return 3 }
    let lines: Vec<&str> = t.lines().collect();
    // The same signs mean other things in scripts, settings and lists of commands.
    if coded(&lines) { return 0 }
    let mut n = 0;
    let head = |l: &&&str| re!(r"^ {0,3}#{1,6}[ \t]+\S").is_match(l);
    n += match lines.iter().filter(head).count() { 0 => 0, 1 if lines.len() == 1 => if t.starts_with("##") { 2 } else { 0 }, 1 => 2, _ => 3 };
    n += list(&lines);
    // Lone lines like that are the prompts of a terminal.
    let quote = |l: &str| re!(r"^ {0,3}> ?\S").is_match(l);
    n += if lines.windows(2).any(|w| quote(w[0]) && quote(w[1])) { 2 } else { usize::from(lines.iter().any(|l| quote(l))) };
    n += lines.windows(2).enumerate().filter(|(i, w)| titled(i.checked_sub(1).map(|i| lines[i]), w[0], w[1])).count().min(1) * 2;
    // A table has a line of dashes under its heading; anything else between bars is a drawing.
    if lines.windows(2).any(|w| w[0].contains('|') && w[1].contains('|') && re!(r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$").is_match(w[1])) { n += 3 }
    if re!(r"(^|[^\w*\\/])\*\*[^\s*]([^*\n]*[^\s*])?\*\*($|[^\w*/])").is_match(t) { n += 2 }
    if re!(r"(^|[^\w~])~~[^\s~]([^~\n]*[^\s~])?~~($|[^\w~])").is_match(t) { n += 2 }
    if re!(r"(^|[^\w\])])!?\[[^\]\n]*\]\(([a-zA-Z][\w+.-]*:|/|\./|\.\./|#|[\w%-]+[./])[^)\s]*( [^)\n]*)?\)").is_match(t) { n += 2 }
    if re!(r"(^|[^\w`$])`[^`\s]([^`\n]*[^`\s])?`($|[^\w`])").is_match(t) { n += 2 }
    n
}

fn diff(t: &str) -> bool { re!(r"(?m)\A(diff --git |--- a/|Index: )|^@@ -\d+(,\d+)? \+\d+(,\d+)? @@").is_match(t) }
/// A block of code between fences at the start of their lines.
fn fenced(t: &str) -> bool { re!(r"(?m)^ {0,3}(```|~~~)[^`\n]*$").is_match(t) }
/// 2 when at least two points of a list belong together, or one can be ticked off.
fn list(lines: &[&str]) -> usize {
    let point = re!(r"^\s*([-*+]|\d{1,3}[.)])[ \t]+\S");
    if lines.iter().any(|l| re!(r"^\s*[-*+] \[[ xX]\] \S").is_match(l)) { return 2 }
    let mut open = false;
    for l in lines {
        if point.is_match(l) { if open { return 2 } open = true }
        // What is indented still belongs to the point over it.
        else if !l.trim().is_empty() && !l.starts_with([' ', '\t']) { open = false }
    }
    0
}
/// A title with a line of its own under it: `Title` and `=====`. Between two lines it is a banner.
fn titled(over: Option<&str>, title: &str, under: &str) -> bool {
    ruler(under) == Some('=') && title.chars().any(char::is_alphanumeric) && over.is_none_or(|x| x.trim().is_empty())
}
/// What a line across the page is drawn with.
pub fn ruler(l: &str) -> Option<char> {
    let l = l.trim();
    let c = l.chars().next().filter(|c| matches!(c, '=' | '-' | '_' | '*' | '~' | '#' | '+'))?;
    (l.len() >= 3 && l.chars().all(|x| x == c)).then_some(c)
}
/// Whether the lines around the ones that look like headings and lists are those of a script, of settings, or commands.
fn coded(lines: &[&str]) -> bool {
    let rest: Vec<&str> = lines.iter().copied().filter(|l| !l.trim().is_empty() && !re!(r"^\s*(#|>|\d+[.)] )").is_match(l)).collect();
    let code = |l: &&&str| re!(r#"^\s*(-\s+)?([a-z_][\w.-]*|"[^"]+"):(\s+[^\s].{0,60})?$|^\s*[$\w.\[\]"'-]+\s*(=|\+=|:=)\s*\S|[;{}]\s*$|\w\(.*\)\s*$|^\s*(//|/\*|\*/)|^\s*(import|from|export|const|let|var|def|class|return|if|for|while|else|elif|fi|done|then|try|except|sudo|npm|npx|pnpm|yarn|pip|git|cd|echo|docker|apt|apt-get|brew|curl|cargo|mkdir|rm|cp|mv|set|FROM|RUN|COPY|ENV|CMD|WORKDIR|EXPOSE)\b.*[^.!?]$|^\[[\w. -]+\]$"#).is_match(l);
    !rest.is_empty() && rest.iter().filter(code).count() * 2 > rest.len()
}

/// Markdown as it is shown: a line across the page drawn with signs is one, a title between two of them is a title,
/// and nothing between fences changes.
fn tidy(s: &str) -> Cow<'_, str> {
    const DRAWN: [char; 3] = ['=', '#', '+'];
    if !s.lines().any(|l| ruler(l).is_some_and(|c| DRAWN.contains(&c))) { return Cow::Borrowed(s) }
    let lines: Vec<&str> = s.lines().collect();
    let (mut out, mut n, mut fence) = (String::with_capacity(s.len() + 64), 0, false);
    while n < lines.len() {
        let l = lines[n];
        if re!(r"^\s*(```|~~~)").is_match(l) { fence = !fence }
        if let Some(c) = ruler(l).filter(|c| !fence && DRAWN.contains(c)) {
            // Between two such lines stands a title.
            if let (Some(title), Some(end)) = (lines.get(n + 1), lines.get(n + 2)) && ruler(end) == Some(c) && ruler(title).is_none() && title.chars().any(char::is_alphanumeric) {
                out.push_str("\n## "); out.push_str(title.trim().trim_start_matches(['#', ' '])); out.push_str("\n\n"); n += 3; continue
            }
            let under = c == '=' && n > 0 && titled((n > 1).then(|| lines[n - 2]), lines[n - 1], l) && !re!(r"^\s*([-*+>|]|\d+[.)])").is_match(lines[n - 1]);
            if !under { out.push_str("\n---\n\n"); n += 1; continue }
        }
        out.push_str(l); out.push('\n'); n += 1;
    }
    Cow::Owned(out)
}

/// Whether every new line is meant. In a file whose paragraphs were broken at the edge of a page it isn't.
fn lines_count(s: &str) -> bool {
    let (mut full, mut short, mut fence) = (0, 0, false);
    let lines: Vec<&str> = s.lines().collect();
    let wide = |l: &str| l.chars().count();
    // How wide that page was, if there was one.
    let page = lines.iter().map(|l| wide(l)).filter(|n| (60..=130).contains(n)).max().unwrap_or(0);
    for w in lines.windows(2) {
        if re!(r"^\s*(```|~~~)").is_match(w[0]) { fence = !fence; continue }
        let plain = |l: &str| !l.trim().is_empty() && !re!(r"^\s*(#|>|\||```|~~~|[-*+] |\d+[.)] )").is_match(l);
        if fence || !plain(w[1]) || w[0].trim().is_empty() || w[0].starts_with(['#', '|']) { continue }
        // Broken at the edge: the first word of the next line had no room left on this one.
        let (long, next) = (wide(w[0]), wide(w[1].split_whitespace().next().unwrap_or_default()));
        if (50..=130).contains(&long) && long + next + 1 > page.max(60) { full += 1 } else { short += 1 }
    }
    full < 2 || short * 3 > full
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watcher::classify_text_content as kind;
    const SCRIPT: &str = "==================================================\n1. INTRO & LOCAL MOCK NOTICE (0:00 - 0:30)\n==================================================\n\n[START ON: Browser at http://localhost:4200 — press F5 once]\n[HOVER MOUSE OVER: Yellow badge at top-right]\n\nHi everyone. Today I'll give a quick live demo.\n\n==================================================\n2. FEATURE SET HOME (0:30 - 1:10)\n==================================================\n\n[MOVE MOUSE ACROSS: The bar at the top]\n\nIn real SDx, an app never runs standalone.\nFirst, the app asked the host.\n";

    /// What every kind of copy is taken for. `md` and `plain` are both text; only the first is shown formatted.
    #[test]
    fn every_kind_is_told_apart() {
        let all: &[(&str, &[&str])] = &[
            ("md", &[
                "# Title\n\nSome words.\n\n- one\n- two", "### Overview\n\nThis does things.\n\n### Details\n\nIt works.", "Read **this part** first.", "Run `npm install` and wait.", "See [the docs](https://example.com/a) for more.", "[shot.png](t3-attachment://v1/file/a_1) Look at this.",
                "- milk\n- eggs\n- bread", "1. Open it\n2. Press the key\n3. Done", "1. Open it\n\n   It takes a moment.\n\n2. Press the key", "| A | B |\n|---|---|\n| 1 | 2 |", "A | B\n--- | ---\n1 | 2", "> Quoted words\n> over two lines\n\nAnd an answer.",
                "Like this:\n```js\nconst x = 1;\n```\nDone.", "```python\nprint(1)\n```", "- [ ] write it\n", "Release notes\n=============\n\nNothing broke.", "**What I tested**\n- it opens\n- it closes\n\n**What is left**\nNothing.", "This is ~~wrong~~ right.", "## Only a heading",
                "**Name:** Ada\n**Role:** Engineer", "Steps:\n* first `a`\n* then `b`", "Verdict: **not ready**. The `dist` folder has the earlier one.",
            ]),
            ("plain", &[
                SCRIPT, "Please do so", "1. INTRO", "- only one line", "A sum: 2 * 3 * 4 = 24", "2**3**4 is large", "========================", "=== VERSIONS === GOAT 1.0", "Name: Ada Lovelace\nPhone: 555 0100\nCity: London", "Call me at 5.\n- Bob",
                "1. PLAN\n\nWords about it.\n\n2. COST\n\nMore words.", "451973", "[1]", "Select the files from the folder and set them aside", "Update the docs and set the flag", "Delete from the list what you don't need; then return it to me", "Please return the package if (and only if) it is broken; let me know, thanks.",
                "cd C:\\Users\\me\\project", "npm install rune", "package.json", "console.log", "Math.max", "Email: user.name+demo@example.com", "TITLE: Seek Revamp: Glass Polish", "https://", "Let me import the package today, and export the results to you.", "+-----+\n| box |\n+-----+", "/usr/local/bin:/usr/bin", "C:\\no\\such\\file.txt",
                "The class of 2024 (all of it) will return; we hope.", "for (int i) is how it begins", "Dear team,\n\nthe meeting is moved to Friday.\n\nBest,\nAda", "5 > 3 and 2 < 4", "snake_case_name and __init__ are names", "Type of thing = whatever you like", "> go to the page\n  read: ok\n> say hello\n  done", "ls **/*.ts src/**/*.rs",
            ]),
            ("code", &[
                "{ \"a\": 1, \"b\": [2, 3] }", "{\"text\": \"**bold** and `code` and [a](https://b.c)\"}", "{\"a\":1}\n{\"a\":2}", "function add(a, b) {\n  const sum = a + b;\n  return sum;\n}", "SELECT id, name FROM users WHERE active = 1;", "select name from users where id in (1,2)", ".card { color: red; padding: 8px; }", "fn main() { println!(\"hi\"); }",
                "#!/bin/bash\n# build\n# and run\nmake", "# load it\nimport os\n\n# and show it\nx = os.getcwd()\nprint(x)", "def f(x):\n    return x + 1", "for i in range(10):\n    print(i)", "class A:\n    def __init__(self):\n        self.x = 1", "const f = (x) => x * 2", "let mut n = 0", "const { a, b } = props",
                "interface Clip {\n  id: string\n  title: string\n}", "export type Id = string", "public class Main {\n    public static void main(String[] args) {\n    }\n}", "pub struct Clip {\n    id: String,\n}", "@app.route(\"/\")\ndef home():\n    return \"hi\"", "console.log(\"hi\");", "print(\"hello\")", "package main\n\nfunc main() {\n\tfmt.Println(1)\n}",
                "if [ -f a ]; then\n  rm a\nfi", "$name = Get-Content a.txt", "<div class=\"a\"><p>hi</p></div>", "<?xml version=\"1.0\"?>\n<Project Sdk=\"a\">\n</Project>", "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <A>1</A>\n</Project>", "<img src=\"a.png\" />", "[package]\nname = \"carbon\"\nversion = \"0.2.0\"", "API_URL=https://a.b\nPORT=3000",
                "name: build\non:\n  push:\n    branches: main\njobs:\n  test:\n    runs-on: ubuntu", "# the services\nservices:\n  # web\n  web:\n    image: nginx\n    ports:\n      - \"80:80\"", "FROM node:20\n# deps\nRUN npm ci\n# start\nCMD node a.js", "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n- old\n- older\n+ new", "#include <stdio.h>\nint main() { return 0; }",
                "/// See [the docs](https://a.b) and `x`.\n/// **Never** twice.\npub fn x() {\n    run();\n}", "CREATE TABLE a (id INTEGER PRIMARY KEY);", "import { a } from './b'", "from os import path",
            ]),
            ("link", &["https://github.com/a/b", "http://localhost:4200", "localhost:3210", "example.com", "github.com/a/b", "docs.rs/tauri", "www.example.com", "https://example.com/a?b=c#d", "192.168.0.1:8080"]),
            ("email", &["a@example.com", "mailto:dev@example.com", "<first.last+tag@sub.example.co.uk>"]),
            ("color", &["#8b5cf6", "#fff", "#11223344", "rgb(22 22 26 / 68%)", "rgba(1, 2, 3, 0.5)", "hsl(200, 50%, 50%)", "oklch(0.65 0.2 280)", "hwb(194 0% 0%)"]),
            ("file", &["C:\\Windows\\explorer.exe", "\"C:\\Windows\\explorer.exe\"", "C:/Windows/explorer.exe", "C:\\Windows\nC:\\Windows\\explorer.exe"]),
        ];
        let mut wrong = vec![];
        for (want, list) in all {
            for s in *list {
                for app in [None, Some("T3 Code.exe"), Some("WindowsTerminal.exe")] {
                    let got = kind(s, None, None, app);
                    let got = if got != "text" { got } else if is(s) { "md".into() } else { "plain".into() };
                    // A command or a name copied out of an editor may well be code.
                    if got != *want && !(app == Some("T3 Code.exe") && *want == "plain" && got == "code") { wrong.push(format!("{want} taken for {got} from {app:?}: {:?}", s.chars().take(70).collect::<String>())); break }
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }
    #[test]
    fn formatted_text_stays_what_it_is() {
        for (html, words, want) in [
            ("<p>Just <b>this</b></p>", "Just this", "rich_text"), ("<table><tr><td>a</td><td>b</td></tr></table>", "a\tb", "rich_text"), ("<ul><li>a</li><li>b</li></ul>", "a\nb", "rich_text"),
            ("<span style=\"color:#fff\">Only words</span>", "Only words", "text"), ("<a href=\"https://a.b\">https://a.b</a>", "https://a.b", "link"), ("<b>451973</b>", "451973", "text"),
        ] { assert_eq!(kind(words, Some(html), None, Some("msedge.exe")), want, "{html}") }
    }
    #[test]
    fn what_is_drawn_with_signs_reads_as_lines_and_titles() {
        let md = tidy(SCRIPT);
        assert!(md.contains("## 1. INTRO & LOCAL MOCK NOTICE (0:00 - 0:30)\n") && md.contains("## 2. FEATURE SET HOME") && !md.contains("===="), "{md}");
        assert_eq!(tidy("Title\n=====\n\nWords"), "Title\n=====\n\nWords\n", "a title as Markdown has it");
        assert_eq!(tidy("```\n=====\n```\n=====").matches("=====").count(), 1, "code stays as it is");
        assert!(matches!(tidy("a\n\n---\n\nb"), Cow::Borrowed(_)));
    }
    #[test]
    fn new_lines_are_kept_unless_a_page_edge_made_them() {
        assert!(lines_count("[START ON: the browser]\n[HOVER: the badge]") && lines_count("**Name:** Ada\n**Role:** Engineer") && lines_count("One line"));
        assert!(lines_count("A long line somebody wrote in a chat, which goes on for much longer than any page is wide, and on, and on, and on, and on, until it ends.\nAnd another one below it."));
        assert!(!lines_count("# Readme\n\nThis program keeps everything that was copied, so that nothing is\never lost. It opens with a shortcut and shows the newest copies on\ntop, with the older ones under them, sorted by the day they were\nmade on.\n"));
    }
}
