//! Cheap checks on a GraphQL document before it is validated or executed.
//!
//! - one operation, and it must be a query (no mutations, no subscriptions);
//! - depth, selection count, alias count and directive count caps;
//! - a cost estimate where a list field multiplies the cost of everything
//!   below it by its `first` argument (default page size when absent);
//! - output rows are not the only work: a list with a `filter` or a non-slug
//!   `sort` may scan its whole collection, so it costs [`SCAN_COST`] more and
//!   at most [`MAX_SCANS`] of them fit in one request;
//! - `__schema` / `__type` rejected unless introspection is enabled.
//!
//! Fragments are expanded with a cycle check, so a fragment bomb counts
//! every expansion.

use async_graphql::parser::types::{
    DocumentOperations, ExecutableDocument, OperationType, Selection, SelectionSet,
};
use async_graphql::parser::{parse_query, Positioned};
use serde_json::Value;

pub const MAX_DEPTH: usize = 12;
/// Standard introspection queries nest about 13 levels (`ofType` chains).
pub const MAX_DEPTH_INTROSPECTION: usize = 16;

/// Depth cap for a server with or without introspection.
pub fn max_depth(introspection: bool) -> usize {
    if introspection {
        MAX_DEPTH_INTROSPECTION
    } else {
        MAX_DEPTH
    }
}
pub const MAX_SELECTIONS: usize = 300;
pub const MAX_ALIASES: usize = 30;
pub const MAX_DIRECTIVES: usize = 20;
pub const MAX_COST: u64 = 5_000;
/// Extra cost of a list that may scan its whole collection (see `scans_rows`).
pub const SCAN_COST: u64 = 500;
/// Most such lists in one request, whatever their cost.
pub const MAX_SCANS: usize = 3;

/// Page size assumed for a list without `first` (matches the resolvers).
const DEFAULT_FIRST: u64 = crate::api_rest::DEFAULT_PAGE_SIZE as u64;
/// Root fields count as default-size lists (over-counts single lookups, which
/// is the safe side).
fn is_list_root(name: &str) -> bool {
    !name.starts_with("__")
}

struct Walk<'a> {
    doc: &'a ExecutableDocument,
    vars: &'a Value,
    introspection: bool,
    selections: usize,
    aliases: usize,
    directives: usize,
    cost: u64,
    scans: usize,
    stack: Vec<&'a str>,
}

/// `Ok(())` or a client-facing reason.
pub fn check(query: &str, vars: &Value, introspection: bool) -> Result<(), String> {
    let doc = parse_query(query).map_err(|e| format!("syntax error: {e}"))?;
    let op = match &doc.operations {
        DocumentOperations::Single(op) => op,
        DocumentOperations::Multiple(ops) => {
            let mut it = ops.values();
            match (it.next(), it.next()) {
                (Some(op), None) => op,
                _ => return Err("only one operation per request".into()),
            }
        }
    };
    if op.node.ty != OperationType::Query {
        return Err("only queries are allowed".into());
    }
    let mut w = Walk {
        doc: &doc,
        vars,
        introspection,
        selections: 0,
        aliases: 0,
        directives: op.node.directives.len(),
        cost: 0,
        scans: 0,
        stack: Vec::new(),
    };
    w.set(&op.node.selection_set, 1, 1)?;
    Ok(())
}

