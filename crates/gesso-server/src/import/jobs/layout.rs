//! The pages an import makes itself: the page of one post, category or writer,
//! the list of posts, and the start page. They carry no words of their own, so
//! they fit a site in any language, and are ordinary pages to edit.

use crate::import::migrate::{
    BundleCollection, CollectionKind, CollectionPlan, FieldKind, FieldTarget, ImportBundle,
    ImportPlan, AUTHOR, BODY, EXCERPT, IMAGE, TITLE,
};
use gesso_core::changes::NodeExtras;
use gesso_core::content::{new_id, Binding, Dir, Filter, FilterOp, ListConfig, Node, SortKey};
use serde_json::{json, Map, Value};

/// Posts on one page of the list.
const PER_PAGE: u32 = 10;
/// Posts below a category or a writer.
const PER_GROUP: u32 = 100;
const ON_START_PAGE: u32 = 5;

const COLUMN: &[(&str, &str)] = &[
    ("max-width", "720px"),
    ("margin", "0 auto"),
    ("display", "flex"),
    ("flex-direction", "column"),
    ("gap", "24px"),
];
const MUTED: (&str, &str) = ("color", "var(--site-muted)");
const IMAGE_STYLE: &[(&str, &str)] = &[("max-width", "100%"), ("height", "auto")];

/// A node with what the site stores beside the tree.
pub(super) struct Block {
    pub node: Node,
    pub extras: NodeExtras,
}

impl Block {
    fn new(kind: &str) -> Self {
        Self {
            node: Node {
                id: new_id(),
                kind: kind.to_owned(),
                style: Map::new(),
                text: None,
                binding: None,
                children: Vec::new(),
            },
            extras: NodeExtras::new(),
        }
    }

    fn style(mut self, style: &[(&str, &str)]) -> Self {
        let own = style.iter().map(|(k, v)| ((*k).to_owned(), json!(v)));
        self.node.style.extend(own);
        self
    }

    fn text(mut self, text: &str) -> Self {
        self.node.text = Some(text.to_owned());
        self
    }

    fn prop(mut self, key: &str, value: Value) -> Self {
        let own = self.extras.entry(self.node.id.clone()).or_default();
        own.insert(key.to_owned(), value);
        self
    }

    fn bind(mut self, collection: &str, field: Option<&str>, props: &[(&str, &str)]) -> Self {
        self.node.binding = Some(Binding {
            collection: collection.to_owned(),
            field: field.map(str::to_owned),
            props: props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..Binding::default()
        });
        self
    }

    fn list(mut self, list: ListConfig) -> Self {
        if let Some(binding) = &mut self.node.binding {
            binding.list = Some(list);
        }
        self
    }

    fn with(mut self, children: impl IntoIterator<Item = Block>) -> Self {
        for child in children {
            self.node.children.push(child.node);
            self.extras.extend(child.extras);
        }
        self
    }
}

fn node(kind: &str, style: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut node = Block::new(kind).style(style).node;
    node.children = children;
    node
}

pub(super) fn section(children: Vec<Node>) -> Node {
    let column = node("container", COLUMN, children);
    node("section", &[("padding", "64px 24px")], vec![column])
}

pub(super) fn root(style: &[(&str, &str)]) -> Node {
    node("page", style, Vec::new())
}

fn page(blocks: Vec<Block>, style: &[(&str, &str)]) -> Block {
    let column = Block::new("container").style(COLUMN).with(blocks);
    let section = Block::new("section")
        .style(&[("padding", "64px 24px")])
        .with([column]);
    Block::new("page").style(style).with([section])
}

fn heading(level: u8) -> Block {
    Block::new("heading").prop("level", json!(level))
}

/// A page that is a text.
pub(super) fn text_page(
    title: &str,
    image: Option<(String, String)>,
    texts: Vec<String>,
    list: Option<Block>,
    style: &[(&str, &str)],
) -> Block {
    let mut blocks = vec![heading(1).text(title)];
    blocks.extend(image.map(|(src, alt)| {
        Block::new("image")
            .style(IMAGE_STYLE)
            .prop("src", json!(src))
            .prop("alt", json!(alt))
    }));
    let texts = texts
        .iter()
        .map(|html| Block::new("text").text(html).prop("rich", json!(true)));
    blocks.extend(texts);
    blocks.extend(list);
    page(blocks, style)
}

/// What the layouts have to know about one collection of the import.
pub(super) struct Shape<'a> {
    /// Slug on the site.
    pub slug: &'a str,
    pub kind: CollectionKind,
    pub name: &'a str,
    pub path: Option<&'a str>,
    plan: &'a CollectionPlan,
    source: &'a BundleCollection,
}

