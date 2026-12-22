//! A pull parser for untrusted XML. A document type is refused, so there are no
//! entities to expand and nothing outside the file to load. Nesting and the
//! size of one value are capped before memory is used for them.

use super::decode::{self, Utf8Reader};
use super::{Limits, ParseError};
use crate::import::entities;
use quick_xml::events::{BytesStart, Event};
use std::io::{self, BufRead, Read};

const MAX_DEPTH: usize = 64;
const MAX_ATTRS: usize = 32;
/// Markup around one value: comments, tags and white space.
const TOKEN_SLACK: u64 = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Token {
    Start(Tag),
    End,
    Text(String),
    Eof,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// With its prefix as written, e.g. `wp:post_id`.
    pub name: String,
    pub attrs: Vec<(String, String)>,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Stops a single tag or text from being read past its cap.
struct Metered<R> {
    inner: R,
    left: u64,
}

impl<R: BufRead> Read for Metered<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut from = self.fill_buf()?;
        let n = from.read(buf)?;
        self.consume(n);
        Ok(n)
    }
}

impl<R: BufRead> BufRead for Metered<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.left == 0 {
            return Err(decode::too_large());
        }
        self.inner.fill_buf()
    }

    fn consume(&mut self, n: usize) {
        self.left = self.left.saturating_sub(n as u64);
        self.inner.consume(n);
    }
}

pub struct Xml<R: Read> {
    reader: quick_xml::Reader<Metered<Utf8Reader<R>>>,
    buf: Vec<u8>,
    depth: usize,
    max_text: usize,
}

impl<R: Read> Xml<R> {
    pub fn new(input: R, limits: &Limits) -> Self {
        let mut reader = quick_xml::Reader::from_reader(Metered {
            inner: Utf8Reader::new(input, limits.max_input),
            left: 0,
        });
        let config = reader.config_mut();
        config.expand_empty_elements = true;
        // Real exports hold a bare `&` in titles.
        config.allow_dangling_amp = true;
        Self {
            reader,
            buf: Vec::new(),
            depth: 0,
            max_text: limits.max_text,
        }
    }

    pub fn repaired(&self) -> bool {
        self.reader.get_ref().inner.repaired()
    }

    pub fn next(&mut self) -> Result<Token, ParseError> {
        loop {
            self.buf.clear();
            self.reader.get_mut().left = self.max_text as u64 + TOKEN_SLACK;
            let at = self.reader.buffer_position();
            let event = self
                .reader
                .read_event_into(&mut self.buf)
                .map_err(|e| broken(e, at))?;
            match event {
                Event::Start(tag) => {
                    self.depth += 1;
                    if self.depth > MAX_DEPTH {
                        return Err(ParseError::TooLarge("nesting"));
                    }
                    return Ok(Token::Start(read_tag(&tag)));
                }
                Event::End(_) => {
                    self.depth = self.depth.saturating_sub(1);
                    return Ok(Token::End);
                }
                Event::Text(t) => return Ok(Token::Text(t.to_string())),
                Event::CData(t) => return Ok(Token::Text(t.to_string())),
                Event::GeneralRef(name) => {
                    let name = format!("&{};", &*name);
                    return Ok(Token::Text(entities::decode(&name).into_owned()));
                }
                Event::DocType(_) => return Err(ParseError::Doctype),
                Event::Eof if self.depth > 0 => {
                    return Err(ParseError::Syntax {
                        at: format!("byte {at}"),
                        message: "the file ends in the middle of an element".into(),
                    })
                }
                Event::Eof => return Ok(Token::Eof),
                Event::Empty(_) | Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
            }
        }
    }

    /// Text up to the end of the element that was just opened. Text of nested
    /// elements is part of it.
    pub fn text(&mut self) -> Result<String, ParseError> {
        let mut out = String::new();
        let mut depth = 1;
        while depth > 0 {
            match self.next()? {
                Token::Start(_) => depth += 1,
                Token::End => depth -= 1,
                Token::Text(t) if out.is_empty() => out = t,
                Token::Text(t) => {
                    if out.len() + t.len() > self.max_text {
                        return Err(ParseError::TooLarge("text"));
                    }
                    out.push_str(&t);
                }
                Token::Eof => break,
            }
        }
        Ok(out)
    }