impl<'a> Walk<'a> {
    fn set(
        &mut self,
        set: &'a Positioned<SelectionSet>,
        depth: usize,
        mult: u64,
    ) -> Result<(), String> {
        let max = max_depth(self.introspection);
        if depth > max {
            return Err(format!("query is deeper than {max}"));
        }
        for sel in &set.node.items {
            self.selections += 1;
            if self.selections > MAX_SELECTIONS {
                return Err(format!("query has more than {MAX_SELECTIONS} selections"));
            }
            match &sel.node {
                Selection::Field(f) => {
                    let f = &f.node;
                    let name = f.name.node.as_str();
                    if (name == "__schema" || name == "__type") && !self.introspection {
                        return Err("introspection is disabled".into());
                    }
                    if f.alias.is_some() {
                        self.aliases += 1;
                        if self.aliases > MAX_ALIASES {
                            return Err(format!("query has more than {MAX_ALIASES} aliases"));
                        }
                    }
                    self.count_directives(f.directives.len())?;
                    self.cost = self.cost.saturating_add(mult);
                    if self.scans_rows(f) {
                        self.scans += 1;
                        if self.scans > MAX_SCANS {
                            return Err(format!(
                                "query has more than {MAX_SCANS} filtered or sorted lists"
                            ));
                        }
                        self.cost = self.cost.saturating_add(SCAN_COST.saturating_mul(mult));
                    }
                    if self.cost > MAX_COST {
                        return Err(format!("query cost exceeds {MAX_COST}"));
                    }
                    let first = f
                        .arguments
                        .iter()
                        .find(|(n, _)| n.node.as_str() == "first")
                        .map(|(_, v)| self.first_value(&v.node));
                    let child = match first {
                        Some(n) => mult.saturating_mul(n),
                        None if depth == 1 && is_list_root(name) => {
                            mult.saturating_mul(DEFAULT_FIRST)
                        }
                        None => mult,
                    };
                    self.set(&f.selection_set, depth + 1, child)?;
                }
                Selection::InlineFragment(frag) => {
                    self.count_directives(frag.node.directives.len())?;
                    // Fragments do not add depth.
                    self.set(&frag.node.selection_set, depth, mult)?;
                }
                Selection::FragmentSpread(spread) => {
                    self.count_directives(spread.node.directives.len())?;
                    let name = spread.node.fragment_name.node.as_str();
                    if self.stack.contains(&name) {
                        return Err("fragment cycle".into());
                    }
                    let Some(def) = self.doc.fragments.get(&spread.node.fragment_name.node) else {
                        return Err(format!("unknown fragment {name}"));
                    };
                    self.stack.push(name);
                    self.set(&def.node.selection_set, depth, mult)?;
                    self.stack.pop();
                }
            }
        }
        Ok(())
    }

    /// A list that may read every row of its collection: any `filter`
    /// (JSON fields are not indexed), or a sort other than by slug.
    fn scans_rows(&self, f: &async_graphql::parser::types::Field) -> bool {
        f.arguments.iter().any(|(n, v)| {
            let text = v.node.to_string();
            let value = match text.strip_prefix('$') {
                Some(var) => match self.vars.get(var) {
                    None | Some(Value::Null) => return false,
                    Some(Value::String(s)) => s.clone(),
                    Some(_) => return n.node.as_str() == "filter",
                },
                None => text,
            };
            match n.node.as_str() {
                "filter" => value != "null",
                "sort" => !matches!(value.as_str(), "null" | "SLUG_ASC" | "SLUG_DESC"),
                _ => false,
            }
        })
    }

    fn count_directives(&mut self, n: usize) -> Result<(), String> {
        self.directives += n;
        if self.directives > MAX_DIRECTIVES {
            return Err(format!("query has more than {MAX_DIRECTIVES} directives"));
        }
        Ok(())
    }