impl<'a> Shape<'a> {
    pub fn all(bundle: &'a ImportBundle, plan: &'a ImportPlan) -> Vec<Self> {
        let pairs = plan.collections.iter().zip(&bundle.collections);
        pairs
            .filter_map(|(plan, source)| {
                Some(Self {
                    slug: plan.target.key()?,
                    kind: plan.kind,
                    name: &plan.name,
                    path: plan.route.as_deref(),
                    plan,
                    source,
                })
            })
            .collect()
    }

    pub fn key(&self) -> &'a str {
        &self.plan.source
    }

    /// Key and kind on the site of a field, by its name in the export.
    fn field(&self, source: &str) -> Option<(&'a str, FieldKind)> {
        let f = self.plan.fields.iter().find(|f| f.source == source)?;
        match &f.target {
            FieldTarget::Skip => None,
            FieldTarget::Existing { key, kind } | FieldTarget::New { key, kind } => {
                Some((key, *kind))
            }
        }
    }

    /// Fields that point into the collection with this key in the export.
    fn refs(&self, to: Option<&str>) -> Vec<(&'a str, FieldKind, &'a str)> {
        let specs = self.source.fields.iter().filter_map(|spec| {
            let target = spec.target.as_deref()?;
            let (key, kind) = self.field(&spec.key)?;
            let refers = matches!(kind, FieldKind::Ref | FieldKind::MultiRef);
            (refers && to.is_none_or(|to| to == target)).then_some((key, kind, target))
        });
        specs.collect()
    }

    fn date(&self) -> Block {
        Block::new("text")
            .style(&[MUTED])
            .prop("format", json!("date:long"))
            .bind(
                self.slug,
                Some("$published_at"),
                &[("datetime", "$published_at")],
            )
    }

    fn image(&self) -> Option<Block> {
        let (key, kind) = self.field(IMAGE)?;
        (kind == FieldKind::Image).then(|| {
            Block::new("image").style(IMAGE_STYLE).bind(
                self.slug,
                None,
                &[("src", key), ("alt", "$title")],
            )
        })
    }

    fn shown(&self, source: &str) -> Option<Block> {
        let (key, _) = self.field(source)?;
        Some(Block::new("text").bind(self.slug, Some(key), &[]))
    }

    /// One entry of a list.
    fn card(&self) -> Block {
        let title = Block::new("link")
            .style(&[
                ("font-size", "1.5rem"),
                ("font-weight", "700"),
                ("color", "var(--site-ink)"),
            ])
            .bind(self.slug, Some("$title"), &[("href", "$url")]);
        let mut parts = vec![title];
        if self.kind == CollectionKind::Posts {
            parts.push(self.date());
        }
        parts.extend(self.shown(EXCERPT).or_else(|| self.shown("description")));
        Block::new("container")
            .style(&[
                ("display", "flex"),
                ("flex-direction", "column"),
                ("gap", "8px"),
            ])
            .with(parts)
    }

    fn cards(&self, list: ListConfig) -> Block {
        let newest = match self.kind {
            CollectionKind::Posts => vec![SortKey {
                field: "$published_at".into(),
                dir: Dir::Desc,
            }],
            _ => Vec::new(),
        };
        Block::new("collection-list")
            .style(&[
                ("display", "flex"),
                ("flex-direction", "column"),
                ("gap", "40px"),
            ])
            .bind(self.slug, None, &[])
            .list(ListConfig {
                sort: newest,
                ..list
            })
            .with([self.card()])
    }

    /// Everything in the collection, spread over pages.
    pub fn list(&self) -> Block {
        self.cards(ListConfig {
            per_page: Some(PER_PAGE),
            ..ListConfig::default()
        })
    }

    pub fn list_page(&self, style: &[(&str, &str)]) -> Block {
        page(vec![heading(1).text(self.name), self.list()], style)
    }
}

/// The categories or tags of the current post, each with its address.
fn groups(of: &Shape<'_>, key: &str, target: &str) -> Block {
    let link = Block::new("link").bind(target, Some("$title"), &[("href", "$url")]);
    Block::new("collection-list")
        .style(&[
            ("display", "flex"),
            ("flex-direction", "row"),
            ("flex-wrap", "wrap"),
            ("gap", "8px 16px"),
        ])
        .bind(of.slug, Some(key), &[])
        .list(ListConfig::default())
        .with([link])
}

