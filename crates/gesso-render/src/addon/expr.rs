//! The small language between `{{` and `}}`: values, comparisons, arithmetic
//! and a few functions. It has no loops, no names of its own and no way to
//! anything but the values of the block, so it always comes to an end.

use crate::format::Formats;
use serde_json::Value as Json;
use std::cmp::Ordering;

const MAX_DEPTH: usize = 12;
/// Longest text a function makes.
const MAX_TEXT: usize = 20_000;

/// Names that no field can have. A function stands in front of a `(`, so a
/// field may have its name.
pub(super) const RESERVED: &[&str] = &[
    "and", "or", "not", "if", "else", "each", "as", "true", "false", "index", "first", "last",
];

/// Functions and how many values they take.
const FUNCTIONS: &[(&str, usize, usize)] = &[
    ("count", 1, 1),
    ("upper", 1, 1),
    ("lower", 1, 1),
    ("round", 1, 1),
    ("min", 2, 2),
    ("max", 2, 2),
    ("number", 1, 2),
    ("date", 1, 2),
    ("contains", 2, 2),
];

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Expr {
    Value(Value<'static>),
    /// A field, an option, or the name of an entry.
    Name(String),
    /// A field of an entry.
    Of(String, String),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Two(Op, Box<Expr>, Box<Expr>),
    /// `a ? b : c`
    Either(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(&'static str, Vec<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Or,
    And,
    Equal,
    Unequal,
    Less,
    LessOrEqual,
    More,
    MoreOrEqual,
    Plus,
    Minus,
    Times,
    By,
    Rest,
}

/// How tightly each operator holds, the loosest first.
const OPS: &[&[(&str, Op)]] = &[
    &[("or", Op::Or)],
    &[("and", Op::And)],
    &[("==", Op::Equal), ("!=", Op::Unequal)],
    &[
        ("<=", Op::LessOrEqual),
        (">=", Op::MoreOrEqual),
        ("<", Op::Less),
        (">", Op::More),
    ],
    &[("+", Op::Plus), ("-", Op::Minus)],
    &[("*", Op::Times), ("/", Op::By), ("%", Op::Rest)],
];

/// What an expression comes to.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value<'a> {
    Nothing,
    Flag(bool),
    Number(f64),
    Text(std::borrow::Cow<'a, str>),
    /// A list or a picture, as stored.
    Stored(&'a Json),
}

impl<'a> Value<'a> {
    /// A stored field or option.
    pub fn of(stored: &'a Json) -> Self {
        match stored {
            Json::Bool(flag) => Self::Flag(*flag),
            Json::Number(number) => number.as_f64().map_or(Self::Nothing, Self::Number),
            Json::String(text) => Self::Text(text.as_str().into()),
            Json::Object(field) => {
                if let Some(text) = field.get("text").or_else(|| field.get("href")) {
                    Self::of(text)
                } else if let Some(number) = field.get("number") {
                    Self::of(number)
                } else {
                    Self::Stored(stored)
                }
            }
            _ => Self::Nothing,
        }
    }

    pub fn is_true(&self) -> bool {
        match self {
            Self::Nothing => false,
            Self::Flag(flag) => *flag,
            Self::Number(number) => *number != 0.0,
            Self::Text(text) => !text.trim().is_empty(),
            Self::Stored(_) => self.count() > 0 || self.src().is_some(),
        }
    }

    pub fn entries(&self) -> &'a [Json] {
        let list = match self {
            Self::Stored(field) => field.get("list").and_then(Json::as_array),
            _ => None,
        };
        list.map_or(&[], Vec::as_slice)
    }

    pub fn src(&self) -> Option<&'a str> {
        match self {
            Self::Stored(field) => field
                .get("src")
                .and_then(Json::as_str)
                .filter(|src| !src.is_empty()),
            _ => None,
        }
    }

    pub fn alt(&self) -> Option<&'a str> {
        match self {
            Self::Stored(field) => field.get("alt").and_then(Json::as_str),
            _ => None,
        }
    }

    fn count(&self) -> usize {
        match self {
            Self::Text(text) => text.chars().count(),
            _ => self.entries().len(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Flag(flag) => Some(f64::from(u8::from(*flag))),
            Self::Text(text) => text.trim().parse().ok().filter(|n: &f64| n.is_finite()),
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone().into_owned(),
            Self::Number(number) => plain_number(*number),
            Self::Flag(true) => "true".into(),
            Self::Flag(false) => "false".into(),
            Self::Nothing | Self::Stored(_) => String::new(),
        }
    }
}

/// Without the ends that adding fractions leaves: `0.1 + 0.2` is `0.3`.
fn plain_number(number: f64) -> String {
    let short = (number * 1e9).round() / 1e9;
    let number = if short.is_finite() { short } else { number };
    // No minus in front of nothing.
    format!("{}", number + 0.0)
}

/// Where names are looked up.
pub(super) trait Names<'a> {
    fn name(&self, name: &str) -> Value<'a>;
    fn of(&self, entry: &str, field: &str) -> Value<'a>;
    fn formats(&self) -> &Formats;
}

impl Expr {
    /// `known` says whether a name, or a field of a name, exists.
    pub fn read(source: &str, known: &dyn Fn(&str, Option<&str>) -> bool) -> Result<Self, String> {
        let tokens = tokens(source)?;
        let mut reader = Reader {
            tokens: &tokens,
            at: 0,
            known,
        };
        let expr = reader.whole(0)?;
        match reader.tokens.get(reader.at) {
            None => Ok(expr),
            Some(token) => Err(format!("{} is not expected here.", token.shown())),
        }
    }

    pub fn value<'a>(&self, names: &dyn Names<'a>) -> Value<'a> {
        match self {
            Self::Value(value) => value.clone(),
            Self::Name(name) => names.name(name),
            Self::Of(entry, field) => names.of(entry, field),
            Self::Not(inner) => Value::Flag(!inner.value(names).is_true()),
            Self::Minus(inner) => inner
                .value(names)
                .number()
                .map_or(Value::Nothing, |number| Value::Number(-number)),
            Self::Either(test, yes, no) => match test.value(names).is_true() {
                true => yes.value(names),
                false => no.value(names),
            },
            Self::Two(op, a, b) => two(*op, a, b, names),
            Self::Call(name, given) => {
                let given: Vec<_> = given.iter().map(|one| one.value(names)).collect();
                call(name, &given, names.formats())
            }
        }
    }
}

