//! Lower Otebis tokens into native Rust source, preserving all trivia and literals.
use crate::lexer::Kind;
use crate::parser::{parse, ParseError};

fn keyword(word: &str) -> Option<&'static str> {
    Some(match word {
        "gaz" => "let",
        "v_pol" => "mut",
        "koroche" => "fn",
        "otebis" => "return",
        "tashi" => "use",
        "esli" => "if",
        "inache" => "else",
        "poka" => "while",
        "kruti" => "for",
        "hvatit" => "break",
        "dalshe" => "continue",
        "itd" => "..=",
        "razberi" => "match",
        "zaebis" => "Ok",
        "ne_vyvez" => "Err",
        "ti_pon" => "?",
        "pofig" => "let _ =",
        _ => return None,
    })
}

/// Lower source to Rust. The backend performs the complete Rust grammar and
/// type/borrow checks; this front end owns Otebis keywords and structured syntax.
/// Newlines stay unchanged, but generated Rust columns can differ.
pub fn lower(source: &str) -> Result<String, ParseError> {
    let tree = parse(source)?;
    let mut output = String::with_capacity(source.len());
    for (index, token) in tree.tokens.iter().enumerate() {
        let text = token.text(source);
        output.push_str(if token.kind == Kind::Identifier {
            // Bare `otebis zaebis;` is the success-return shorthand for a
            // unit function. Result-producing functions spell `zaebis(value)`.
            let previous = tree.tokens[..index].iter().rev().find(|t| t.kind != Kind::Trivia);
            let next = tree.tokens[index + 1..].iter().find(|t| t.kind != Kind::Trivia);
            if text == "zaebis" && previous.is_some_and(|t| t.text(source) == "otebis")
                && next.is_some_and(|t| matches!(t.text(source), ";" | "}")) {
                "()"
            } else {
                keyword(text).unwrap_or(text)
            }
        } else {
            text
        });
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_core_declarations() {
        assert_eq!(lower("koroche add(a:i32,b:i32)->i32 { gaz v_pol x = a; x += b; otebis x; }").unwrap(),
                   "fn add(a:i32,b:i32)->i32 { let mut x = a; x += b; return x; }");
    }

    #[test]
    fn lowers_conditionals() {
        assert_eq!(lower("esli x > 0 { otebis 1; } inache { otebis 0; }").unwrap(),
                   "if x > 0 { return 1; } else { return 0; }");
    }

    #[test]
    fn lowers_loops_and_loop_control() {
        assert_eq!(lower("poka ready { kruti i in items { esli i == 0 { dalshe; } hvatit; } }").unwrap(),
                   "while ready { for i in items { if i == 0 { continue; } break; } }");
    }

    #[test]
    fn lowers_inclusive_itd_range() {
        assert_eq!(lower("kruti i in 1 itd 10 { } ").unwrap(), "for i in 1 ..= 10 { } ");
    }

    #[test]
    fn lowers_razberi_patterns() {
        assert_eq!(lower("razberi n { 0 => 10, _ => 5 }").unwrap(), "match n { 0 => 10, _ => 5 }");
    }

    #[test]
    fn lowers_result_constructors_and_unit_return() {
        assert_eq!(lower("otebis zaebis(42); otebis ne_vyvez(\"oops\"); otebis /* done */ zaebis;").unwrap(),
                   "return Ok(42); return Err(\"oops\"); return /* done */ ();");
    }

    #[test]
    fn lowers_ti_pon_to_error_propagation() {
        assert_eq!(lower("gaz n = input.parse::<i32>() ti_pon;").unwrap(), "let n = input.parse::<i32>() ?;");
    }

    #[test]
    fn lowers_explicit_ignored_result() {
        assert_eq!(lower("pofig run_work();").unwrap(), "let _ = run_work();");
    }

    #[test]
    fn leaves_comments_literals_and_substrings_unchanged() {
        let input = "gaz gazelle = r#\"koroche gaz\"#; // otebis\n/* v_pol */ gaz r#gaz = 'я';";
        assert_eq!(lower(input).unwrap(), "let gazelle = r#\"koroche gaz\"#; // otebis\n/* v_pol */ let r#gaz = 'я';");
    }
}
