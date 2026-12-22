//! The design a new item template starts with, made from the fields that the
//! collection has. It is an ordinary tree: everything in it can be changed.

use gesso_core::changes::{extras_into_seo, NodeExtras};
use gesso_core::content::{new_id, Binding, Collection, Field, FieldType, ListConfig, Node};
use serde_json::{json, Map, Value};

/// Names that say what a short text is for. Others are shown as they come.
const KICKERS: &[&str] = &["category", "kicker", "section", "tag", "topic", "type"];
const LEADS: &[&str] = &[
    "abstract",
    "description",
    "excerpt",
    "intro",
    "introduction",
    "lead",
    "standfirst",
    "subtitle",
    "summary",
    "teaser",
];

const GUTTER: &str = "var(--site-gutter, 24px)";
const MUTED: (&str, &str) = ("color", "var(--site-muted, inherit)");
const PLAIN: (&str, &str) = ("margin", "0");

/// The tree and the SEO map that carries the props of its nodes.
pub(super) fn starting(collection: &Collection, fields: &[Field]) -> (Node, Map<String, Value>) {
    let mut desk = Desk {
        collection: &collection.slug,
        extras: NodeExtras::new(),
    };
    let tree = desk.page(collection, fields);
    let mut seo = Map::new();
    extras_into_seo(&mut seo, &desk.extras);
    (tree, seo)
}

struct Desk<'a> {
    collection: &'a str,
    extras: NodeExtras,
}

type Style<'s> = &'s [(&'s str, &'s str)];

