//! Styles for a page that is read in the other direction.
//!
//! A design says left and right. A translation into Arabic uses the same design,
//! and what stood at the start of a line has to stand there again. Words, lists
//! and the blocks turn around by themselves; what a style says about one side is
//! turned here, the same as in `editor/src/canvas/mirror.ts`. Both are held to
//! `mirror.cases.json`.

use std::borrow::Cow;

fn turned(part: &str) -> Option<&'static str> {
    Some(match part {
        "left" => "right",
        "right" => "left",
        _ => return None,
    })
}

/// A property in kebab-case and its value, for the other direction.
#[must_use]
pub fn mirror<'a>(prop: &'a str, value: &'a str) -> (Cow<'a, str>, Cow<'a, str>) {
    let name = match prop.split('-').any(|part| turned(part).is_some()) {
        true => {
            let parts: Vec<&str> = prop.split('-').map(|p| turned(p).unwrap_or(p)).collect();
            Cow::Owned(parts.join("-"))
        }
        false => Cow::Borrowed(prop),
    };
    let value = match prop {
        "text-align" | "float" | "clear" | "justify-content" | "justify-self" | "justify-items" => {
            turned(value.trim()).map_or(Cow::Borrowed(value), Cow::Borrowed)
        }
        "margin" | "padding" | "inset" | "scroll-margin" | "scroll-padding" | "border-width"
        | "border-style" | "border-color" => match *tokens(value) {
            [top, right, bottom, left] => format!("{top} {left} {bottom} {right}").into(),
            _ => Cow::Borrowed(value),
        },
        // From the top left corner on, clockwise.
        "border-radius" if !value.contains('/') => match *tokens(value) {
            [a, b] => format!("{b} {a}").into(),
            [a, b, c] => format!("{b} {a} {b} {c}").into(),
            [a, b, c, d] => format!("{b} {a} {d} {c}").into(),
            _ => Cow::Borrowed(value),
        },
        _ => Cow::Borrowed(value),
    };
    (name, value)
}

/// The parts of a value, without cutting inside of brackets.
fn tokens(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0u32, None);
    for (at, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c.is_whitespace() && depth == 0 {
            if let Some(from) = start.take() {
                out.push(&value[from..at]);
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    out.extend(start.map(|from| &value[from..]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_the_same_as_the_editor() {
        let cases = include_str!("mirror.cases.json");
        let cases: Vec<[String; 4]> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() > 15);
        for [prop, value, to, said] in &cases {
            let out = mirror(prop, value);
            assert_eq!((&*out.0, &*out.1), (&**to, &**said), "{prop}: {value}");
            let back = mirror(&out.0, &out.1);
            assert_eq!(&*back.0, prop);
            if tokens(value).len() != 3 {
                assert_eq!(&*back.1, value, "{prop}");
            }
        }
    }
}
