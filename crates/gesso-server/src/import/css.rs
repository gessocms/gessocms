//! Parse CSS from the export and keep only allowlisted, sanitized properties.

use super::report::{Warning, Warnings};
use gesso_core::css::{normalize_prop, sanitize_css};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const MAX_RULES: usize = 10_000;
pub const MAX_SELECTORS_PER_RULE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector {
    Tag,
    Class,
    Id,
    TagClass,
}

/// One property/value pair with the stylesheet source order it came from.
#[derive(Debug, Clone)]
pub struct Decl {
    pub value: String,
    seq: u32,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selector: Selector,
    pub tag: String,
    pub class: String,
    pub id: String,
    pub decls: Arc<BTreeMap<String, Decl>>,
}

/// Rules indexed by tag / class / id so matching is not O(elements × rules).
#[derive(Debug, Clone, Default)]
pub struct RuleIndex {
    by_tag: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_id: HashMap<String, Vec<usize>>,
    rules: Vec<Rule>,
    next_seq: u32,
}

impl RuleIndex {
    fn existing(&self, selector: Selector, tag: &str, class: &str, id: &str) -> Option<usize> {
        match selector {
            Selector::Tag => self.by_tag.get(tag).and_then(|ids| {
                ids.iter()
                    .copied()
                    .find(|&i| self.rules[i].selector == Selector::Tag)
            }),
            Selector::Class => self.by_class.get(class).and_then(|ids| {
                ids.iter()
                    .copied()
                    .find(|&i| self.rules[i].selector == Selector::Class)
            }),
            Selector::TagClass => self.by_class.get(class).and_then(|ids| {
                ids.iter().copied().find(|&i| {
                    self.rules[i].selector == Selector::TagClass && self.rules[i].tag == tag
                })
            }),
            Selector::Id => self.by_id.get(id).and_then(|ids| ids.first().copied()),
        }
    }