/// The page of one item of `of`.
pub(super) fn template(of: &Shape<'_>, all: &[Shape<'_>], style: &[(&str, &str)]) -> Block {
    let mut blocks = vec![heading(1).bind(of.slug, Some("$title"), &[])];
    let slug_of = |key: &str| all.iter().find(|s| s.key() == key).map(|s| s.slug);
    if of.kind == CollectionKind::Posts {
        blocks.push(of.date());
        match of.field(AUTHOR) {
            Some((key, FieldKind::Ref)) => {
                let (name, url) = (format!("{key}.$title"), format!("{key}.$url"));
                let link = Block::new("link").style(&[MUTED]);
                blocks.push(link.bind(of.slug, Some(&name), &[("href", &url)]));
            }
            Some((key, _)) => {
                let text = Block::new("text").style(&[MUTED]);
                blocks.push(text.bind(of.slug, Some(key), &[]));
            }
            None => {}
        }
    }
    let author = of.field(AUTHOR).map(|(key, _)| key);
    let known = [TITLE, IMAGE, EXCERPT, BODY];
    blocks.extend(of.image());
    if of.kind != CollectionKind::Posts {
        blocks.extend(of.shown(EXCERPT));
        blocks.extend(others(of, &known));
    }
    blocks.extend(of.shown(BODY));
    for (key, kind, target) in of.refs(None) {
        let Some(target) = slug_of(target).filter(|_| Some(key) != author) else {
            continue;
        };
        if kind == FieldKind::MultiRef {
            blocks.push(groups(of, key, target));
        } else {
            let (name, url) = (format!("{key}.$title"), format!("{key}.$url"));
            blocks.push(Block::new("link").bind(of.slug, Some(&name), &[("href", &url)]));
        }
    }
    // Whatever belongs to a category, a tag or a writer is listed there.
    let mut lists = Vec::new();
    for other in all.iter().filter(|s| s.path.is_some()) {
        let is_group = |k| matches!(k, CollectionKind::Terms | CollectionKind::Authors);
        if !is_group(of.kind) || is_group(other.kind) {
            continue;
        }
        for (key, kind, _) in other.refs(Some(of.key())) {
            let filter = Filter {
                field: key.to_owned(),
                op: match kind {
                    FieldKind::MultiRef => FilterOp::Contains,
                    _ => FilterOp::Eq,
                },
                value: json!("$current"),
            };
            lists.push((
                other.name,
                other.cards(ListConfig {
                    filter: vec![filter],
                    limit: Some(PER_GROUP),
                    ..ListConfig::default()
                }),
            ));
        }
    }
    let is_one = lists.len() == 1;
    for (name, list) in lists {
        if !is_one {
            blocks.push(heading(2).text(name));
        }
        blocks.push(list);
    }
    page(blocks, style)
}

/// The fields nothing else shows, in their order.
fn others(of: &Shape<'_>, known: &[&str]) -> Vec<Block> {
    let mut out = Vec::new();
    for f in of
        .plan
        .fields
        .iter()
        .filter(|f| !known.contains(&f.source.as_str()))
    {
        let Some((key, kind)) = of.field(&f.source) else {
            continue;
        };
        out.push(match kind {
            FieldKind::Text
            | FieldKind::LongText
            | FieldKind::RichText
            | FieldKind::Number
            | FieldKind::Select => Block::new("text").bind(of.slug, Some(key), &[]),
            FieldKind::Date | FieldKind::DateTime => Block::new("text")
                .prop("format", json!("date:long"))
                .bind(of.slug, Some(key), &[("datetime", key)]),
            FieldKind::Image => Block::new("image").style(IMAGE_STYLE).bind(
                of.slug,
                None,
                &[("src", key), ("alt", "$title")],
            ),
            FieldKind::Url | FieldKind::Email => {
                Block::new("link")
                    .text(&f.name)
                    .bind(of.slug, None, &[("href", key)])
            }
            // References are shown with a link to where they lead. The rest
            // has no obvious look.
            _ => continue,
        });
    }
    out
}

/// A start page with the newest posts, for a site that has none.
pub(super) fn start_page(
    title: &str,
    description: &str,
    all: &[Shape<'_>],
    style: &[(&str, &str)],
) -> Block {
    let mut blocks = vec![heading(1).text(title)];
    if !description.trim().is_empty() {
        blocks.push(Block::new("text").text(description.trim()));
    }
    let posts = all.iter().find(|s| s.kind == CollectionKind::Posts);
    if let Some((posts, path)) = posts.and_then(|s| Some((s, s.path?))) {
        blocks.push(posts.cards(ListConfig {
            limit: Some(ON_START_PAGE),
            ..ListConfig::default()
        }));
        let link = Block::new("link").text(posts.name);
        blocks.push(link.prop("href", json!(format!("/{path}/"))));
    }
    page(blocks, style)
}
