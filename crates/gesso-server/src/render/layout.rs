//! The design an item gets while nobody has made one: its title, a line with
//! dates and names, the text, the pictures, and everything else with a label.
//!
//! A new template starts from the same design, so that nothing on the site
//! moves on the day a template is published.

use gesso_core::changes::{to_content_tree, Node, NodeExtras};
use gesso_core::content::{
    Binding, Field, FieldType, Filter, FilterOp, ListConfig, Shape, SubField,
};
use gesso_render::CollectionItem;
use serde_json::{json, Value};

/// Lays out the items of one collection.
pub(crate) struct Layout<'a> {
    pub schema: &'a [Shape],
    pub shape: &'a Shape,
    /// Leave out what this item has nothing for. Without it, every field has
    /// its place.
    pub item: Option<&'a CollectionItem>,
    /// Begins and ends where the header does, in the text styles of the site.
    /// Items that still have no design keep the look they had: visitors see it.
    pub aligned: bool,
}

fn is_day(ty: FieldType) -> bool {
    matches!(ty, FieldType::Date | FieldType::DateTime)
}

/// Field types that are names, and say so without a label.
fn is_meta(ty: FieldType) -> bool {
    matches!(
        ty,
        FieldType::Select | FieldType::Reference | FieldType::MultiRef
    )
}

fn style(node: &mut Node, css: &[(&str, &str)]) {
    let css = css.iter().map(|(k, v)| ((*k).to_owned(), json!(v)));
    node.style.extend(css);
}

fn plain(kind: &str, css: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut node = Node {
        id: String::new(),
        kind: kind.into(),
        props: Default::default(),
        style: Default::default(),
        content: None,
        binding: None,
        children,
    };
    style(&mut node, css);
    node
}

/// One of the text styles of the site.
fn look(node: &mut Node, name: &str) {
    node.props.insert("look".into(), json!(name));
}

