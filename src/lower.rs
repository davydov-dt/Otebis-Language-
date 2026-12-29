//! Lower Otebis tokens into native Rust source, preserving all trivia and literals.
use crate::lexer::{Kind, Token};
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

// Count top-level arguments in a balanced call. Commas inside nested groups
// and strings are ignored. Trailing commas do not create an argument.
fn call_arguments(source: &str, tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    let mut count = 0usize;
    let mut nonempty = false;
    for t in &tokens[open + 1..] {
        if t.kind == Kind::Trivia { continue; }
        if t.kind == Kind::Punctuation {
            match t.text(source) {
                "(" | "[" | "{" => { depth += 1; nonempty = true; continue; }
                ")" if depth == 0 => break,
                ")" | "]" | "}" => { depth -= 1; continue; }
                "," if depth == 0 => { if nonempty { count += 1; } nonempty = false; continue; }
                _ => {}
            }
        }
        nonempty = true;
    }
    count + usize::from(nonempty)
}

/// Lower source to Rust. The backend performs the complete Rust grammar and
/// type/borrow checks; this front end owns Otebis keywords and structured syntax.
/// Newlines stay unchanged, but generated Rust columns can differ.
pub fn lower(source: &str) -> Result<String, ParseError> {
    let tree = parse(source)?;
    let mut output = String::with_capacity(source.len());
    let mut display_arg = None;
    for (index, token) in tree.tokens.iter().enumerate() {
        let text = token.text(source);
        if token.kind == Kind::Identifier && matches!(text, "bazar" | "pizdec") {
            let next = tree.tokens[index + 1..].iter().position(|t| t.kind != Kind::Trivia).map(|offset| index + 1 + offset);
            if let Some(open) = next.filter(|&i| tree.tokens[i].text(source) == "(") {
                output.push_str(if text == "bazar" { "println!" } else { "panic!" });
                if call_arguments(source, &tree.tokens, open) == 1 { display_arg = Some(open); }
                continue;
            }
        }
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
        if display_arg == Some(index) {
            output.push_str("\"{}\", ");
            display_arg = None;
        }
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
    fn bazar_handles_values_formatting_and_nested_calls() {
        assert_eq!(lower("bazar(speed); bazar(\"x {}\", f(1,2)); bazar(); bazar({ foo(1,2) });").unwrap(),
                   "println!(\"{}\", speed); println!(\"x {}\", f(1,2)); println!(); println!(\"{}\", { foo(1,2) });");
        assert_eq!(lower("bazar(\"literal {braces}\",);").unwrap(), "println!(\"{}\", \"literal {braces}\",);");
    }

    #[test]
    fn pizdec_panics_with_context() {
        assert_eq!(lower("pizdec(\"bad\"); pizdec(\"oops {}\", x);").unwrap(),
                   "panic!(\"{}\", \"bad\"); panic!(\"oops {}\", x);");
    }

    #[test]
    fn leaves_comments_literals_and_substrings_unchanged() {
        let input = "gaz gazelle = r#\"koroche gaz\"#; // otebis\n/* v_pol */ gaz r#gaz = 'я';";
        assert_eq!(lower(input).unwrap(), "let gazelle = r#\"koroche gaz\"#; // otebis\n/* v_pol */ let r#gaz = 'я';");
    }
}
