//! CSV as spreadsheets and other systems write it: any of four separators,
//! quoted cells with line breaks, rows of uneven length.

use super::decode::{self, Utf8Reader};
use super::{Limits, ParseError};
use std::io::{BufRead, Read};

const MAX_COLUMNS: usize = 1000;

pub struct Reader<R: Read> {
    input: Utf8Reader<R>,
    separator: u8,
    max_cell: usize,
    line: usize,
    last_was_cr: bool,
    /// Quotes in the middle of a cell, which only a broken file has.
    pub stray_quotes: usize,
}

pub struct Record {
    pub cells: Vec<String>,
    /// Line it starts at.
    pub line: usize,
}

impl<R: Read> Reader<R> {
    /// `head` is the start of the file, to find the separator.
    pub fn new(input: R, head: &str, limits: &Limits) -> Self {
        Self {
            input: Utf8Reader::new(input, limits.max_input),
            separator: separator(head),
            max_cell: limits.max_text,
            line: 1,
            last_was_cr: false,
            stray_quotes: 0,
        }
    }

    pub fn repaired(&self) -> bool {
        self.input.repaired()
    }

    /// The next row that is not blank.
    pub fn next(&mut self) -> Result<Option<Record>, ParseError> {
        loop {
            let Some(record) = self.record()? else {
                return Ok(None);
            };
            if record.cells.iter().any(|c| !c.trim().is_empty()) {
                return Ok(Some(record));
            }
        }
    }

    fn record(&mut self) -> Result<Option<Record>, ParseError> {
        enum At {
            Start,
            Plain,
            Quoted,
            /// Behind the quote that may end the cell.
            Closed,
        }
        let start = self.line;
        let mut cells: Vec<String> = Vec::new();
        // The input is UTF-8 and is only cut at ASCII bytes.
        let mut cell: Vec<u8> = Vec::new();
        let mut at = At::Start;
        let mut seen = false;
        let mut done = false;
        let separator = self.separator;
        while !done {
            let chunk = self.input.fill_buf().map_err(|e| ParseError::from_io(&e))?;
            if chunk.is_empty() {
                if !seen {
                    return Ok(None);
                }
                if matches!(at, At::Quoted) {
                    return Err(ParseError::Syntax {
                        at: format!("line {start}"),
                        message: "a quoted cell never ends".into(),
                    });
                }
                break;
            }
            seen = true;
            let mut used = 0;
            for &b in chunk {
                used += 1;
                let after_cr = std::mem::replace(&mut self.last_was_cr, b == b'\r');
                if b == b'\n' && after_cr {
                    // The other half of a Windows line end.
                    if matches!(at, At::Quoted) {
                        cell.push(b'\n');
                    }
                    continue;
                }
                let is_end = b == b'\n' || b == b'\r';
                if is_end {
                    self.line += 1;
                }
                if matches!(at, At::Quoted) {
                    match b {
                        b'"' => at = At::Closed,
                        // Written with the line feed that follows, or here.
                        b'\r' => {}
                        _ => cell.push(b),
                    }
                    continue;
                }
                match b {
                    b'"' if matches!(at, At::Closed) => {
                        cell.push(b'"');
                        at = At::Quoted;
                    }
                    b'"' if matches!(at, At::Start) => at = At::Quoted,
                    _ if is_end => {
                        done = true;
                        break;
                    }
                    _ if b == separator => {
                        if cells.len() >= MAX_COLUMNS {
                            return Err(ParseError::TooLarge("number of columns"));
                        }
                        cells.push(text(&mut cell));
                        at = At::Start;
                    }
                    _ => {
                        if matches!(at, At::Closed) {
                            self.stray_quotes += 1;
                        }
                        cell.push(b);
                        at = At::Plain;
                    }
                }
            }
            self.input.consume(used);
            if cell.len() > self.max_cell {
                return Err(ParseError::from_io(&decode::too_large()));
            }
        }
        cells.push(text(&mut cell));
        Ok(Some(Record { cells, line: start }))
    }
}

fn text(cell: &mut Vec<u8>) -> String {
    let bytes = std::mem::take(cell);
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// The candidate found most often in the first line, outside quotes.
fn separator(head: &str) -> u8 {
    const CANDIDATES: [u8; 4] = *b",;\t|";
    let mut counts = [0usize; 4];
    let mut quoted = false;
    for b in head.trim_start().bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\n' | b'\r' if !quoted => break,
            _ if !quoted => {
                if let Some(i) = CANDIDATES.iter().position(|c| *c == b) {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    let best = (0..4).rev().max_by_key(|i| counts[*i]).unwrap_or(0);
    CANDIDATES[best]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Vec<String>> {
        let mut reader = Reader::new(text.as_bytes(), text, &Limits::default());
        let mut out = Vec::new();
        while let Some(record) = reader.next().unwrap() {
            out.push(record.cells);
        }
        out
    }

    #[test]
    fn quotes_separators_and_line_ends() {
        for (text, want) in [
            ("a,b\n1,2\n", vec![vec!["a", "b"], vec!["1", "2"]]),
            (
                "a;b\r\n1;\"x, \"\"y\"\"\r\nz\"\r\n\r\n",
                vec![vec!["a", "b"], vec!["1", "x, \"y\"\nz"]],
            ),
            ("a\tb\rc\td", vec![vec!["a", "b"], vec!["c", "d"]]),
            ("\u{feff}a|b\n é |\n", vec![vec!["a", "b"], vec![" é ", ""]]),
            (
                "a,\"b,c\"\n\"x\"y,z",
                vec![vec!["a", "b,c"], vec!["xy", "z"]],
            ),
            ("a\n1\n", vec![vec!["a"], vec!["1"]]),
            ("", vec![]),
            ("\n\n , \n", vec![]),
        ] {
            assert_eq!(rows(text), want, "{text:?}");
        }
    }

    #[test]
    fn damage_is_reported_with_its_line() {
        let text = "a,b\n1,2\n\"3,4\n5,6\n";
        let mut reader = Reader::new(text.as_bytes(), text, &Limits::default());
        reader.next().unwrap();
        assert_eq!(reader.next().unwrap().unwrap().line, 2);
        assert!(matches!(reader.next(), Err(ParseError::Syntax { at, .. }) if at == "line 3"));
        let wide = ",".repeat(5000);
        let mut reader = Reader::new(wide.as_bytes(), &wide, &Limits::default());
        assert!(matches!(reader.next(), Err(ParseError::TooLarge(_))));
    }
}
