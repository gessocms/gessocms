//! What a page says, line by line, and which of it another page does not say.
//! Two pages are never the same HTML, so words are compared.

use super::blocks::level_of;
use super::bundle::Layout;
use super::markup::{self, Node};
use gesso_core::content::Node as Block;
use serde_json::Value;
use std::collections::HashSet;

const MAX_LINES: usize = 1_000;
const MAX_LINE: usize = 400;

/// The lines a visitor reads in `html`.
pub fn lines(html: &str) -> Vec<String> {
    fn is_inline(tag: &str) -> bool {
        matches!(
            tag,
            "a" | "abbr"
                | "b"
                | "bdi"
                | "cite"
                | "code"
                | "del"
                | "em"
                | "font"
                | "i"
                | "ins"
                | "kbd"
                | "mark"
                | "q"
                | "s"
                | "small"
                | "span"
                | "strong"
                | "sub"
                | "sup"
                | "time"
                | "u"
        )
    }
    fn end(line: &mut String, out: &mut Vec<String>) {
        let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
        line.clear();
        if words.chars().any(char::is_alphanumeric) && out.len() < MAX_LINES {
            out.push(words);
        }
    }
    fn walk(nodes: &[Node], depth: usize, line: &mut String, out: &mut Vec<String>) {
        for node in nodes {
            match node {
                Node::Text(text) => line.push_str(text),
                Node::Comment(_) => {}
                Node::Element(e) => {
                    let is_silent = matches!(
                        e.tag.as_str(),
                        "script"
                            | "style"
                            | "noscript"
                            | "template"
                            | "head"
                            | "svg"
                            | "select"
                            | "iframe"
                            | "textarea"
                    );
                    if is_silent || depth > 200 {
                        continue;
                    }
                    let inline = is_inline(&e.tag) && level_of(&e.tag).is_none();
                    if !inline {
                        end(line, out);
                    }
                    walk(&e.children, depth + 1, line, out);
                    if !inline {
                        end(line, out);
                    }
                }
            }
        }
    }
    let (mut line, mut out) = (String::new(), Vec::new());
    walk(&markup::parse(html), 0, &mut line, &mut out);
    end(&mut line, &mut out);
    out
}

fn words(text: &str) -> Vec<String> {
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    words.map(str::to_lowercase).collect()
}

/// Words next to each other, so that a line counts as said only when it is
/// there as a line, not when its words are somewhere on the page.
#[derive(Default)]
pub struct Said {
    words: HashSet<String>,
    pairs: HashSet<(String, String)>,
}

impl Said {
    pub fn add(&mut self, text: &str) {
        let words = words(text);
        for pair in words.windows(2) {
            self.pairs.insert((pair[0].clone(), pair[1].clone()));
        }
        self.words.extend(words);
    }

    pub fn html(&mut self, html: &str) {
        for line in lines(html) {
            self.add(&line);
        }
    }

    pub fn layout(layout: &Layout) -> Self {
        fn walk(block: &Block, said: &mut Said) {
            if let Some(text) = &block.text {
                said.html(text);
            }
            block.children.iter().for_each(|c| walk(c, said));
        }
        let mut said = Self::default();
        walk(&layout.tree, &mut said);
        for text in layout
            .extras
            .values()
            .flat_map(|props| props.values())
            .filter_map(Value::as_str)
        {
            said.add(text);
        }
        said
    }

    fn has(&self, line: &str) -> bool {
        let words = words(line);
        if words.len() < 2 {
            return words.iter().all(|w| self.words.contains(w));
        }
        let pairs = words.windows(2);
        let known = pairs
            .filter(|p| self.pairs.contains(&(p[0].clone(), p[1].clone())))
            .count();
        known * 10 >= (words.len() - 1) * 7
    }

    /// The lines that are not said here, shortened.
    pub fn missing(&self, lines: &[String]) -> Vec<String> {
        let mut seen = HashSet::new();
        let gone = lines
            .iter()
            .filter(|line| !self.has(line) && seen.insert(line.as_str()));
        gone.map(|line| line.chars().take(MAX_LINE).collect())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lines_that_are_gone_are_named() {
        let old = lines("<h1>Our <em>shop</em></h1><script>var a</script><p>We bake bread every day<br>and cakes on Sunday.</p><ul><li>Rye</li></ul>");
        assert_eq!(
            old,
            [
                "Our shop",
                "We bake bread every day",
                "and cakes on Sunday.",
                "Rye"
            ]
        );
        let mut said = Said::default();
        said.html("<h2>Our shop</h2><div>We bake bread every day and cakes.</div>");
        assert_eq!(said.missing(&old), ["and cakes on Sunday.", "Rye"]);
        // All its words are there, but nobody says it.
        assert_eq!(said.missing(&["bread shop day our".to_owned()]).len(), 1);
    }
}
