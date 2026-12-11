//! Parse CSS from the export and keep only allowlisted, sanitized properties.

use super::report::Warning;
use gesso_core::css::{normalize_prop, sanitize_css};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector {
    Tag,
    Class,
    Id,
    TagClass,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selector: Selector,
    pub tag: String,
    pub class: String,
    pub id: String,
    pub decls: BTreeMap<String, String>,
}

/// Parse a stylesheet. `@` rules are skipped and reported. Unknown properties
/// and unsafe values are dropped (fail closed).
pub fn parse_sheet(css: &str, path: &str, warnings: &mut Vec<Warning>) -> Vec<Rule> {
    let mut rules = Vec::new();
    let mut i = 0;
    let b = css.as_bytes();
    while i < b.len() {
        skip_ws_and_comments(b, &mut i);
        if i >= b.len() {
            break;
        }
        if b[i] == b'@' {
            let start = i;
            skip_at_rule(b, &mut i);
            let snippet: String = css[start..i.min(css.len())].chars().take(40).collect();
            warnings.push(Warning::css(
                path,
                format!("skipped at-rule {}", snippet.trim()),
            ));
            continue;
        }
        let sel_start = i;
        while i < b.len() && b[i] != b'{' {
            if b[i] == b'}' {
                i += 1;
                break;
            }
            i += 1;
        }
        if i >= b.len() || b[i] != b'{' {
            break;
        }
        let selector = css[sel_start..i].trim();
        i += 1;
        let body_start = i;
        let mut depth = 1u32;
        while i < b.len() && depth > 0 {
            match b[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body_end = i.saturating_sub(1);
        let body = css.get(body_start..body_end).unwrap_or("");
        let decls = parse_decls(body, path, warnings);
        for sel in split_selectors(selector) {
            match parse_selector(sel) {
                Some(rule_sel) => rules.push(Rule {
                    selector: rule_sel.0,
                    tag: rule_sel.1,
                    class: rule_sel.2,
                    id: rule_sel.3,
                    decls: decls.clone(),
                }),
                None => {
                    if !sel.trim().is_empty() {
                        warnings.push(Warning::css(
                            path,
                            format!("unmapped selector {}", sel.trim()),
                        ));
                    }
                }
            }
        }
    }
    rules
}

/// Inline `style=""` attribute.
pub fn parse_decls(
    body: &str,
    path: &str,
    warnings: &mut Vec<Warning>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for part in body.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((raw_key, raw_val)) = part.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        let mut val = raw_val.trim();
        if let Some(stripped) = val.strip_suffix("!important") {
            val = stripped.trim_end();
        }
        match normalize_prop(key) {
            Some(prop) => match sanitize_css(&prop, val) {
                Some(safe) => {
                    out.insert(prop, safe.to_owned());
                }
                None => warnings.push(Warning::css(path, format!("dropped value {key}"))),
            },
            None => warnings.push(Warning::css(path, format!("dropped property {key}"))),
        }
    }
    out
}

/// Merge matching rules plus inline style (inline wins).
pub fn computed(
    tag: &str,
    class_attr: &str,
    id_attr: &str,
    inline: &BTreeMap<String, String>,
    rules: &[Rule],
) -> BTreeMap<String, String> {
    let mut scored: Vec<(u32, &BTreeMap<String, String>)> = Vec::new();
    let classes: Vec<&str> = class_attr.split_whitespace().collect();
    let tag = tag.to_ascii_lowercase();
    for rule in rules {
        let Some(spec) = matches_rule(rule, &tag, &classes, id_attr) else {
            continue;
        };
        scored.push((spec, &rule.decls));
    }
    scored.sort_by_key(|(s, _)| *s);
    let mut out = BTreeMap::new();
    for (_, decls) in scored {
        out.extend(decls.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    out.extend(inline.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

fn matches_rule(rule: &Rule, tag: &str, classes: &[&str], id: &str) -> Option<u32> {
    match rule.selector {
        Selector::Tag => (rule.tag == tag).then_some(1),
        Selector::Class => classes.iter().any(|c| *c == rule.class).then_some(10),
        Selector::Id => (!id.is_empty() && id == rule.id).then_some(100),
        Selector::TagClass => {
            (rule.tag == tag && classes.iter().any(|c| *c == rule.class)).then_some(11)
        }
    }
}

fn parse_selector(raw: &str) -> Option<(Selector, String, String, String)> {
    let s = raw.trim();
    if s.is_empty()
        || s.contains(char::is_whitespace)
        || s.contains('[')
        || s.contains(':')
        || s.contains('>')
        || s.contains('+')
        || s.contains('~')
        || s.contains('*')
    {
        return None;
    }
    if let Some(rest) = s.strip_prefix('.') {
        if rest.chars().all(is_ident) && !rest.is_empty() {
            return Some((
                Selector::Class,
                String::new(),
                rest.to_ascii_lowercase(),
                String::new(),
            ));
        }
        return None;
    }
    if let Some(rest) = s.strip_prefix('#') {
        if rest.chars().all(is_ident) && !rest.is_empty() {
            return Some((Selector::Id, String::new(), String::new(), rest.to_owned()));
        }
        return None;
    }
    if let Some((tag, class)) = s.split_once('.') {
        if tag.chars().all(is_ident)
            && !tag.is_empty()
            && class.chars().all(is_ident)
            && !class.is_empty()
            && !class.contains('.')
        {
            return Some((
                Selector::TagClass,
                tag.to_ascii_lowercase(),
                class.to_ascii_lowercase(),
                String::new(),
            ));
        }
        return None;
    }
    if s.chars().all(is_ident) {
        return Some((
            Selector::Tag,
            s.to_ascii_lowercase(),
            String::new(),
            String::new(),
        ));
    }
    None
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn split_selectors(selector: &str) -> Vec<&str> {
    selector
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn skip_ws_and_comments(b: &[u8], i: &mut usize) {
    loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if *i + 1 < b.len() && b[*i] == b'/' && b[*i + 1] == b'*' {
            *i += 2;
            while *i + 1 < b.len() && !(b[*i] == b'*' && b[*i + 1] == b'/') {
                *i += 1;
            }
            *i = (*i + 2).min(b.len());
            continue;
        }
        break;
    }
}

fn skip_at_rule(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i] != b'{' && b[*i] != b';' {
        *i += 1;
    }
    if *i < b.len() && b[*i] == b';' {
        *i += 1;
        return;
    }
    if *i < b.len() && b[*i] == b'{' {
        let mut depth = 0u32;
        while *i < b.len() {
            match b[*i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    *i += 1;
                    if depth == 0 {
                        return;
                    }
                    continue;
                }
                _ => {}
            }
            *i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_unknown_props_and_keeps_allowlisted() {
        let mut w = Vec::new();
        let rules = parse_sheet(
            "h1 { color: #111111; zoom: 1; font-size: 32px } .x { background: url(x) }",
            "a.css",
            &mut w,
        );
        let h1 = rules.iter().find(|r| r.tag == "h1").unwrap();
        assert_eq!(h1.decls.get("color").map(String::as_str), Some("#111111"));
        assert_eq!(h1.decls.get("font-size").map(String::as_str), Some("32px"));
        assert!(!h1.decls.contains_key("zoom"));
        assert!(w.iter().any(|x| x.detail.contains("zoom")));
        assert!(w.iter().any(|x| x.detail.contains("dropped value")));
    }

    #[test]
    fn skips_at_rules() {
        let mut w = Vec::new();
        let rules = parse_sheet("@import url(x.css); p { color: #000000 }", "a.css", &mut w);
        assert_eq!(rules.len(), 1);
        assert!(w.iter().any(|x| x.detail.contains("at-rule")));
    }

    #[test]
    fn inline_decls_win_over_sheet() {
        let mut w = Vec::new();
        let rules = parse_sheet("p { color: #111111 }", "a.css", &mut w);
        let mut inline = BTreeMap::new();
        inline.insert("color".into(), "#ffffff".into());
        let out = computed("p", "", "", &inline, &rules);
        assert_eq!(out.get("color").map(String::as_str), Some("#ffffff"));
    }
}