    pub fn push(&mut self, rule: Rule) {
        if let Some(i) = self.existing(rule.selector, &rule.tag, &rule.class, &rule.id) {
            let mut merged = (*self.rules[i].decls).clone();
            merged.extend(rule.decls.iter().map(|(k, v)| (k.clone(), v.clone())));
            self.rules[i].decls = Arc::new(merged);
            return;
        }
        let i = self.rules.len();
        match rule.selector {
            Selector::Tag => {
                self.by_tag.entry(rule.tag.clone()).or_default().push(i);
            }
            Selector::Class | Selector::TagClass => {
                self.by_class.entry(rule.class.clone()).or_default().push(i);
            }
            Selector::Id => {
                self.by_id.entry(rule.id.clone()).or_default().push(i);
            }
        }
        self.rules.push(rule);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn extend_from(&mut self, other: &Self, budget: &mut usize) {
        let offset = self.next_seq;
        for rule in &other.rules {
            if *budget == 0 {
                break;
            }
            *budget = budget.saturating_sub(1);
            let decls = rule
                .decls
                .iter()
                .map(|(k, d)| {
                    (
                        k.clone(),
                        Decl {
                            value: d.value.clone(),
                            seq: d.seq.saturating_add(offset),
                        },
                    )
                })
                .collect();
            let mut rule = rule.clone();
            rule.decls = Arc::new(decls);
            self.push(rule);
        }
        self.next_seq = self.next_seq.saturating_add(other.next_seq);
    }
}

/// Parse a stylesheet. `@` rules are skipped and reported. Unknown properties
/// and unsafe values are dropped (fail closed).
pub fn parse_sheet(
    css: &str,
    path: &str,
    warnings: &mut Warnings,
    budget: &mut usize,
) -> RuleIndex {
    let mut idx = RuleIndex::default();
    if *budget == 0 {
        warnings.push(Warning::css(path, "rule cap reached"));
        return idx;
    }
    let mut i = 0;
    let b = css.as_bytes();
    while i < b.len() {
        if *budget == 0 {
            warnings.push(Warning::css(path, "rule cap reached"));
            break;
        }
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
        let decls = Arc::new(parse_decls_seq(body, path, warnings, &mut idx.next_seq));
        for (nsel, sel) in split_selectors(selector).into_iter().enumerate() {
            if nsel >= MAX_SELECTORS_PER_RULE {
                warnings.push(Warning::css(path, "too many selectors"));
                break;
            }
            match parse_selector(sel) {
                Some(rule_sel) => {
                    if *budget == 0 {
                        warnings.push(Warning::css(path, "rule cap reached"));
                        break;
                    }
                    *budget = budget.saturating_sub(1);
                    idx.push(Rule {
                        selector: rule_sel.0,
                        tag: rule_sel.1,
                        class: rule_sel.2,
                        id: rule_sel.3,
                        decls: Arc::clone(&decls),
                    });
                }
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
    idx
}

/// Inline `style=""` attribute.
pub fn parse_decls(body: &str, path: &str, warnings: &mut Warnings) -> BTreeMap<String, String> {
    let mut seq = 0;
    parse_decls_seq(body, path, warnings, &mut seq)
        .into_iter()
        .map(|(k, d)| (k, d.value))
        .collect()
}

fn parse_decls_seq(
    body: &str,
    path: &str,
    warnings: &mut Warnings,
    seq: &mut u32,
) -> BTreeMap<String, Decl> {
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
                    out.insert(
                        prop,
                        Decl {
                            value: safe.to_owned(),
                            seq: *seq,
                        },
                    );
                    *seq = seq.saturating_add(1);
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
    index: &RuleIndex,
) -> BTreeMap<String, String> {
    let mut hits: Vec<(u32, u32, &str, &str)> = Vec::new();
    // Sorted and deduped: repeats must not multiply matching work.
    let mut classes: Vec<String> = class_attr
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    classes.sort_unstable();
    classes.dedup();
    let tag_l = tag.to_ascii_lowercase();
    if let Some(ids) = index.by_tag.get(&tag_l) {
        for &i in ids {
            push_hits(&index.rules[i], &tag_l, &classes, id_attr, &mut hits);
        }
    }
    for class in &classes {
        if let Some(ids) = index.by_class.get(class) {
            for &i in ids {
                push_hits(&index.rules[i], &tag_l, &classes, id_attr, &mut hits);
            }
        }
    }
    if !id_attr.is_empty() {
        if let Some(ids) = index.by_id.get(id_attr) {
            for &i in ids {
                push_hits(&index.rules[i], &tag_l, &classes, id_attr, &mut hits);
            }
        }
    }
    hits.sort_by_key(|(spec, seq, _, _)| (*spec, *seq));
    let mut out = BTreeMap::new();
    for (_, _, prop, value) in hits {
        out.insert(prop.to_owned(), value.to_owned());
    }
    out.extend(inline.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

fn push_hits<'a>(
    rule: &'a Rule,
    tag: &str,
    classes: &[String],
    id: &str,
    hits: &mut Vec<(u32, u32, &'a str, &'a str)>,
) {
    let Some(spec) = matches_rule(rule, tag, classes, id) else {
        return;
    };
    for (prop, d) in rule.decls.iter() {
        hits.push((spec, d.seq, prop.as_str(), d.value.as_str()));
    }
}

/// `classes` is lowercase, sorted and deduped.
fn matches_rule(rule: &Rule, tag: &str, classes: &[String], id: &str) -> Option<u32> {
    let has_class = || classes.binary_search(&rule.class).is_ok();
    match rule.selector {
        Selector::Tag => (rule.tag == tag).then_some(1),
        Selector::Class => has_class().then_some(10),
        Selector::Id => (!id.is_empty() && id == rule.id).then_some(100),
        Selector::TagClass => (rule.tag == tag && has_class()).then_some(11),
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
    use super::super::report::MAX_WARNINGS;
    use super::*;

    #[test]
    fn drops_unknown_props_and_keeps_allowlisted() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            "h1 { color: #111111; zoom: 1; font-size: 32px } .x { background: url(x) }",
            "a.css",
            &mut w,
            &mut budget,
        );
        let h1 = idx.rules.iter().find(|r| r.tag == "h1").unwrap();
        assert_eq!(
            h1.decls.get("color").map(|d| d.value.as_str()),
            Some("#111111")
        );
        assert_eq!(
            h1.decls.get("font-size").map(|d| d.value.as_str()),
            Some("32px")
        );
        assert!(!h1.decls.contains_key("zoom"));
        assert!(w.iter().any(|x| x.detail.contains("zoom")));
        assert!(w.iter().any(|x| x.detail.contains("dropped value")));
    }

    #[test]
    fn skips_at_rules() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            "@import url(x.css); p { color: #000000 }",
            "a.css",
            &mut w,
            &mut budget,
        );
        assert_eq!(idx.len(), 1);
        assert!(w.iter().any(|x| x.detail.contains("at-rule")));
    }

    #[test]
    fn inline_decls_win_over_sheet() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet("p { color: #111111 }", "a.css", &mut w, &mut budget);
        let mut inline = BTreeMap::new();
        inline.insert("color".into(), "#ffffff".into());
        let out = computed("p", "", "", &inline, &idx);
        assert_eq!(out.get("color").map(String::as_str), Some("#ffffff"));
    }

    #[test]
    fn huge_stylesheet_is_capped() {
        let mut sheet = String::new();
        for _ in 0..20_000 {
            sheet.push_str("a,a,a,a{color:#000000;zz:1}");
        }
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(&sheet, "big.css", &mut w, &mut budget);
        assert!(idx.len() <= MAX_RULES);
        assert!(
            idx.len() < 1000,
            "repeated identical selectors must merge, got {}",
            idx.len()
        );
        let finished = w.finish();
        assert!(finished.len() <= MAX_WARNINGS + 1);
    }

    #[test]
    fn duplicate_selectors_merge_and_match_fast() {
        let mut sheet = String::new();
        for i in 0..10_000 {
            sheet.push_str(&format!("p{{color:#{i:06x}}}"));
        }
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(&sheet, "dup.css", &mut w, &mut budget);
        assert_eq!(
            idx.len(),
            1,
            "identical selectors must collapse to one rule"
        );
        assert_eq!(
            idx.rules[0].decls.get("color").map(|d| d.value.as_str()),
            Some("#00270f")
        );
        let started = std::time::Instant::now();
        let mut last = BTreeMap::new();
        for _ in 0..4_000 {
            last = computed("p", "", "", &BTreeMap::new(), &idx);
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "matching 10k duplicate p rules over 4k elements took {:?}",
            started.elapsed()
        );
        assert_eq!(last.get("color").map(String::as_str), Some("#00270f"));
    }

    #[test]
    fn tag_class_is_indexed_by_class() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            "p.note { color: #111111 } p { color: #000000 } .note { font-size: 18px }",
            "a.css",
            &mut w,
            &mut budget,
        );
        let out = computed("p", "note", "", &BTreeMap::new(), &idx);
        assert_eq!(out.get("color").map(String::as_str), Some("#111111"));
        assert_eq!(out.get("font-size").map(String::as_str), Some("18px"));
        let other = computed("div", "note", "", &BTreeMap::new(), &idx);
        assert_eq!(other.get("color"), None);
        assert_eq!(other.get("font-size").map(String::as_str), Some("18px"));
    }

    #[test]
    fn same_specificity_follows_source_order_not_class_attr() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            ".a { color: #111111 } .b { color: #222222 }",
            "a.css",
            &mut w,
            &mut budget,
        );
        let out = computed("p", "b a", "", &BTreeMap::new(), &idx);
        assert_eq!(out.get("color").map(String::as_str), Some("#222222"));
    }

    #[test]
    fn repeated_classes_do_not_multiply_work() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            ".a { color: #111111; opacity: 1 } div.a { width: 1px }",
            "a.css",
            &mut w,
            &mut budget,
        );
        let class = "b ".repeat(100_000) + &"a A ".repeat(50_000);
        let start = std::time::Instant::now();
        let out = computed("div", &class, "", &BTreeMap::new(), &idx);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn merged_selector_keeps_later_decl_source_order() {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(
            ".a { color: #111111 } .b { color: #222222 } .a { color: #333333 }",
            "a.css",
            &mut w,
            &mut budget,
        );
        let out = computed("p", "a b", "", &BTreeMap::new(), &idx);
        assert_eq!(out.get("color").map(String::as_str), Some("#333333"));
    }
}