impl Layout<'_> {
    /// The tree in the shape of the editor. `id` names its nodes.
    pub(crate) fn tree(&self, id: &mut dyn FnMut() -> String) -> Node {
        let collection = &self.shape.collection;
        let fields: Vec<&Field> = self
            .shape
            .fields
            .iter()
            .filter(|f| collection.title_field.as_ref() != Some(&f.key) && self.filled(&f.key))
            .collect();
        let of = |ty: FieldType| fields.iter().copied().filter(move |f| f.field_type == ty);

        let heading = self.bound("heading", Some("$title"), &[]);
        let mut head = vec![self.title(heading)];
        let day = fields.iter().copied().find(|f| is_day(f.field_type));
        let mut meta: Vec<Node> = Vec::new();
        if let Some(field) = day {
            meta.push(self.date(&field.key));
        } else if self.is_article() {
            meta.push(self.date("$published_at"));
        }
        let named = fields.iter().copied().filter(|f| is_meta(f.field_type));
        meta.extend(named.map(|f| self.names(f)));
        if !meta.is_empty() {
            let css = [
                ("display", "flex"),
                ("flex-wrap", "wrap"),
                ("gap", "4px 20px"),
                // A text has a margin and a link has none.
                ("align-items", "baseline"),
                ("font-size", "15px"),
                ("color", "var(--site-muted)"),
            ];
            head.push(plain("container", &css, meta));
        }
        let css = [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "14px"),
        ];
        let mut body = vec![plain("container", &css, head)];

        body.extend(of(FieldType::Image).map(|f| {
            let mut image = self.bound("image", None, &[("src", &f.key)]);
            style(
                &mut image,
                &[
                    ("width", "100%"),
                    ("height", "auto"),
                    ("border-radius", "8px"),
                ],
            );
            image
        }));
        let article = self.is_article();
        body.extend(of(FieldType::LongText).enumerate().map(|(n, f)| {
            let mut text = self.bound("text", Some(&f.key), &[]);
            if n == 0 && article {
                match self.aligned {
                    true => look(&mut text, "lead"),
                    false => style(&mut text, &[("font-size", "20px"), ("line-height", "1.5")]),
                }
            }
            text
        }));
        body.extend(of(FieldType::RichText).map(|f| self.bound("text", Some(&f.key), &[])));
        body.extend(of(FieldType::Gallery).map(|f| self.pictures(f)));
        body.extend(of(FieldType::Repeater).filter_map(|f| self.rows(f)));
        let rest = fields.iter().copied();
        let rest = rest.filter(|f| day.is_none_or(|d| d.key != f.key));
        let facts: Vec<Node> = rest.filter_map(|f| self.fact(f)).collect();
        if !facts.is_empty() {
            let css = [("border-top", "1px solid var(--site-line)")];
            body.push(plain("container", &css, facts));
        }
        let mut root = self.frame("32px", Some("720px"), body);
        name(&mut root, id);
        root
    }

    /// A page that lists every item, some at a time.
    pub(crate) fn list_page(&self, id: &mut dyn FnMut() -> String) -> Node {
        let collection = &self.shape.collection;
        let mut heading = self.title(plain("heading", &[], Vec::new()));
        heading.content = Some(collection.name.clone());
        let list = ListConfig {
            per_page: Some(if self.is_stream() { 10 } else { 12 }),
            ..ListConfig::default()
        };
        let width = match (self.is_stream(), self.aligned) {
            (true, _) => Some("720px"),
            // A shelf is as wide as the header.
            (false, true) => None,
            (false, false) => Some("1080px"),
        };
        let mut root = self.frame("40px", width, vec![heading, self.cards(2, list)]);
        name(&mut root, id);
        root
    }

    /// The heading of a page.
    fn title(&self, mut heading: Node) -> Node {
        heading.props.insert("level".into(), json!(1));
        if self.aligned {
            look(&mut heading, "title");
            style(&mut heading, &[("margin", "0")]);
        } else {
            let css = [
                ("font-size", "44px"),
                ("line-height", "1.15"),
                ("mobile:font-size", "32px"),
            ];
            style(&mut heading, &css);
        }
        heading
    }

    /// One column with everything in it.
    fn frame(&self, gap: &str, width: Option<&str>, children: Vec<Node>) -> Node {
        let css = [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", gap),
        ];
        let mut inner = plain("container", &css, children);
        if let Some(width) = width {
            style(&mut inner, &[("max-width", width)]);
        }
        let css = match self.aligned {
            true => [
                ("padding", "var(--site-space-xxl) var(--site-gutter)"),
                ("mobile:padding", "var(--site-space-xl) var(--site-gutter)"),
            ],
            false => {
                style(&mut inner, &[("margin", "0 auto")]);
                [("padding", "64px 24px"), ("mobile:padding", "40px 20px")]
            }
        };
        plain("section", &css, vec![inner])
    }

    /// [`Layout::tree`] for something that groups others, such as a tag or a
    /// writer: below it stands every item of `of` that points at it.
    pub(crate) fn group_tree(&self, of: &Layout<'_>, id: &mut dyn FnMut() -> String) -> Node {
        let mut root = self.tree(id);
        let slug = &self.shape.collection.slug;
        let field = of
            .shape
            .fields
            .iter()
            .find(|f| f.options.collection.as_ref() == Some(slug));
        if let (Some(field), Some(inner)) = (field, root.children.first_mut()) {
            let list = ListConfig {
                per_page: Some(if of.is_stream() { 10 } else { 12 }),
                filter: vec![Filter {
                    field: field.key.clone(),
                    op: match field.field_type {
                        FieldType::MultiRef => FilterOp::Contains,
                        _ => FilterOp::Eq,
                    },
                    value: json!("$current"),
                }],
                ..ListConfig::default()
            };
            let mut list = of.cards(2, list);
            name(&mut list, id);
            inner.children.push(list);
        }
        root
    }

    /// People read these one after the other, the newest first. Anything else
    /// is looked over like a shelf.
    fn is_stream(&self) -> bool {
        let sort = &self.shape.collection.settings.sort;
        sort.first().is_none_or(|key| key.field == "$published_at")
    }

    fn cards(&self, level: u8, list: ListConfig) -> Node {
        let collection = &self.shape.collection;
        let seo = &collection.settings.seo;
        let of = |key: &Option<String>, ty: FieldType| {
            let mut fields = self.shape.fields.iter().filter(|f| f.field_type == ty);
            let named = key.as_ref();
            let named = named.and_then(|key| self.shape.fields.iter().find(|f| &f.key == key));
            named.or_else(|| fields.next())
        };
        let mut words = Vec::new();
        let linked: &[(&str, &str)] = match collection.route {
            Some(_) => &[("href", "$url")],
            None => &[],
        };
        let mut title = self.bound("heading", Some("$title"), linked);
        title.props.insert("level".into(), json!(level));
        if self.aligned {
            look(&mut title, "subheading");
        } else {
            let size = if self.is_stream() { "26px" } else { "20px" };
            style(&mut title, &[("font-size", size), ("line-height", "1.3")]);
        }
        let mut fields = self.shape.fields.iter();
        let day = match fields.find(|f| is_day(f.field_type)) {
            Some(field) => Some(self.date(&field.key)),
            None => self.is_stream().then(|| self.date("$published_at")),
        };
        words.push(title);
        words.extend(day.map(|mut day| {
            let css = [("font-size", "15px"), ("color", "var(--site-muted)")];
            style(&mut day, &css);
            day
        }));
        words.extend(
            of(&seo.description, FieldType::LongText)
                .map(|f| self.bound("text", Some(&f.key), &[])),
        );
        let picture = of(&seo.image, FieldType::Image).map(|f| {
            let mut image = self.bound("image", None, &[("src", &f.key)]);
            style(
                &mut image,
                &[
                    ("width", "100%"),
                    ("height", "auto"),
                    ("aspect-ratio", "3/2"),
                    ("object-fit", "cover"),
                    ("border-radius", "8px"),
                ],
            );
            image
        });
        let column = |gap| {
            [
                ("display", "flex"),
                ("flex-direction", "column"),
                ("gap", gap),
            ]
        };
        for word in &mut words {
            style(word, &[("margin", "0")]);
        }
        let shelf = !self.is_stream() && picture.is_some();
        let words = plain("container", &column("8px"), words);
        let card = match picture {
            Some(picture) => plain("container", &column("16px"), vec![picture, words]),
            None => words,
        };
        let mut out = self.bound("collection-list", None, &[]);
        if let Some(binding) = &mut out.binding {
            binding.list = Some(list);
        }
        if shelf {
            let css = [
                ("display", "grid"),
                ("grid-template-columns", "1fr 1fr 1fr"),
                ("gap", "40px 32px"),
                ("tablet:grid-template-columns", "1fr 1fr"),
                ("mobile:grid-template-columns", "1fr"),
            ];
            style(&mut out, &css);
        } else {
            style(&mut out, &column("48px"));
        }
        out.children = vec![card];
        out
    }

    /// There is something to read, so the day it came out matters.
    fn is_article(&self) -> bool {
        let rich = |f: &Field| f.field_type == FieldType::RichText;
        self.shape.fields.iter().any(rich)
    }

    fn filled(&self, key: &str) -> bool {
        self.item
            .is_none_or(|item| item.data.get(key).is_some_and(|v| !v.is_empty()))
    }

    fn bound(&self, kind: &str, field: Option<&str>, props: &[(&str, &str)]) -> Node {
        let mut node = plain(kind, &[], Vec::new());
        node.binding = Some(Binding {
            collection: self.shape.collection.slug.clone(),
            field: field.map(str::to_owned),
            props: props
                .iter()
                .map(|(prop, key)| ((*prop).to_owned(), (*key).to_owned()))
                .collect(),
            ..Binding::default()
        });
        node
    }

    fn date(&self, key: &str) -> Node {
        let mut node = self.bound("text", Some(key), &[("datetime", key)]);
        node.props.insert("format".into(), json!("date:long"));
        node
    }

    /// The names a choice or a reference stands for, linked to their pages.
    fn names(&self, field: &Field) -> Node {
        let key = &field.key;
        let target = field.options.collection.as_deref();
        let target = target.and_then(|slug| self.schema.iter().find(|s| s.collection.slug == slug));
        let has_pages = target.is_some_and(|s| s.collection.route.is_some());
        match (field.field_type, target) {
            (FieldType::Reference, _) if has_pages => {
                let url = format!("{key}.$url");
                self.bound("link", Some(key), &[("href", &url)])
            }
            (FieldType::MultiRef, Some(target)) => {
                let of = Layout {
                    schema: self.schema,
                    shape: target,
                    item: None,
                    aligned: self.aligned,
                };
                let one = match has_pages {
                    true => of.bound("link", Some("$title"), &[("href", "$url")]),
                    false => of.bound("text", Some("$title"), &[]),
                };
                let mut list = self.bound("collection-list", Some(key), &[]);
                style(
                    &mut list,
                    &[
                        ("display", "flex"),
                        ("flex-wrap", "wrap"),
                        ("gap", "4px 12px"),
                    ],
                );
                list.children = vec![one];
                list
            }
            _ => self.bound("text", Some(key), &[]),
        }
    }

    fn pictures(&self, field: &Field) -> Node {
        let mut image = self.bound("image", Some(&field.key), &[]);
        style(
            &mut image,
            &[
                ("width", "100%"),
                ("height", "auto"),
                ("border-radius", "8px"),
            ],
        );
        let mut list = self.bound("collection-list", Some(&field.key), &[]);
        style(
            &mut list,
            &[
                ("display", "grid"),
                ("grid-template-columns", "1fr 1fr"),
                ("gap", "16px"),
                ("mobile:grid-template-columns", "1fr"),
            ],
        );
        list.children = vec![image];
        list
    }

    /// A block for each row of a repeater. `None` when none of its parts can
    /// be shown.
    fn rows(&self, field: &Field) -> Option<Node> {
        let part = |sub: &SubField| {
            let key = format!("{}.{}", field.key, sub.key);
            Some(match sub.field_type {
                FieldType::Image => {
                    let mut image = self.bound("image", None, &[("src", &key)]);
                    style(&mut image, &[("max-width", "100%"), ("height", "auto")]);
                    image
                }
                FieldType::Date | FieldType::DateTime => self.date(&key),
                FieldType::Url | FieldType::Email | FieldType::File => {
                    self.bound("link", Some(&key), &[("href", &key)])
                }
                FieldType::Text
                | FieldType::LongText
                | FieldType::RichText
                | FieldType::Number
                | FieldType::Select
                | FieldType::Reference => self.bound("text", Some(&key), &[]),
                _ => return None,
            })
        };
        let mut parts: Vec<Node> = field.options.fields.iter().filter_map(part).collect();
        let first = parts.first_mut()?;
        if first.kind == "text" {
            style(first, &[("font-weight", "600")]);
        }
        let css = [
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "4px"),
        ];
        let mut list = self.bound("collection-list", Some(&field.key), &[]);
        style(&mut list, &css);
        style(&mut list, &[("gap", "20px")]);
        list.children = vec![plain("container", &css, parts)];
        let mut heading = plain("heading", &[("font-size", "24px")], Vec::new());
        heading.props.insert("level".into(), json!(2));
        heading.content = Some(field.name.clone());
        let mut both = plain(
            "container",
            &[
                ("display", "flex"),
                ("flex-direction", "column"),
                ("gap", "16px"),
            ],
            vec![heading, list],
        );
        self.only_with(field, &mut both);
        Some(both)
    }

    /// A name without a value says nothing. An item that is laid out for itself
    /// has no such field to begin with.
    fn only_with(&self, field: &Field, node: &mut Node) {
        if self.item.is_none() {
            node.binding = self.bound("", None, &[("shown", &field.key)]).binding;
        }
    }

    /// Name and value on one line.
    fn fact(&self, field: &Field) -> Option<Node> {
        let key = &field.key;
        let value = match field.field_type {
            FieldType::Text | FieldType::Number => self.bound("text", Some(key), &[]),
            FieldType::Date | FieldType::DateTime => self.date(key),
            FieldType::Url | FieldType::Email | FieldType::File => {
                self.bound("link", Some(key), &[("href", key)])
            }
            _ => return None,
        };
        let css = [
            ("min-width", "160px"),
            ("font-size", "15px"),
            ("color", "var(--site-muted)"),
        ];
        let mut label = plain("text", &css, Vec::new());
        label.content = Some(field.name.clone());
        let mut line = plain(
            "container",
            &[
                ("display", "flex"),
                ("flex-wrap", "wrap"),
                ("gap", "2px 24px"),
                ("align-items", "baseline"),
                ("padding", "12px 0"),
                ("border-bottom", "1px solid var(--site-line)"),
            ],
            vec![label, value],
        );
        self.only_with(field, &mut line);
        Some(line)
    }
}

fn name(node: &mut Node, id: &mut dyn FnMut() -> String) {
    node.id = id();
    for child in &mut node.children {
        name(child, id);
    }
}

/// `tree` as a page stores it: what a node shows besides its text is kept
/// apart, by node.
pub(crate) fn stored(tree: &Node) -> (gesso_core::content::Node, NodeExtras) {
    fn collect(node: &Node, out: &mut NodeExtras) {
        if !node.props.is_empty() {
            let props = node.props.clone().into_iter().collect();
            out.insert(node.id.clone(), props);
        }
        node.children.iter().for_each(|c| collect(c, out));
    }
    let mut extras = NodeExtras::new();
    collect(tree, &mut extras);
    (to_content_tree(tree), extras)
}

/// `tree` as the renderer reads it.
pub(crate) fn json(tree: &Node) -> Value {
    json!(tree)
}
