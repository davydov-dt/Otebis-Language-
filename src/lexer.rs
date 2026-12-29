//! Lossless lexer: only identifier tokens may subsequently become Otebis keywords.
use std::fmt;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Identifier,
    Trivia,
    Literal,
    Lifetime,
    Punctuation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
}

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.span.clone()]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub offset: usize,
    pub message: &'static str,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (byte {})", self.message, self.offset)
    }
}

impl std::error::Error for LexError {}

fn ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn ident_continue(c: char) -> bool {
    ident_start(c) || c.is_numeric()
}

fn raw_prefix(s: &str) -> Option<(usize, usize)> {
    let prefix = if s.starts_with("br") || s.starts_with("cr") {
        2
    } else if s.starts_with('r') {
        1
    } else {
        return None;
    };
    let hashes = s[prefix..].bytes().take_while(|&b| b == b'#').count();
    if s.as_bytes().get(prefix + hashes) == Some(&b'"') {
        Some((prefix + hashes + 1, hashes))
    } else {
        None
    }
}

fn quoted_end(source: &str, body: usize, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (offset, ch) in source[body..].char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Some(body + offset + ch.len_utf8());
        }
    }
    None
}

fn consume_ident(s: &str) -> usize {
    s.char_indices()
        .take_while(|&(_, c)| ident_continue(c))
        .last()
        .map_or(0, |(i, c)| i + c.len_utf8())
}

fn apostrophe(s: &str) -> (Kind, usize) {
    // Distinguish Rust-compatible lifetimes/labels from character literals.
    let Some(c) = s[1..].chars().next() else {
        return (Kind::Punctuation, 1);
    };
    if ident_start(c) {
        let n = 1 + consume_ident(&s[1..]);
        if s.as_bytes().get(n) == Some(&b'\'') {
            (Kind::Literal, n + 1)
        } else {
            (Kind::Lifetime, n)
        }
    } else if let Some(end) = quoted_end(s, 1, '\'') {
        (Kind::Literal, end)
    } else {
        (Kind::Punctuation, 1)
    }
}

/// Tokenize a UTF-8 input without altering any text, including comments and strings.
pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    let mut tokens = Vec::new();
    let mut pos = 0;
    while pos < source.len() {
        let rest = &source[pos..];
        let first = rest.chars().next().expect("nonempty suffix");
        let (kind, len) = if first.is_whitespace() {
            let len = rest.char_indices().take_while(|(_, c)| c.is_whitespace()).last()
                .map_or(0, |(i, c)| i + c.len_utf8());
            (Kind::Trivia, len)
        } else if rest.starts_with("//") {
            (Kind::Trivia, rest.find('\n').unwrap_or(rest.len()))
        } else if rest.starts_with("/*") {
            let mut depth = 1usize;
            let mut cursor = 2;
            while cursor < rest.len() && depth > 0 {
                if rest[cursor..].starts_with("/*") { depth += 1; cursor += 2; }
                else if rest[cursor..].starts_with("*/") { depth -= 1; cursor += 2; }
                else { cursor += rest[cursor..].chars().next().unwrap().len_utf8(); }
            }
            if depth != 0 { return Err(LexError { offset: pos, message: "unterminated block comment" }); }
            (Kind::Trivia, cursor)
        } else if let Some((body, hashes)) = raw_prefix(rest) {
            let close = format!("\"{}", "#".repeat(hashes));
            let end = rest[body..].find(&close).ok_or(LexError { offset: pos, message: "unterminated raw string" })?;
            (Kind::Literal, body + end + close.len())
        } else if first == '"' || rest.starts_with("b\"") || rest.starts_with("c\"") {
            let body = if first == '"' {1} else {2};
            (Kind::Literal, quoted_end(rest, body, '"').ok_or(LexError { offset: pos, message: "unterminated string" })?)
        } else if rest.starts_with("b'") {
            (Kind::Literal, quoted_end(rest, 2, '\'').ok_or(LexError { offset: pos, message: "unterminated byte literal" })?)
        } else if first == '\'' {
            apostrophe(rest)
        } else if rest.starts_with("r#") && rest[2..].chars().next().is_some_and(ident_start) {
            // Raw Rust identifiers remain an escape for reserved words.
            (Kind::Literal, 2 + consume_ident(&rest[2..]))
        } else if ident_start(first) {
            (Kind::Identifier, consume_ident(rest))
        } else {
            (Kind::Punctuation, first.len_utf8())
        };
        debug_assert!(len > 0 && rest.is_char_boundary(len));
        tokens.push(Token { kind, span: pos..pos + len });
        pos += len;
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexer_is_lossless() {
        let input = "gaz переменная = 12; // otebis\n/* outer /* nested */ end */\nlet s = r###\"gaz \"# inside\"###; let q = \"otebis \\\"\"; let c = 'я'; let b = b'x'; 'gaz: loop {}";
        let tokens = lex(input).unwrap();
        assert_eq!(tokens.iter().map(|t| t.text(input)).collect::<String>(), input);
        assert!(tokens.iter().any(|t| t.kind == Kind::Lifetime && t.text(input) == "'gaz"));
        assert!(tokens.iter().any(|t| t.kind == Kind::Literal && t.text(input) == "'я'"));
    }

    #[test]
    fn strings_comments_and_raw_id_are_not_identifiers() {
        let input = "gaz /* gaz */ br#\"gaz\"# \"gaz\" r#gaz // gaz\n";
        let identifiers: Vec<_> = lex(input).unwrap().into_iter().filter(|t| t.kind == Kind::Identifier).map(|t| t.text(input)).collect();
        assert_eq!(identifiers, ["gaz"]);
    }

    #[test]
    fn unterminated_constructs_are_reported() {
        for (input, message) in [("a /* broken", "unterminated block comment"), ("\"missing", "unterminated string"), ("r##\"missing\"#", "unterminated raw string")] {
            assert_eq!(lex(input).unwrap_err().message, message);
        }
    }
}
