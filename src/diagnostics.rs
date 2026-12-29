//! Source diagnostics displayed before the Rust backend is invoked.
use crate::parser::ParseError;
use std::path::Path;

pub fn format_error(path: &Path, source: &str, error: &ParseError) -> String {
    let mut offset = error.offset.min(source.len());
    while !source.is_char_boundary(offset) { offset -= 1; }
    let left = &source[..offset];
    let line = left.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = left.rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[offset..].find('\n').map_or(source.len(), |i| offset + i);
    let excerpt = source[line_start..line_end].trim_end_matches('\r');
    let column = source[line_start..offset].chars().count() + 1;
    let caret: String = source[line_start..offset].chars().map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    let width = line.to_string().len();
    format!("ne_vyvez: {}\n --> {}:{}:{}\n{:width$} |\n{} | {}\n{:width$} | {}^", error.message, path.display(), line, column, "", line, excerpt, "", caret)
}

/// Keep the backend diagnostic intact, but add a compact Otebis explanation for
/// frequently encountered Rust type/borrow errors. Each code has one hint.
pub fn backend_hints(stderr: &str) -> Vec<&'static str> {
    let mut hints = Vec::new();
    for (code, hint) in [
        ("E0382", "ти куда полез? Значение уже передано другому владельцу. Передай ссылку (&value), верни владение или клонируй осознанно."),
        ("E0384", "газ не тот: неизменяемая переменная уже инициализирована. Используй gaz v_pol, если действительно нужна мутация."),
        ("E0499", "по рукам! Две одновременные изменяемые ссылки запрещены. Закончи первое заимствование, прежде чем брать второе."),
        ("E0502", "не мешай: изменяемая ссылка конфликтует с существующей неизменяемой. Раздели времена жизни ссылок."),
        ("E0308", "цифры не сошлись: тип значения не соответствует ожидаемому. Проверь типы и явные преобразования."),
        ("E0425", "ты кого позвал? Имя не определено в этой области видимости. Проверь объявление, tashi и написание."),
        ("E0596", "руки прочь: объект не допускает изменяемое заимствование. Проверь gaz v_pol и тип ссылки."),
    ] {
        if stderr.contains(&format!("error[{code}]")) { hints.push(hint); }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizable_backend_codes_receive_distinct_hints() {
        let hints = backend_hints("error[E0382]: borrow of moved value\nerror[E0308]: mismatched types");
        assert_eq!(hints.len(), 2);
        assert!(hints[0].contains("владельцу"));
        assert!(backend_hints("warning: mention E0382 in text").is_empty());
    }

    #[test]
    fn displays_utf8_line_and_column() {
        let source = "koroche main() {\n    gaz имя = [1);\n}";
        let error = crate::parser::parse(source).unwrap_err();
        let display = format_error(Path::new("demo.ot"), source, &error);
        assert!(display.contains("demo.ot:2:17"), "{display}");
        assert!(display.contains("expected `]`, found `)`"));
        assert!(display.contains("gaz имя = [1);"));
    }
}