fn two<'a>(op: Op, a: &Expr, b: &Expr, names: &dyn Names<'a>) -> Value<'a> {
    let left = a.value(names);
    match op {
        // The first one that says something, so that `title or "Hours"` works.
        Op::Or if left.is_true() => return left,
        Op::Or => return b.value(names),
        Op::And if !left.is_true() => return left,
        Op::And => return b.value(names),
        _ => {}
    }
    let right = b.value(names);
    if op == Op::Plus && (left.number().is_none() || right.number().is_none()) {
        let mut text = left.text();
        text.push_str(&right.text());
        return Value::Text(cut(text).into());
    }
    let compared = match (left.number(), right.number()) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        _ => Some(left.text().cmp(&right.text())),
    };
    let is = |wanted: &[Ordering]| {
        Value::Flag(compared.is_some_and(|compared| wanted.contains(&compared)))
    };
    let (Some(x), Some(y)) = (left.number(), right.number()) else {
        return match op {
            Op::Equal => is(&[Ordering::Equal]),
            Op::Unequal => is(&[Ordering::Less, Ordering::Greater]),
            Op::Less => is(&[Ordering::Less]),
            Op::LessOrEqual => is(&[Ordering::Less, Ordering::Equal]),
            Op::More => is(&[Ordering::Greater]),
            Op::MoreOrEqual => is(&[Ordering::Greater, Ordering::Equal]),
            _ => Value::Nothing,
        };
    };
    let number = match op {
        Op::Equal => return is(&[Ordering::Equal]),
        Op::Unequal => return is(&[Ordering::Less, Ordering::Greater]),
        Op::Less => return is(&[Ordering::Less]),
        Op::LessOrEqual => return is(&[Ordering::Less, Ordering::Equal]),
        Op::More => return is(&[Ordering::Greater]),
        Op::MoreOrEqual => return is(&[Ordering::Greater, Ordering::Equal]),
        Op::Plus => x + y,
        Op::Minus => x - y,
        Op::Times => x * y,
        Op::By => x / y,
        Op::Rest => x % y,
        Op::Or | Op::And => return Value::Nothing,
    };
    match number.is_finite() {
        true => Value::Number(number),
        false => Value::Nothing,
    }
}

