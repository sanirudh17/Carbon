//! Looking into a text for what somebody would want to paste from it: the error in a long log, or the
//! pieces of a list. Both say nothing rather than guess.
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re { ($name:ident, $x:expr) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($x).unwrap()); } }

re!(COLOR, r"\x1b\[[0-9;?]*[A-Za-z]");
// What starts an error, each as its tool writes it.
re!(RUST, r"^error(\[E\d+\])?: ");
re!(PLACED, r"^\s*(?:[A-Za-z]:)?[^\s:()][^:()]*(?::\d+(?::\d+)?|\(\d+(?:,\d+)?\)):? *(?:- )?(?:fatal )?error\b");
re!(THROWN, r"^\s*(?:Uncaught |Unhandled \w+: |Exception in thread .*?|Caused by: |\[?\w*\]? ?)?(?:[A-Za-z_$][\w$]*\.)*[A-Z]\w*(?:Error|Exception)\b(?:\s*\[[A-Z_]+\])?(?::|$)");
re!(PANIC, r"^(?:panic: |fatal error: |thread '.*' (?:\(\d+\) )?panicked at |Segmentation fault|FATAL:|fatal: )");
re!(SAID, r"^(?:\S+ )?(?:ERROR|Error|error)(?:\]|:| -)\s*\S|^npm (?:ERR!|error) \S|^(?:E  +)\S|^\[ERROR\]\s*\S");
re!(TOTAL, r"(?i)^(?:error: (?:could not compile|aborting due to|process didn't exit|test failed)|found \d+ errors?|\d+ errors? generated|npm (?:err!|error) (?:a complete log|code elifecycle|errno))");
re!(FRAME, r#"^\s*(?:at |File "|goroutine |\.\.\. \d+ more)|^\s+\S.*:\d+"#);
// What tools write under an error without it being a step: the marked line of code, and what TypeScript explains.
re!(DRAWN, r"^\s*(?:\d+\s*)?\||^\s*[\^~]+|^\s+(?:Type|Types|The|Property|Argument|Overload|Did you|note:|help:|= )\b|^\s+= ");
re!(FOREIGN, r"node_modules|node:internal|\(internal/|site-packages|<frozen |/rustc/|java\.base/|\bjdk\.internal");

/// The part of a long output that says what went wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Lens { pub text: String, /// Its first line, for a title.
    pub says: String }

