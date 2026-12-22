//! JSON from a reader, with a cap on every string and list, so that memory
//! stays bounded whatever the file claims.

use super::decode::{self, Utf8Reader};
use super::{Limits, ParseError};
use serde::de::{Deserialize, DeserializeOwned, Deserializer, IgnoredAny, SeqAccess, Visitor};
use std::cell::Cell;
use std::io::{self, BufReader, Read};
use std::marker::PhantomData;
use std::rc::Rc;

/// Rows of one table. An empty row still takes memory.
const MAX_ROWS: usize = 200_000;

/// Refuses strings over the cap before they are collected.
pub struct Guard<R> {
    inner: Utf8Reader<R>,
    max_string: usize,
    string: Option<usize>,
    escaped: bool,
    /// Bytes the current row may still take.
    row: Rc<Cell<u64>>,
}

impl<R: Read> Guard<R> {
    pub fn new(input: R, limits: &Limits) -> Self {
        Self {
            inner: Utf8Reader::new(input, limits.max_input.min(limits.max_kept as u64)),
            max_string: limits.max_text,
            string: None,
            escaped: false,
            row: Rc::new(Cell::new(u64::MAX)),
        }
    }

    /// Set this before each row to cap its size.
    pub fn row_cap(&self) -> Rc<Cell<u64>> {
        self.row.clone()
    }
}

impl<R: Read> Read for Guard<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        for b in &buf[..n] {
            match (&mut self.string, b) {
                (None, b'"') => self.string = Some(0),
                (None, _) => {}
                (Some(_), b'"') if !self.escaped => self.string = None,
                (Some(len), b) => {
                    *len += 1;
                    self.escaped = *b == b'\\' && !self.escaped;
                    if *len > self.max_string {
                        return Err(decode::too_large());
                    }
                }
            }
        }
        let left = self.row.get().checked_sub(n as u64);
        self.row.set(left.ok_or_else(decode::too_large)?);
        Ok(n)
    }
}

pub fn from_reader<T: DeserializeOwned, R: Read>(
    input: R,
    limits: &Limits,
) -> Result<T, ParseError> {
    let reader = BufReader::new(Guard::new(input, limits));
    serde_json::from_reader(reader).map_err(|e| broken(&e))
}

pub fn broken(e: &serde_json::Error) -> ParseError {
    if e.is_io() {
        // The cap is the only error the guard makes up itself.
        return ParseError::TooLarge("text");
    }
    let message = e.to_string();
    // The place is reported on its own.
    let message = message.split(" at line ").next().unwrap_or("").to_owned();
    ParseError::Syntax {
        at: format!("line {}", e.line()),
        message,
    }
}

/// A list of rows, or nothing where the table is `null`.
#[derive(Debug)]
pub struct Rows<T> {
    pub list: Vec<T>,
}

impl<T> Default for Rows<T> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

/// A row that frees what will not be needed as soon as it is read.
pub trait Row: DeserializeOwned {
    fn settle(&mut self) {}
}

impl<'de, T: Row> Deserialize<'de> for Rows<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Row> Visitor<'de> for V<T> {
            type Value = Rows<T>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Rows::default())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut rows = Rows::default();
                while let Some(mut row) = seq.next_element::<T>()? {
                    if rows.list.len() >= MAX_ROWS {
                        return Err(serde::de::Error::custom("the list is too long"));
                    }
                    row.settle();
                    rows.list.push(row);
                }
                Ok(rows)
            }
        }
        d.deserialize_any(V(PhantomData))
    }
}

/// Only how many there are.
#[derive(Debug, Default)]
pub struct Count(pub usize);

impl<'de> Deserialize<'de> for Count {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Count;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list")
            }

            fn visit_unit<E>(self) -> Result<Count, E> {
                Ok(Count(0))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Count, A::Error> {
                let mut n = 0;
                while seq.next_element::<IgnoredAny>()?.is_some() {
                    n += 1;
                }
                Ok(Count(n))
            }
        }
        d.deserialize_any(V)
    }
}

/// Text that some versions write as a number, a flag or `null`.
pub fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = String;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("text")
        }

        fn visit_str<E>(self, v: &str) -> Result<String, E> {
            Ok(v.to_owned())
        }

        fn visit_string<E>(self, v: String) -> Result<String, E> {
            Ok(v)
        }

        fn visit_bool<E>(self, v: bool) -> Result<String, E> {
            Ok(if v { "1" } else { "0" }.to_owned())
        }

        fn visit_i64<E>(self, v: i64) -> Result<String, E> {
            Ok(v.to_string())
        }

        fn visit_u64<E>(self, v: u64) -> Result<String, E> {
            Ok(v.to_string())
        }

        fn visit_f64<E>(self, v: f64) -> Result<String, E> {
            Ok(v.to_string())
        }

        fn visit_unit<E>(self) -> Result<String, E> {
            Ok(String::new())
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<String, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(String::new())
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<String, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(String::new())
        }
    }
    d.deserialize_any(V)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn long_strings_and_rows_are_refused_while_reading() {
        let limits = Limits {
            max_text: 10,
            ..Limits::default()
        };
        let read = |s: &str| from_reader::<Value, _>(s.as_bytes(), &limits);
        assert!(read(r#"{"a":"0123456\"8"}"#).is_ok());
        assert_eq!(
            read(r#"["01234567890"]"#),
            Err(ParseError::TooLarge("text"))
        );
        assert!(matches!(read("{\n\"a\":}"), Err(ParseError::Syntax { at, .. }) if at == "line 2"));
        assert!(read(&"[".repeat(1000)).is_err());

        let guard = Guard::new([b' '; 100].as_slice(), &limits);
        guard.row_cap().set(99);
        assert!(io::copy(&mut { guard }, &mut io::sink()).is_err());
    }
}