fn call<'a>(name: &str, given: &[Value<'a>], formats: &Formats) -> Value<'a> {
    let first = &given[0];
    let numbers = || Some((first.number()?, given.get(1)?.number()?));
    let number = |found: Option<f64>| found.map_or(Value::Nothing, Value::Number);
    let text = |text: String| Value::Text(cut(text).into());
    match name {
        "count" => Value::Number(first.count() as f64),
        "upper" => text(first.text().to_uppercase()),
        "lower" => text(first.text().to_lowercase()),
        "round" => number(first.number().map(f64::round)),
        "min" => number(numbers().map(|(a, b)| a.min(b))),
        "max" => number(numbers().map(|(a, b)| a.max(b))),
        "contains" => Value::Flag(first.text().contains(&given[1].text())),
        "number" => {
            let two = given.get(1).and_then(Value::number) == Some(2.0);
            let format = if two { "number:2" } else { "number:0" };
            let shown = first.number().and_then(|n| formats.number(format, n));
            shown.map_or(Value::Nothing, text)
        }
        "date" => {
            let given = given.get(1).map(Value::text);
            let format = match given.as_deref() {
                Some("medium") => "date:medium",
                Some("iso") => "date:iso",
                _ => "date:long",
            };
            // What is no date stays what somebody wrote.
            let written = first.text();
            text(formats.date(format, &written).unwrap_or(written))
        }
        _ => Value::Nothing,
    }
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT).rev().find(|at| text.is_char_boundary(*at));
        text.truncate(end.unwrap_or(0));
    }
    text
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Word(String),
    Sign(&'static str),
}

impl Token {
    fn shown(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => format!("\"{text}\""),
            Self::Word(word) => word.clone(),
            Self::Sign(sign) => (*sign).to_owned(),
        }
    }
}

/// The longer ones first.
const SIGNS: &[&str] = &[
    "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "%", "(", ")", ",", ".", "?", ":",
];

fn tokens(source: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = source.trim_start();
    while let Some(c) = rest.chars().next() {
        let end = |is: &dyn Fn(char) -> bool| rest.find(|c| !is(c)).unwrap_or(rest.len());
        let used = if c == '"' || c == '\'' {
            let close = rest[1..].find(c).ok_or("A text has no end.")?;
            out.push(Token::Text(rest[1..=close].to_owned()));
            close + 2
        } else if c.is_ascii_digit() {
            let used = end(&|c| c.is_ascii_digit() || c == '.');
            let number = rest[..used].parse().ok().filter(|n: &f64| n.abs() < 1e12);
            out.push(Token::Number(
                number.ok_or_else(|| format!("{} is not a number.", &rest[..used]))?,
            ));
            used
        } else if c.is_ascii_alphabetic() || c == '_' {
            let used = end(&|c| c.is_ascii_alphanumeric() || c == '_');
            out.push(Token::Word(rest[..used].to_owned()));
            used
        } else {
            let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
            let sign = sign.ok_or_else(|| format!("{c} is not known here."))?;
            out.push(Token::Sign(sign));
            sign.len()
        };
        rest = rest[used..].trim_start();
    }
    Ok(out)
}

struct Reader<'t> {
    tokens: &'t [Token],
    at: usize,
    known: &'t dyn Fn(&str, Option<&str>) -> bool,
}

