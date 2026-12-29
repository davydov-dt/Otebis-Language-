//! Lossless concrete-syntax tree for delimiter groups. Rust-compatible expressions,
//! pattern matching, types and semantic checking are delegated to the Rust backend.
use crate::lexer::{lex, Kind, Token};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Token(usize),
    Group { open: usize, children: Vec<Node>, close: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxTree {
    pub tokens: Vec<Token>,
    pub roots: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (byte {})", self.message, self.offset)
    }
}

impl std::error::Error for ParseError {}

impl From<crate::lexer::LexError> for ParseError {
    fn from(error: crate::lexer::LexError) -> Self {
        Self { offset: error.offset, message: error.message.into() }
    }
}

fn closer(s: &str) -> Option<&'static str> {
    match s { "(" => Some(")"), "[" => Some("]"), "{" => Some("}"), _ => None }
}

fn parse_group(source: &str, tokens: &[Token], at: &mut usize, until: Option<(usize, &'static str)>, depth: usize) -> Result<(Vec<Node>, Option<usize>), ParseError> {
    const MAX_DEPTH: usize = 256;
    if depth > MAX_DEPTH {
        return Err(ParseError { offset: tokens.get(*at).map_or(source.len(), |t| t.span.start), message: "delimiter nesting exceeds 256 levels".into() });
    }
    let mut children = Vec::new();
    while let Some(token) = tokens.get(*at) {
        let i = *at;
        *at += 1;
        if token.kind == Kind::Punctuation {
            let text = token.text(source);
            if let Some(close) = closer(text) {
                let (nested, end) = parse_group(source, tokens, at, Some((i, close)), depth + 1)?;
                children.push(Node::Group { open: i, children: nested, close: end.expect("group closed") });
                continue;
            }
            if matches!(text, ")" | "]" | "}") {
                if let Some((_, expected)) = until {
                    if text == expected { return Ok((children, Some(i))); }
                    return Err(ParseError { offset: token.span.start, message: format!("expected `{expected}`, found `{text}`") });
                }
                return Err(ParseError { offset: token.span.start, message: format!("unexpected closing delimiter `{text}`") });
            }
        }
        children.push(Node::Token(i));
    }
    if let Some((i, expected)) = until {
        Err(ParseError { offset: tokens[i].span.start, message: format!("unclosed delimiter; expected `{expected}`") })
    } else {
        Ok((children, None))
    }
}

/// Parse balanced groups while preserving exact token locations and trivia.
pub fn parse(source: &str) -> Result<SyntaxTree, ParseError> {
    let tokens = lex(source)?;
    let (roots, _) = parse_group(source, &tokens, &mut 0, None, 0)?;
    Ok(SyntaxTree { tokens, roots })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nests_groups() {
        let tree = parse("{(a)[\"}\"]}").unwrap();
        match &tree.roots[0] {
            Node::Group { children, .. } => assert_eq!(children.len(), 2),
            _ => panic!("expected a group"),
        }
    }

    #[test]
    fn reports_mismatches() {
        let error = parse("gaz x = [1, 2);").unwrap_err();
        assert_eq!(error.offset, 13);
        assert_eq!(error.message, "expected `]`, found `)`");
        assert!(parse("koroche main() {").unwrap_err().message.contains("unclosed"));
    }

    #[test]
    fn excessive_nesting_is_rejected() {
        let input = "(".repeat(258) + &")".repeat(258);
        assert!(parse(&input).unwrap_err().message.contains("nesting"));
    }
}
