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

#[cfg(test)]
mod tests {
    use super::*;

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