    /// The element's content as markup, for feeds with XHTML inside.
    pub fn markup(&mut self) -> Result<String, ParseError> {
        let mut out = String::new();
        let mut open: Vec<String> = Vec::new();
        loop {
            match self.next()? {
                Token::Start(tag) => {
                    out.push('<');
                    let name = local(&tag.name);
                    out.push_str(name);
                    for (k, v) in &tag.attrs {
                        out.push_str(&format!(" {k}=\"{}\"", super::markup::escape_attr(v)));
                    }
                    out.push('>');
                    open.push(name.to_owned());
                }
                Token::End => match open.pop() {
                    Some(name) => out.push_str(&format!("</{name}>")),
                    None => return Ok(out),
                },
                Token::Text(t) => out.push_str(&super::markup::escape_text(&t)),
                Token::Eof => return Ok(out),
            }
            if out.len() > self.max_text {
                return Err(ParseError::TooLarge("text"));
            }
        }
    }

    pub fn skip(&mut self) -> Result<(), ParseError> {
        let mut depth = 1;
        while depth > 0 {
            match self.next()? {
                Token::Start(_) => depth += 1,
                Token::End => depth -= 1,
                Token::Text(_) => {}
                Token::Eof => break,
            }
        }
        Ok(())
    }
}

/// A name without its prefix.
pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn read_tag(tag: &BytesStart<'_>) -> Tag {
    Tag {
        name: tag.name().as_ref().to_owned(),
        // Without the duplicate check, whose cost grows with the square.
        attrs: tag
            .attributes()
            .with_checks(false)
            .flatten()
            .take(MAX_ATTRS)
            .map(|a| {
                let value = entities::decode(&a.value).into_owned();
                (a.key.as_ref().to_owned(), value)
            })
            .collect(),
    }
}

fn broken(e: quick_xml::Error, at: u64) -> ParseError {
    match e {
        quick_xml::Error::Io(e) => ParseError::from_io(&e),
        e => ParseError::Syntax {
            at: format!("byte {at}"),
            message: e.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(s: &str) -> Xml<&[u8]> {
        Xml::new(s.as_bytes(), &Limits::default())
    }

    fn all(s: &str) -> Result<usize, ParseError> {
        let mut x = xml(s);
        let mut n = 0;
        while x.next()? != Token::Eof {
            n += 1;
        }
        Ok(n)
    }

    #[test]
    fn reads_text_cdata_references_and_attributes() {
        let mut x = xml(
            r#"<?xml version="1.0"?><a k="1 &amp; 2">T&amp;S <![CDATA[<b>&amp;</b>]]> &#8217;&nbsp;&copy; R & D<c/></a>"#,
        );
        let Token::Start(tag) = x.next().unwrap() else {
            panic!()
        };
        assert_eq!((tag.name.as_str(), tag.attr("k")), ("a", Some("1 & 2")));
        assert_eq!(x.text().unwrap(), "T&S <b>&amp;</b> ’\u{a0}© R & D");
        assert_eq!(x.next().unwrap(), Token::Eof);
    }

    #[test]
    fn a_document_type_is_refused() {
        let bomb = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><x>&b;</x>"#;
        assert!(matches!(all(bomb), Err(ParseError::Doctype)));
        let external = r#"<!DOCTYPE x SYSTEM "file:///etc/passwd"><x/>"#;
        assert!(matches!(all(external), Err(ParseError::Doctype)));
        // An undefined entity stays text; nothing is looked up.
        let mut x = xml("<x>&b;</x>");
        x.next().unwrap();
        assert_eq!(x.text().unwrap(), "&b;");
    }

    #[test]
    fn depth_and_size_are_capped() {
        let deep = "<a>".repeat(100_000);
        assert!(matches!(all(&deep), Err(ParseError::TooLarge("nesting"))));
        let limits = Limits {
            max_text: 1000,
            ..Limits::default()
        };
        for doc in [
            format!("<a>{}</a>", "x".repeat(200_000)),
            format!("<a><![CDATA[{}]]></a>", "x".repeat(200_000)),
            format!("<a k=\"{}\"/>", "x".repeat(200_000)),
            format!("<a>{}</a>", "x<b/>".repeat(20_000)),
        ] {
            let mut x = Xml::new(doc.as_bytes(), &limits);
            let err = x.next().and_then(|_| x.text()).unwrap_err();
            assert!(matches!(err, ParseError::TooLarge(_)), "{err:?}");
        }
    }

    #[test]
    fn a_cut_file_is_an_error_not_half_a_result() {
        for doc in [
            "<a><b>text",
            "<a><b>text</b>",
            "<a><![CDATA[x",
            "<a",
            "<a></b>",
        ] {
            assert!(all(doc).is_err(), "{doc}");
        }
    }

    #[test]
    fn nested_markup_is_kept_escaped() {
        let mut x = xml(r#"<c><h:div><h:p class="a&quot;b">1 &lt; 2<h:br/></h:p></h:div></c>"#);
        x.next().unwrap();
        assert_eq!(
            x.markup().unwrap(),
            r#"<div><p class="a&quot;b">1 &lt; 2<br></br></p></div>"#
        );
    }
}