/// Finds the first real error in a log, with where it happened. Only for logs of some length in which
/// the error is a small part, so it never offers what is already all there is.
pub fn error_in(log: &str) -> Option<Lens> {
    const LONG: usize = 8;
    if log.len() > 4_000_000 { return None }
    let clean = COLOR.replace_all(log, "").replace("\r\n", "\n");
    let lines: Vec<&str> = clean.lines().map(str::trim_end).collect();
    let filled = lines.iter().filter(|l| !l.is_empty()).count();
    if filled < LONG { return None }
    let (from, to, says) = python(&lines).or_else(|| found(&lines))?;
    let part = &lines[from..to];
    // An error that is most of the text needs no lens.
    if part.iter().filter(|l| !l.is_empty()).count() * 10 > filled * 7 { return None }
    let indent = part.iter().filter(|l| !l.is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    let text = part.iter().map(|l| l.get(indent..).unwrap_or("")).collect::<Vec<_>>().join("\n").trim_end().to_owned();
    Some(Lens { text, says })
}

/// Python puts the message last. With errors that led to others, the last one is what was seen.
fn python(lines: &[&str]) -> Option<(usize, usize, String)> {
    let start = lines.iter().rposition(|l| l.trim_start().starts_with("Traceback (most recent call last)"))?;
    let deep = lines[start].len() - lines[start].trim_start().len();
    let end = (start + 1..lines.len()).find(|n| { let l = lines[*n]; !l.is_empty() && l.len() - l.trim_start().len() <= deep })?;
    let says = lines[end].trim().to_owned();
    // The whole way there if it is short, else only its last own step.
    if end - start <= 14 { return Some((start, end + 1, says)) }
    let step = |n: &usize| lines[*n].trim_start().starts_with("File \"");
    let own = (start..end).rev().filter(step).find(|n| !FOREIGN.is_match(lines[*n])).or_else(|| (start..end).rev().find(step))?;
    Some((if end - own <= 14 { own } else { end }, end + 1, says))
}

fn found(lines: &[&str]) -> Option<(usize, usize, String)> {
    // The sure signs first; a line that only says "error" counts when there is none of them.
    let sure = |l: &str| (RUST.is_match(l) || PLACED.is_match(l) || THROWN.is_match(l) || PANIC.is_match(l)) && !TOTAL.is_match(l);
    let start = lines.iter().position(|l| sure(l)).or_else(|| lines.iter().position(|l| SAID.is_match(l) && !TOTAL.is_match(l)))?;
    let head = lines[start];
    let mut end = start + 1;
    if RUST.is_match(head) || head.starts_with("thread '") {
        // A block of its own, up to the empty line after it.
        while end < lines.len() && !lines[end].is_empty() && end - start < 40 { end += 1 }
    } else {
        // What belongs to it: its steps, those in other people's code left out once there are some, and the lines
        // compilers draw under a place.
        let mut steps = 0;
        while end < lines.len() && end - start < 30 {
            let l = lines[end];
            let step = FRAME.is_match(l);
            if l.is_empty() || sure(l) && !l.trim_start().starts_with("Caused by") { break }
            if step { steps += 1; if steps > 6 || steps > 1 && FOREIGN.is_match(l) { break } }
            else if !(steps == 0 && DRAWN.is_match(l) || SAID.is_match(l) && SAID.is_match(head) || l.trim_start().starts_with("Caused by")) { break }
            end += 1;
        }
    }
    Some((start, end, head.trim().to_owned()))
}

/// The pieces of a list, for pasting one after the other: lines, cells of a small table, or words between
/// commas or semicolons. At least two, and no more than anybody would fill in.
pub fn pieces(text: &str) -> Option<Vec<String>> {
    const MOST: usize = 200;
    if text.len() > 200_000 { return None }
    let clean = |p: &str| p.trim().trim_matches(|c: char| c == '\u{feff}' || c == '\u{a0}').to_owned();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let cut: Vec<String> = if text.contains('\t') && lines.iter().any(|l| l.trim().contains('\t')) {
        lines.iter().flat_map(|l| l.split('\t')).map(clean).collect()
    } else if lines.len() > 1 {
        // The marks of a list aren't part of what it lists, if every line has one.
        re!(MARK, r"^\s*(?:[-*•]|\d{1,3}[.)]|\[[ xX]\])\s+");
        let listed = lines.iter().all(|l| MARK.is_match(l));
        lines.iter().map(|l| if listed { clean(&MARK.replace(l, "")) } else { clean(l) }).collect()
    } else {
        let line = lines.first()?;
        let by = [';', ','].into_iter().find(|c| line.contains(*c))?;
        let parts = cells(line, by);
        // Prose has commas too; what it has between them is long.
        if by == ',' && (parts.len() < 3 && !line.contains('@') || parts.iter().any(|p| p.split_whitespace().count() > 5)) { return None }
        parts
    };
    let cut: Vec<String> = cut.into_iter().filter(|p| !p.is_empty()).collect();
    (cut.len() > 1 && cut.len() <= MOST).then_some(cut)
}
/// Splits at `by`, except between quotes, as CSV does.
fn cells(line: &str, by: char) -> Vec<String> {
    let (mut out, mut now, mut quoted) = (vec![], String::new(), false);
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => { now.push('"'); it.next(); }
            '"' if quoted || now.trim().is_empty() => quoted = !quoted,
            c if c == by && !quoted => out.push(std::mem::take(&mut now).trim().to_owned()),
            c => now.push(c),
        }
    }
    // A quote that never ends was no quote.
    if quoted { return line.split(by).map(|p| p.trim().to_owned()).collect() }
    out.push(now.trim().to_owned());
    out
}