impl Reader<'_> {
    fn takes(&mut self, sign: &str) -> bool {
        let found = match self.tokens.get(self.at) {
            Some(Token::Sign(found)) => *found == sign,
            Some(Token::Word(found)) => found == sign,
            _ => false,
        };
        self.at += usize::from(found);
        found
    }

    fn needs(&mut self, sign: &str) -> Result<(), String> {
        match self.takes(sign) {
            true => Ok(()),
            false => Err(format!("{sign} is missing.")),
        }
    }

    fn whole(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err("This is nested too deeply.".into());
        }
        let test = self.level(0, depth)?;
        if !self.takes("?") {
            return Ok(test);
        }
        let yes = self.whole(depth + 1)?;
        self.needs(":")?;
        let no = self.whole(depth + 1)?;
        Ok(Expr::Either(Box::new(test), Box::new(yes), Box::new(no)))
    }

    fn level(&mut self, level: usize, depth: usize) -> Result<Expr, String> {
        let Some(ops) = OPS.get(level) else {
            return self.one(depth);
        };
        let mut left = self.level(level + 1, depth)?;
        let mut chain = 0;
        while let Some((_, op)) = ops.iter().find(|(sign, _)| self.takes(sign)) {
            // Each one is a level of the tree that is walked.
            chain += 1;
            if chain > MAX_DEPTH * 2 {
                return Err("This is too long.".into());
            }
            let right = self.level(level + 1, depth)?;
            left = Expr::Two(*op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn one(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err("This is nested too deeply.".into());
        }
        if self.takes("not") {
            return Ok(Expr::Not(Box::new(self.one(depth + 1)?)));
        }
        if self.takes("-") {
            return Ok(Expr::Minus(Box::new(self.one(depth + 1)?)));
        }
        if self.takes("(") {
            let inner = self.whole(depth + 1)?;
            self.needs(")")?;
            return Ok(inner);
        }
        let token = self.tokens.get(self.at).ok_or("A value is missing.")?;
        self.at += 1;
        let name = match token {
            Token::Number(number) => return Ok(Expr::Value(Value::Number(*number))),
            Token::Text(text) => return Ok(Expr::Value(Value::Text(text.clone().into()))),
            Token::Word(word) => word.as_str(),
            Token::Sign(sign) => return Err(format!("{sign} is not expected here.")),
        };
        match name {
            "true" => return Ok(Expr::Value(Value::Flag(true))),
            "false" => return Ok(Expr::Value(Value::Flag(false))),
            _ => {}
        }
        if self.takes("(") {
            let known = FUNCTIONS.iter().find(|(known, ..)| *known == name);
            let (known, least, most) =
                *known.ok_or_else(|| format!("There is no function {name}."))?;
            let mut given = Vec::new();
            while !self.takes(")") {
                if !given.is_empty() {
                    self.needs(",")?;
                }
                given.push(self.whole(depth + 1)?);
            }
            if given.len() < least || given.len() > most {
                return Err(format!("{name} takes another number of values."));
            }
            return Ok(Expr::Call(known, given));
        }
        let field = match self.takes(".") {
            false => None,
            true => match self.tokens.get(self.at) {
                Some(Token::Word(field)) => {
                    self.at += 1;
                    Some(field.as_str())
                }
                _ => return Err("The name of a field is missing after the dot.".into()),
            },
        };
        if !(self.known)(name, field) {
            let shown = field.map_or(name.to_owned(), |field| format!("{name}.{field}"));
            return Err(format!("There is nothing called {shown}."));
        }
        Ok(match field {
            None => Expr::Name(name.to_owned()),
            Some(field) => Expr::Of(name.to_owned(), field.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Given(Json, Formats);

    struct At<'a>(&'a Given);

    impl<'a> Names<'a> for At<'a> {
        fn name(&self, name: &str) -> Value<'a> {
            self.0 .0.get(name).map_or(Value::Nothing, Value::of)
        }
        fn of(&self, entry: &str, field: &str) -> Value<'a> {
            let found = self.0 .0.get(entry).and_then(|entry| entry.get(field));
            found.map_or(Value::Nothing, Value::of)
        }
        fn formats(&self) -> &Formats {
            &self.0 .1
        }
    }

    fn come(source: &str) -> String {
        let given = Given(
            json!({
                "title": {"text": "Hours"}, "empty": {"text": " "}, "price": {"number": 1234.5},
                "wide": true, "layout": "two-up", "day": {"name": {"text": "Monday"}},
                "days": {"list": [{}, {}, {}]}, "opened": {"text": "2026-03-01"}
            }),
            Formats::new("de"),
        );
        let expr = Expr::read(source, &|name, field| {
            given
                .0
                .get(name)
                .is_some_and(|value| field.is_none_or(|field| value.get(field).is_some()))
        });
        match expr {
            Ok(expr) => expr.value(&At(&given)).text(),
            Err(message) => format!("! {message}"),
        }
    }

    #[test]
    fn values_come_out_as_expected() {
        for (source, result) in [
            ("title", "Hours"),
            ("empty or \"None\"", "None"),
            ("title and layout", "two-up"),
            ("not wide", "false"),
            ("1 + 2 * 3 - 4 / 2", "5"),
            ("(1 + 2) * 3", "9"),
            ("-(2) + 10 % 4", "0"),
            ("0.1 + 0.2", "0.3"),
            ("1 / 0", ""),
            ("title + ' today'", "Hours today"),
            ("count(days)", "3"),
            ("count(days) > 2 ? 'many' : 'few'", "many"),
            ("layout == 'two-up' and wide", "true"),
            ("layout != 'two-up'", "false"),
            ("'b' > 'a'", "true"),
            ("day.name", "Monday"),
            ("upper(day.name)", "MONDAY"),
            ("number(price, 2)", "1.234,50"),
            ("number(price)", "1.234"),
            ("date(opened)", "1. März 2026"),
            ("date(title)", "Hours"),
            ("max(2, min(9, 5))", "5"),
            ("contains(title, 'our')", "true"),
            ("days", ""),
        ] {
            assert_eq!(come(source), result, "{source}");
        }
    }

    #[test]
    fn what_makes_no_sense_is_named() {
        for source in [
            "",
            "nobody",
            "title.length",
            "title title",
            "title +",
            "'open",
            "fetch('x')",
            "count()",
            "a[0]",
            "wide ? 1",
            "constructor",
            "1.2.3",
        ] {
            assert!(come(source).starts_with("! "), "{source}: {}", come(source));
        }
        let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
        assert!(come(&deep).starts_with("! "));
        let long = format!("1{}", " + 1".repeat(5000));
        assert!(come(&long).starts_with("! "));
        assert!(come(&"not ".repeat(5000)).starts_with("! "));
    }
}