    /// `first` as a cost multiplier; unknown or bad values count as the cap.
    fn first_value(&self, v: &dyn std::fmt::Display) -> u64 {
        const CAP: u64 = gesso_db::published::MAX_PAGE_SIZE as u64;
        // GraphQL syntax: an int literal like `100` or a variable like `$n`.
        let text = v.to_string();
        let n = match text.strip_prefix('$') {
            Some(name) => self.vars.get(name).and_then(Value::as_u64),
            None => text.parse::<u64>().ok(),
        };
        n.unwrap_or(CAP).clamp(1, CAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ok(q: &str) -> Result<(), String> {
        check(q, &json!({}), false)
    }

    #[test]
    fn accepts_a_normal_query() {
        ok("{ posts(first: 10) { items { slug data { title } } nextCursor } }").unwrap();
        ok("query Q { page(slug: \"about\") { title } }").unwrap();
    }

    #[test]
    fn rejects_mutations_subscriptions_and_batches() {
        assert!(ok("mutation { x }").unwrap_err().contains("only queries"));
        assert!(ok("subscription { x }")
            .unwrap_err()
            .contains("only queries"));
        assert!(ok("query A { a } query B { b }")
            .unwrap_err()
            .contains("one operation"));
    }

    #[test]
    fn rejects_deep_wide_and_aliased_queries() {
        let deep = format!(
            "{}x{}",
            "{ a ".repeat(MAX_DEPTH + 1),
            " }".repeat(MAX_DEPTH + 1)
        );
        assert!(ok(&deep).unwrap_err().contains("deeper"));
        let aliases: String = (0..=MAX_ALIASES).map(|i| format!("a{i}: pages ")).collect();
        assert!(ok(&format!("{{ {aliases} }}")).is_err());
        let wide: String = (0..=MAX_SELECTIONS).map(|i| format!("f{i} ")).collect();
        assert!(ok(&format!("{{ page(slug: \"x\") {{ {wide} }} }}")).is_err());
    }

    #[test]
    fn cost_multiplies_by_first() {
        let fields = "items { slug updatedAt data { a b c d e f g h } }";
        let one = format!("{{ posts(first: 100) {{ {fields} }} }}");
        ok(&one).unwrap();
        let many: String = (0..6)
            .map(|i| format!("p{i}: posts(first: 100) {{ {fields} }} "))
            .collect();
        assert!(ok(&format!("{{ {many} }}")).unwrap_err().contains("cost"));
        // A variable cannot hide the size.
        let q = format!("query($n: Int) {{ {} }}", many.replace("100", "$n"));
        assert!(check(&q, &json!({ "n": 100 }), false).is_err());
    }

    #[test]
    fn filtered_and_sorted_lists_pay_for_the_scan() {
        // The review's probe: many cheap-looking aliased filtered lists.
        let probe: String = (0..29)
            .map(|i| {
                format!(
                    "a{i}: posts(first: 1, filter: {{ body: {{ contains: \"zzzz\" }} }}) {{ hasNextPage }} "
                )
            })
            .collect();
        assert!(ok(&format!("{{ {probe} }}"))
            .unwrap_err()
            .contains("filtered or sorted"));

        let list = |args: &str, n: usize| -> String {
            let fields: String = (0..n)
                .map(|i| format!("a{i}: posts(first: 1{args}) {{ hasNextPage }} "))
                .collect();
            format!("{{ {fields} }}")
        };
        let filter = ", filter: { rank: { gt: 1 } }";
        ok(&list(filter, MAX_SCANS)).unwrap();
        assert!(ok(&list(filter, MAX_SCANS + 1)).is_err());
        assert!(ok(&list(", sort: UPDATED_DESC", MAX_SCANS + 1)).is_err());
        // Slug order uses the slug index: not a scan.
        ok(&list(", sort: SLUG_DESC", MAX_SCANS + 5)).unwrap();
        ok(&list(", filter: null", MAX_SCANS + 5)).unwrap();

        // Variables are looked up, so they cannot hide a scan.
        let vars = |n: usize| -> String {
            let fields: String = (0..n)
                .map(|i| format!("a{i}: posts(first: 1, filter: $f, sort: $s) {{ hasNextPage }} "))
                .collect();
            format!("query($f: PostsFilter, $s: ItemSort) {{ {fields} }}")
        };
        let q = vars(MAX_SCANS + 1);
        assert!(check(&q, &json!({ "f": { "rank": { "gt": 1 } } }), false).is_err());
        assert!(check(&q, &json!({ "s": "UPDATED_ASC" }), false).is_err());
        check(&q, &json!({ "s": "SLUG_ASC" }), false).unwrap();
        check(&q, &json!({}), false).unwrap();
    }

    #[test]
    fn fragment_cycles_and_bombs_are_caught() {
        assert!(
            ok("{ ...A } fragment A on Query { ...B } fragment B on Query { ...A }")
                .unwrap_err()
                .contains("cycle")
        );
        let bomb = "{ ...A } \
            fragment A on Query { ...B ...B ...B ...B ...B ...B ...B ...B } \
            fragment B on Query { ...C ...C ...C ...C ...C ...C ...C ...C } \
            fragment C on Query { ...D ...D ...D ...D ...D ...D ...D ...D } \
            fragment D on Query { pages { items { slug } } }";
        assert!(ok(bomb).is_err());
    }

    #[test]
    fn introspection_is_gated() {
        assert!(ok("{ __schema { types { name } } }")
            .unwrap_err()
            .contains("introspection"));
        assert!(ok("{ __type(name: \"Page\") { name } }").is_err());
        check("{ __schema { types { name } } }", &json!({}), true).unwrap();
        ok("{ __typename }").unwrap();
    }
}
