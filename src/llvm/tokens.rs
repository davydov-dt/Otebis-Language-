//! Native grammar tokens. Reuse lossless lexical boundaries for strings and comments,
//! then combine numeric literals and compound operators without editing the input.
use crate::lexer::{self, Kind};
use crate::parser::ParseError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tag { Word, Number, Literal, Symbol, End }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token<'a> {
    pub tag: Tag,
    pub text: &'a str,
    pub offset: usize,
}

fn number_end(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'_') { i += 1; }
    if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'_') { i += 1; }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) { i += 1; }
        while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'_') { i += 1; }
    }
    // Suffixes are validated by the semantic pass, not silently truncated.
    while b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') { i += 1; }
    i
}

pub(super) fn tokenize(source: &str) -> Result<Vec<Token<'_>>, ParseError> {
    let raw = lexer::lex(source)?;
    let mut output = Vec::new();
    let mut at = 0;
    while let Some(t) = raw.get(at) {
        let start = t.span.start;
        let text = t.text(source);
        if t.kind == Kind::Trivia { at += 1; continue; }
        let (tag, len) = if text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            (Tag::Number, number_end(&source[start..]))
        } else if t.kind == Kind::Identifier {
            (Tag::Word, text.len())
        } else if matches!(t.kind, Kind::Literal | Kind::Lifetime) {
            (Tag::Literal, text.len())
        } else {
            let rest = &source[start..];
            let op = ["..=", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "..", "::"].into_iter().find(|op| rest.starts_with(op));
            (Tag::Symbol, op.map_or(text.len(), str::len))
        };
        let end = start + len;
        output.push(Token { tag, text: &source[start..end], offset: start });
        while raw.get(at).is_some_and(|t| t.span.start < end) { at += 1; }
    }
    output.push(Token { tag: Tag::End, text: "", offset: source.len() });
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_numbers_without_swallowing_ranges_or_operators() {
        let source = "gaz x = 1..=10; x += 2i64; gaz y = 1_000.5e-2f64; // ignore\n 4 != 2";
        let words: Vec<_> = tokenize(source).unwrap().into_iter().map(|t| t.text).collect();
        assert_eq!(words, ["gaz", "x", "=", "1", "..=", "10", ";", "x", "+=", "2i64", ";", "gaz", "y", "=", "1_000.5e-2f64", ";", "4", "!=", "2", ""]);
    }

    #[test]
    fn preserves_literal_and_utf8_word_boundaries() {
        let words = tokenize("gaz число = r#\"bazar\"#; /* hi */").unwrap();
        assert_eq!(words[1].text, "число");
        assert_eq!(words[3].tag, Tag::Literal);
    }
}