impl Desk<'_> {
    fn node(&self, kind: &str, style: Style<'_>, children: Vec<Node>) -> Node {
        let style = style.iter().map(|(k, v)| ((*k).to_owned(), json!(v)));
        Node {
            id: new_id(),
            kind: kind.into(),
            style: style.collect(),
            text: None,
            binding: None,
            children,
        }
    }

    /// A node that shows `field`, and its other parts from `props`.
    fn bound(
        &self,
        kind: &str,
        field: Option<&str>,
        props: &[(&str, &str)],
        style: Style<'_>,
    ) -> Node {
        let props = props.iter().map(|(k, v)| ((*k).into(), (*v).into()));
        let binding = Binding {
            collection: self.collection.into(),
            field: field.map(Into::into),
            props: props.collect(),
            ..Binding::default()
        };
        Node {
            binding: Some(binding),
            ..self.node(kind, style, Vec::new())
        }
    }

    fn set(&mut self, node: &Node, prop: &str, value: Value) {
        let props = self.extras.entry(node.id.clone()).or_default();
        props.insert(prop.into(), value);
    }

    fn date(&mut self, key: &str) -> Node {
        let node = self.bound("text", Some(key), &[("datetime", key)], &[PLAIN]);
        self.set(&node, "format", json!("date:long"));
        node
    }

    fn page(&mut self, collection: &Collection, fields: &[Field]) -> Node {
        use FieldType as T;
        let title = collection.title_field.as_deref();
        let mut left: Vec<&Field> = fields
            .iter()
            .filter(|f| title != Some(f.key.as_str()))
            .collect();
        let mut take = |fits: &dyn Fn(&Field) -> bool| {
            let at = left.iter().position(|f| fits(f))?;
            Some(left.remove(at))
        };
        let called = |f: &Field, names: &[&str]| names.contains(&f.key.as_str());
        let short = |f: &Field| matches!(f.field_type, T::Text | T::Select | T::Reference);
        let kicker = take(&|f| short(f) && called(f, KICKERS))
            .or_else(|| take(&|f| f.field_type == T::Select));
        let lead = take(&|f| matches!(f.field_type, T::Text | T::LongText) && called(f, LEADS));
        let writer = take(&|f| f.field_type == T::Reference);
        let day = take(&|f| matches!(f.field_type, T::Date | T::DateTime));
        let cover = take(&|f| f.field_type == T::Image);

        let mut head = Vec::new();
        if let Some(f) = kicker {
            let style = [
                PLAIN,
                ("font-size", "0.9375rem"),
                ("color", "var(--site-link, inherit)"),
            ];
            head.push(self.bound("text", Some(&f.key), &[], &style));
        }
        let heading = self.bound(
            "heading",
            Some("$title"),
            &[],
            &[
                PLAIN,
                ("font-size", "clamp(2rem, 5vw, 3.25rem)"),
                ("line-height", "1.12"),
            ],
        );
        self.set(&heading, "level", json!(1));
        head.push(heading);
        if let Some(f) = lead {
            let style = [
                PLAIN,
                ("font-size", "1.25rem"),
                ("line-height", "1.55"),
                MUTED,
            ];
            head.push(self.bound("text", Some(&f.key), &[], &style));
        }
        let by = writer.map_or("$author", |f| &f.key);
        let day = day.map_or("$published_at", |f| &f.key);
        let line = vec![self.bound("text", Some(by), &[], &[PLAIN]), self.date(day)];
        let style = [
            ("display", "flex"),
            ("flex-wrap", "wrap"),
            ("gap", "4px 20px"),
            ("font-size", "0.9375rem"),
            MUTED,
        ];
        head.push(self.node("container", &style, line));
        let style = [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "20px"),
        ];
        let mut children = vec![self.node("container", &style, head)];
        if let Some(f) = cover {
            let style = [("width", "100%"), ("border-radius", "8px")];
            children.push(self.bound("image", None, &[("src", &f.key), ("alt", "$title")], &style));
        }
        for field in left {
            children.extend(self.field(field));
        }
        let column = [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "40px"),
            ("mobile:gap", "28px"),
            ("width", "100%"),
            ("max-width", "44rem"),
            ("margin", "0 auto"),
        ];
        let column = self.node("container", &column, children);
        let (wide, narrow) = (format!("88px {GUTTER}"), format!("48px {GUTTER}"));
        let style = [("padding", wide.as_str()), ("mobile:padding", &narrow)];
        self.node("section", &style, vec![column])
    }

    /// What a field shows below the head of the page. `None` for one that has
    /// nothing to read or look at.
    fn field(&mut self, field: &Field) -> Option<Node> {
        use FieldType as T;
        let key = field.key.as_str();
        let (prose, body) = ([("font-size", "1.125rem"), ("line-height", "1.7")], [PLAIN]);
        Some(match field.field_type {
            T::RichText => self.bound("text", Some(key), &[], &prose),
            T::LongText => {
                let style = [PLAIN, prose[0], prose[1]];
                self.bound("text", Some(key), &[], &style)
            }
            T::Text | T::Number | T::Select | T::Reference => {
                self.bound("text", Some(key), &[], &body)
            }
            T::Date | T::DateTime => self.date(key),
            T::Image => {
                let props = [("src", key), ("alt", "$title")];
                self.bound("image", None, &props, &[("width", "100%")])
            }
            T::Url | T::Email | T::File => {
                let mut link = self.bound("link", None, &[("href", key)], &[]);
                link.text = Some(field.name.clone());
                link
            }
            T::Gallery => {
                let image = self.bound("image", Some(key), &[], &[("width", "100%")]);
                let grid = [
                    ("display", "grid"),
                    ("grid-template-columns", "1fr 1fr"),
                    ("gap", "16px"),
                    ("mobile:grid-template-columns", "1fr"),
                ];
                self.repeat(key, &grid, vec![image])
            }
            T::MultiRef => {
                let name = self.bound("text", Some(key), &[], &body);
                let row = [
                    ("display", "flex"),
                    ("flex-wrap", "wrap"),
                    ("gap", "4px 16px"),
                    MUTED,
                ];
                self.repeat(key, &row, vec![name])
            }
            T::Repeater => {
                let parts = field.options.fields.iter().filter_map(|sub| {
                    let from = format!("{key}.{}", sub.key);
                    match sub.field_type {
                        T::Image => Some(self.bound("image", Some(&from), &[], &[])),
                        T::Text
                        | T::LongText
                        | T::RichText
                        | T::Number
                        | T::Date
                        | T::DateTime
                        | T::Select
                        | T::Reference => Some(self.bound("text", Some(&from), &[], &body)),
                        _ => None,
                    }
                });
                let parts: Vec<Node> = parts.collect();
                if parts.is_empty() {
                    return None;
                }
                let column = [
                    ("display", "flex"),
                    ("flex-direction", "column"),
                    ("gap", "8px"),
                ];
                let row = self.node("container", &column, parts);
                let rows = [
                    ("display", "flex"),
                    ("flex-direction", "column"),
                    ("gap", "24px"),
                ];
                self.repeat(key, &rows, vec![row])
            }
            T::Bool | T::Color | T::Json => return None,
        })
    }

    /// A list over the values of one field of the item.
    fn repeat(&self, key: &str, style: Style<'_>, children: Vec<Node>) -> Node {
        let mut list = self.bound("collection-list", Some(key), &[], style);
        if let Some(binding) = &mut list.binding {
            binding.list = Some(ListConfig::default());
        }
        list.children = children;
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::{FieldOptions, Schema, Shape};

    #[test]
    fn every_kind_of_field_gets_a_binding_that_is_allowed() {
        let options = |ty| match ty {
            FieldType::Repeater => json!({ "fields": [
                { "key": "step", "name": "Step", "type": "text" },
                { "key": "photo", "name": "Photo", "type": "image" },
            ] }),
            FieldType::Reference | FieldType::MultiRef => json!({ "collection": "posts" }),
            _ => json!({}),
        };
        let fields: Vec<Field> = FieldType::ALL
            .into_iter()
            .chain([FieldType::Image, FieldType::Date, FieldType::Reference])
            .enumerate()
            .map(|(i, ty)| Field {
                name: format!("Field {i}"),
                key: format!("field{i}"),
                field_type: ty,
                options: serde_json::from_value::<FieldOptions>(options(ty)).unwrap(),
                ..Field::default()
            })
            .collect();
        let collection = Collection {
            slug: "posts".into(),
            title_field: Some("field0".into()),
            ..Collection::default()
        };
        let (tree, seo) = starting(&collection, &fields);
        let schema = Schema {
            collections: vec![Shape { collection, fields }],
        };
        fn look(node: &Node, schema: &Schema, count: &mut usize) {
            for (key, value) in &node.style {
                let value = value.as_str().unwrap();
                let clean = gesso_core::css::sanitize_style(key, value);
                assert_eq!(clean, Some(value), "{key}");
            }
            if let Some(binding) = &node.binding {
                *count += 1;
                binding.validate().unwrap();
                schema.check(&node.kind, binding, Some("posts")).unwrap();
            }
            node.children.iter().for_each(|n| look(n, schema, count));
        }
        let mut count = 0;
        look(&tree, &schema, &mut count);
        // All but the title, yes or no, color and JSON, and two in each list.
        assert_eq!(count, 1 + (18 + 3 - 4) + 4);
        assert!(json!(seo).to_string().contains("date:long"), "{seo:?}");
    }
}