/// The page something was copied from, as browsers write it in front of formatted text.
pub fn page_of(html: &str) -> Option<String> {
    let head = &html[..html.char_indices().map(|c| c.0).find(|n| *n >= 6000).unwrap_or(html.len())];
    let line = head.lines().take(12).find_map(|l| l.trim().strip_prefix("SourceURL:"))?;
    web_address(line)
}
/// A page's address as it is kept.
pub fn web_address(line: &str) -> Option<String> {
    let mut u = url::Url::parse(line.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())?;
    // Never keep a name and password somebody had in an address.
    let _ = (u.set_username(""), u.set_password(None));
    Some(u.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn noise(n: usize) -> String { (0..n).map(|n| format!("   Compiling thing-{n} v0.1.{n}\n")).collect() }

    #[test]
    fn finds_the_error_each_tool_writes() {
        for (what, error, says, without) in [
            ("rust", "error[E0308]: mismatched types\n  --> src/main.rs:4:9\n   |\n4  |     let x: i32 = \"a\";\n   |                  ^^^ expected `i32`\n\n", "error[E0308]: mismatched types", "could not compile"),
            ("typescript", "src/app.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.\n", "src/app.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.", "Compiling"),
            ("gcc", "main.c:7:5: error: expected ';' before 'return'\n    7 |     return 0;\n      |     ^~~~~~\n", "main.c:7:5: error: expected ';' before 'return'", "Compiling"),
            ("node", "TypeError: Cannot read properties of undefined (reading 'id')\n    at load (C:\\app\\src\\db.js:14:9)\n    at Module._compile (node:internal/modules/cjs/loader:1105:14)\n    at node:internal/main:17:47\n", "TypeError: Cannot read properties of undefined (reading 'id')", "node:internal/main"),
            ("java", "Exception in thread \"main\" java.lang.IllegalStateException: closed\n\tat com.a.Main.run(Main.java:12)\nCaused by: java.io.IOException: gone\n\tat com.a.Io.read(Io.java:3)\n", "Exception in thread \"main\" java.lang.IllegalStateException: closed", "Compiling"),
            ("go", "panic: runtime error: index out of range [5] with length 3\n\n", "panic: runtime error: index out of range [5] with length 3", "Compiling"),
            ("npm", "npm ERR! code ENOENT\nnpm ERR! syscall open\n", "npm ERR! code ENOENT", "Compiling"),
        ] {
            let log = format!("{}{error}{}error: could not compile `thing` (bin \"thing\") due to 1 previous error\n", noise(20), noise(3));
            let lens = error_in(&log).unwrap_or_else(|| panic!("{what}: nothing found"));
            assert_eq!(lens.says, says, "{what}");
            assert!(lens.text.starts_with(says) && !lens.text.contains(without), "{what}: {}", lens.text);
        }
    }
    #[test]
    fn keeps_where_it_happened() {
        let log = format!("{}error[E0425]: cannot find value `y`\n --> src/lib.rs:9:5\n  |\n9 |     y\n  |     ^\n\n{}", noise(12), noise(12));
        assert_eq!(error_in(&log).unwrap().text, "error[E0425]: cannot find value `y`\n --> src/lib.rs:9:5\n  |\n9 |     y\n  |     ^");
        let log = format!("{}\x1b[31mTypeError: no\x1b[0m\r\n    at go (a.js:1:2)\r\n{}", noise(12), noise(2));
        assert_eq!(error_in(&log).unwrap().text, "TypeError: no\n    at go (a.js:1:2)", "colors and line ends are left out");
    }
    #[test]
    fn python_says_it_last() {
        let short = format!("{}Traceback (most recent call last):\n  File \"a.py\", line 3, in <module>\n    go()\nValueError: bad\n{}", noise(9), noise(2));
        let l = error_in(&short).unwrap();
        assert_eq!((l.says.as_str(), l.text.lines().count()), ("ValueError: bad", 4));
        let deep: String = (0..12).map(|n| format!("  File \"C:\\\\py\\\\site-packages\\\\lib{n}.py\", line {n}, in f\n    f()\n")).collect();
        let long = format!("{}Traceback (most recent call last):\n  File \"a.py\", line 3, in <module>\n    go()\n{}  File \"mine.py\", line 8, in go\n    x\nKeyError: 'x'\n", noise(4), deep);
        assert_eq!(error_in(&long).unwrap().text, "File \"mine.py\", line 8, in go\n    x\nKeyError: 'x'".replacen("File", "  File", 1));
    }
    #[test]
    fn says_nothing_without_a_clear_error() {
        assert_eq!(error_in(&noise(40)), None);
        assert_eq!(error_in("TypeError: no\n    at a.js:1:2"), None, "it is all there is");
        let prose = "We talked about the error budget for the year.\nNobody made an error, and the errors: none.\n".repeat(8);
        assert_eq!(error_in(&prose), None);
        let code = "fn read() -> Result<(), Error> {\n    let error = 1;\n    log::error!(\"x\");\n    Err(Error::new())\n}\nimpl From<io::Error> for MyError {\n    // error handling\n}\n".repeat(4);
        assert_eq!(error_in(&code), None);
        assert_eq!(error_in("warning: unused\n0 errors generated\nok\nok\nok\nok\nok\nok\nok\nok"), None);
    }
    #[test]
    fn takes_lists_apart() {
        let of = |s: &str| pieces(s).unwrap_or_default().join("|");
        assert_eq!(of("Priya Sharma\r\npriya@example.com\r\n\r\nChennai\r\n"), "Priya Sharma|priya@example.com|Chennai");
        assert_eq!(of("- one\n- two\n- three"), "one|two|three");
        assert_eq!(of("1. one\n2) two"), "one|two");
        assert_eq!(of("- one\ntwo"), "- one|two", "marks go only when all have one");
        assert_eq!(of("Name\tMail\nA B\ta@b.c"), "Name|Mail|A B|a@b.c");
        assert_eq!(of("red, green, blue"), "red|green|blue");
        assert_eq!(of("\"Smith, J\",\"say \"\"hi\"\"\",12"), "Smith, J|say \"hi\"|12");
        assert_eq!(of("a@b.c, d@e.f"), "a@b.c|d@e.f");
        assert_eq!(of("one; two"), "one|two");
        for no in ["one word", "", "Hello, world", "I went to the shop on Monday, then home, and it rained all of the day.", "\n\n"] { assert_eq!(pieces(no), None, "{no}") }
    }
    #[test]
    fn knows_the_page_something_came_from() {
        let page = |u: &str| page_of(&format!("Version:0.9\r\nStartHTML:0000000105\r\nSourceURL:{u}\r\n<html><body>x</body></html>"));
        assert_eq!(page("https://x.com/a/status/12?s=20").as_deref(), Some("https://x.com/a/status/12?s=20"));
        assert_eq!(page("https://me:secret@example.com/a").as_deref(), Some("https://example.com/a"));
        for no in ["about:blank", "file:///C:/a.html", "chrome-extension://abc/x", ""] { assert_eq!(page(no), None, "{no}") }
        assert_eq!(page_of("<p>SourceURL: https://a.b is written here</p>"), None);
    }
}
