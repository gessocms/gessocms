//! CSV export with formula-injection escaping.

use super::fields::Field;

fn formula_trigger(c: char) -> bool {
    matches!(c, '=' | '+' | '-' | '@')
}

fn disguise(c: char) -> bool {
    c.is_whitespace() || c.is_control() || c == '"' || c == '\''
}

fn needs_formula_prefix(value: &str) -> bool {
    value.starts_with(['\t', '\r', '\n'])
        || value
            .chars()
            .find(|c| !disguise(*c))
            .is_some_and(formula_trigger)
}

pub fn escape_cell(value: &str) -> String {
    let escaped = if needs_formula_prefix(value) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if escaped.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", escaped.replace('"', "\"\""))
    } else {
        escaped
    }
}

/// Unix milliseconds → `2030-01-02T03:04:05Z`, which spreadsheets read as a date.
pub fn timestamp(ms: i64) -> String {
    let second = ms.div_euclid(1000).rem_euclid(86_400);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        crate::render::iso_date(ms),
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

pub fn header_row(fields: &[Field]) -> String {
    let mut line = String::from("Submitted");
    for field in fields {
        line.push(',');
        line.push_str(&escape_cell(&field.label));
    }
    line.push('\n');
    line
}

pub fn data_row(created_at: i64, answers: &[String]) -> String {
    let mut line = timestamp(created_at);
    for answer in answers {
        line.push(',');
        line.push_str(&escape_cell(answer));
    }
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_starts_with_a_date_that_spreadsheets_read() {
        let answers = ["Ada".to_owned(), "=1".to_owned()];
        assert_eq!(
            data_row(1_797_969_952_021, &answers),
            "2026-12-22T20:05:52Z,Ada,'=1\n"
        );
    }

    #[test]
    fn prefixes_formula_cells_and_quotes_commas() {
        assert_eq!(escape_cell("ok"), "ok");
        assert_eq!(escape_cell("=1+1"), "'=1+1");
        assert_eq!(escape_cell("+cmd"), "'+cmd");
        assert_eq!(escape_cell("-1+2"), "'-1+2");
        assert_eq!(escape_cell("@SUM(1)"), "'@SUM(1)");
        assert_eq!(escape_cell("a,b"), "\"a,b\"");
        assert_eq!(escape_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape_cell("=1,2"), "\"'=1,2\"");
        assert_eq!(escape_cell(" =CMD(...)"), "' =CMD(...)");
        assert_eq!(escape_cell("\u{00A0}=CMD(...)"), "'\u{00A0}=CMD(...)");
        assert_eq!(escape_cell("\"=CMD(...)"), "\"'\"\"=CMD(...)\"");
        assert_eq!(escape_cell("\t=CMD(...)"), "'\t=CMD(...)");
    }
}
