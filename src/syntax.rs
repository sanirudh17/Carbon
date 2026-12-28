//! Small language-agnostic highlighter: keywords, types, calls, strings, numbers, comments.
use crate::theme::Theme;
use rune::{Color, Span};

const WORDS: &str = " abstract as async await break case catch class const continue crate def default defer delete do dyn elif else enum export extends false final finally fn for from func function go if impl implements import in instanceof interface is lambda let loop match mod move mut namespace new nil None not null or and package pass private protected pub public raise ref return self Self static struct super switch this throw trait true True False try type typeof undefined union unsafe use using var void where while with yield ";
const TYPES: &str = " bool boolean byte char double f32 f64 float i8 i16 i32 i64 int isize long number str string u8 u16 u32 u64 usize ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Keyword, Type, Call, Str, Number, Comment }

pub fn tokens(src: &str) -> Vec<(usize, usize, Kind)> {
    let b = src.as_bytes();
    let (mut i, mut out) = (0, Vec::new());
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        let start = i;
        let c = b[i];
        let two = b.get(i..i + 2).unwrap_or(&[]);
        let line_start = src[..i].rsplit('\n').next().is_none_or(|l| l.trim().is_empty());
        if two == b"//" && (i == 0 || b[i - 1] != b':') || (c == b'#' && line_start && b.get(i + 1).is_some_and(|c| *c == b' ' || *c == b'!')) || (two == b"--" && line_start) {
            while i < b.len() && b[i] != b'\n' { i += 1 }
            out.push((start, i, Kind::Comment));
        } else if two == b"/*" {
            i = src[i + 2..].find("*/").map_or(b.len(), |n| i + n + 4);
            out.push((start, i, Kind::Comment));
        } else if c == b'"' || c == b'`' || (c == b'\'' && src[i + 1..].bytes().take(40).take_while(|c| *c != b'\n').any(|c| c == b'\'')) {
            i += 1;
            while i < b.len() && b[i] != c && (c == b'`' || b[i] != b'\n') { i += if b[i] == b'\\' { 2 } else { 1 } }
            i = (i + 1).min(b.len());
            while !src.is_char_boundary(i) { i += 1 }
            out.push((start, i, Kind::Str));
        } else if c.is_ascii_digit() {
            while i < b.len() && (word(b[i]) || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))) { i += 1 }
            out.push((start, i, Kind::Number));
        } else if word(c) {
            while i < b.len() && word(b[i]) { i += 1 }
            let w = &src[start..i];
            let is = |set: &str| set.split(' ').any(|x| x == w);
            if is(WORDS) { out.push((start, i, Kind::Keyword)) }
            else if is(TYPES) || (c.is_ascii_uppercase() && w.bytes().any(|c| c.is_ascii_lowercase())) { out.push((start, i, Kind::Type)) }
            else if b.get(i) == Some(&b'(') { out.push((start, i, Kind::Call)) }
        } else {
            i += 1;
            while !src.is_char_boundary(i) { i += 1 }
        }
    }
    out
}

pub fn color(k: &Theme, kind: Kind) -> Color {
    match kind {
        Kind::Keyword => k.syn_keyword, Kind::Type => k.syn_type, Kind::Call => k.syn_fn,
        Kind::Str => k.syn_string, Kind::Number => k.syn_number, Kind::Comment => k.syn_comment,
    }
}
pub fn spans(k: &Theme, src: &str) -> Vec<Span> {
    tokens(src).into_iter().map(|(a, b, kind)| Span::new(a, b).color(color(k, kind))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(s: &str) -> Vec<(&str, Kind)> { tokens(s).into_iter().map(|(a, b, k)| (&s[a..b], k)).collect() }
    #[test]
    fn rust_line() {
        assert_eq!(kinds("fn row(clip: &Clip, on: bool) { 38.0 } // x"), vec![
            ("fn", Kind::Keyword), ("row", Kind::Call), ("Clip", Kind::Type), ("bool", Kind::Type), ("38.0", Kind::Number), ("// x", Kind::Comment)]);
    }
    #[test]
    fn never_splits_characters() {
        for s in ["\"é", "'é'x", "\"a\\é\"", "“quoted”", "#é", "https://é.com // é", "\"\\"] { for (a, b, _) in tokens(s) { let _ = &s[a..b.min(s.len())]; } }
    }
    #[test]
    fn urls_are_not_comments() { assert!(kinds("see https://a.dev/x").iter().all(|(_, k)| *k != Kind::Comment)); }
}
