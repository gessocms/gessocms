//! The pages an import makes itself: the page of one post, category or writer,
//! the list of posts, and the start page. They carry no words of their own, so
//! they fit a site in any language, and are ordinary pages to edit.

use crate::import::migrate::{
    BundleCollection, BundleItem, CollectionKind, CollectionPlan, FieldKind, FieldTarget,
    ImportBundle, ImportPlan, Layout, AUTHOR, BODY, EXCERPT, IMAGE, TITLE,
};
use gesso_core::changes::NodeExtras;
use gesso_core::content::{new_id, Binding, Dir, Filter, FilterOp, ListConfig, Node, SortKey};
use serde_json::{json, Map, Value};

/// Entries on one page of a list, also of the ones below a category or a writer.
const PER_PAGE: u32 = 10;
const ON_START_PAGE: u32 = 6;
const GROUPS_ON_START_PAGE: u32 = 9;

type Style = [(&'static str, &'static str)];

/// The first section of a page, with its title. The look is the one of the
/// starter sites.
const TOP: &Style = &[
    ("padding", "88px var(--site-gutter) 40px"),
    ("mobile:padding", "55px var(--site-gutter) 25px"),
];
/// The sections after it.
const MORE: &Style = &[
    ("padding", "32px var(--site-gutter) 72px"),
    ("mobile:padding", "20px var(--site-gutter) 48px"),
];
/// A page that is a text, to its end.
const ARTICLE: &Style = &[
    ("padding", "88px var(--site-gutter) 96px"),
    ("mobile:padding", "55px var(--site-gutter) 60px"),
];
/// For lists.
const WIDE: &str = "64em";
/// For text: about 75 characters in a line.
const NARROW: &str = "42em";
const STACK: &Style = &[
    ("display", "flex"),
    ("flex-direction", "column"),
    ("align-items", "flex-start"),
];
const TITLE_STYLE: &Style = &[
    ("margin", "0"),
    ("max-width", "18em"),
    ("font-size", "clamp(2rem, 4.8vw, 3.25rem)"),
    ("font-weight", "600"),
    ("line-height", "1.08"),
    ("letter-spacing", "-0.025em"),
];
const LEAD: &Style = &[
    ("margin", "0"),
    ("max-width", "34em"),
    ("font-size", "1.25rem"),
    ("line-height", "1.55"),
    ("color", "var(--site-muted)"),
    ("mobile:font-size", "1.125rem"),
];
const HEADING: &Style = &[
    ("margin", "0"),
    ("font-size", "1.5rem"),
    ("font-weight", "600"),
    ("line-height", "1.25"),
    ("letter-spacing", "-0.01em"),
];
const TEXT: &Style = &[
    ("width", "100%"),
    ("font-size", "1.125rem"),
    ("line-height", "1.7"),
    ("mobile:font-size", "1.0625rem"),
];
/// Dates and names around the text itself.
const SMALL: &Style = &[
    ("margin", "0"),
    ("font-size", "0.9375rem"),
    ("line-height", "1.5"),
    ("color", "var(--site-muted)"),
];
const IMAGE_STYLE: &Style = &[
    ("width", "100%"),
    ("height", "auto"),
    ("border-radius", "8px"),
];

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

/// A section for a list at the end of a page that has a design of its own.
pub(super) fn section(children: Vec<Node>) -> Node {
    let mut section = band(MORE, WIDE, Vec::new()).node;
    section.children[0].children = children;
    section
}

pub(super) fn root(style: &[(&str, &str)]) -> Node {
    node("page", style, Vec::new())
}

fn page(sections: Vec<Block>, style: &[(&str, &str)]) -> Block {
    Block::new("page").style(style).with(sections)
}

/// A section with one column of blocks.
fn band(style: &Style, width: &str, blocks: Vec<Block>) -> Block {
    let column = Block::new("container")
        .style(STACK)
        .style(&[
            ("gap", "24px"),
            ("width", "100%"),
            ("max-width", width),
            ("margin", "0 auto"),
        ])
        .with(blocks);
    Block::new("section").style(style).with([column])
}

fn heading(level: u8, style: &Style) -> Block {
    Block::new("heading")
        .style(style)
        .prop("level", json!(level))
}

/// A page that is a text.
pub(super) fn text_page(
    title: &str,
    image: Option<(String, String)>,
    texts: Vec<String>,
    list: Option<Block>,
    style: &[(&str, &str)],
) -> Block {
    let mut blocks = vec![heading(1, TITLE_STYLE).text(title)];
    blocks.extend(image.map(|(src, alt)| {
        Block::new("image")
            .style(IMAGE_STYLE)
            .prop("src", json!(src))
            .prop("alt", json!(alt))
    }));
    let texts = texts.iter().map(|html| {
        Block::new("text")
            .style(TEXT)
            .text(html)
            .prop("rich", json!(true))
    });
    blocks.extend(texts);
    let mut sections = vec![band(
        if list.is_some() { TOP } else { ARTICLE },
        NARROW,
        blocks,
    )];
    sections.extend(list.map(|list| band(MORE, WIDE, vec![list])));
    page(sections, style)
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
            FieldTarget::Skip | FieldTarget::Published => None,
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

    /// The design the old pages of its entries had, with everything called as
    /// it is on this site.
    pub fn old_design(&self, all: &[Self]) -> Option<Layout> {
        let mut out = self.source.template.clone()?;
        let children = std::mem::take(&mut out.tree.children);
        let children = children
            .into_iter()
            .filter_map(|c| self.renamed(c, all, false));
        out.tree.children = children.collect();
        Some(out)
    }

    /// `None` for a block that shows a field the site did not take. In the rows
    /// of a field the names are the ones of the row.
    fn renamed(&self, mut node: Node, all: &[Self], is_row: bool) -> Option<Node> {
        let mut rows = is_row;
        if let Some(binding) = &mut node.binding {
            let of = all.iter().find(|s| s.key() == binding.collection)?;
            let name = |key: &str| match key.starts_with('$') {
                true => Some(key.to_owned()),
                false => Some(of.field(key)?.0.to_owned()),
            };
            let in_row = is_row && of.key() == self.key();
            binding.collection = of.slug.to_owned();
            if let Some(field) = binding.field.take() {
                let kind = of.field(&field).map(|(_, kind)| kind);
                rows |= binding.list.is_some() && kind == Some(FieldKind::Repeater);
                binding.field = Some(if in_row { field } else { name(&field)? });
            }
            if !in_row {
                let props = std::mem::take(&mut binding.props).into_iter();
                binding.props = props.filter_map(|(k, v)| Some((k, name(&v)?))).collect();
            }
        }
        let children = std::mem::take(&mut node.children).into_iter();
        node.children = children
            .filter_map(|c| self.renamed(c, all, rows))
            .collect();
        Some(node)
    }

    fn date(&self) -> Block {
        Block::new("text")
            .style(SMALL)
            .prop("format", json!("date:long"))
            .bind(
                self.slug,
                Some("$published_at"),
                &[("datetime", "$published_at")],
            )
    }

    fn image(&self, style: &Style) -> Option<Block> {
        let (key, kind) = self.field(IMAGE)?;
        (kind == FieldKind::Image).then(|| {
            Block::new("image").style(style).bind(
                self.slug,
                None,
                &[("src", key), ("alt", "$title")],
            )
        })
    }

    fn shown(&self, source: &str, style: &Style) -> Option<Block> {
        let (key, _) = self.field(source)?;
        Some(
            Block::new("text")
                .style(style)
                .bind(self.slug, Some(key), &[]),
        )
    }

    /// What it is about, in a sentence or two.
    fn about(&self, style: &Style) -> Option<Block> {
        [EXCERPT, "description", "bio"]
            .iter()
            .find_map(|key| self.shown(key, style))
    }

    /// One entry of a list: the picture beside its title, or above on phones.
    fn row(&self, level: u8) -> Block {
        let title = heading(
            level,
            &[
                ("margin", "0"),
                ("font-size", "clamp(1.375rem, 2.6vw, 1.75rem)"),
                ("font-weight", "600"),
                ("line-height", "1.25"),
                ("letter-spacing", "-0.01em"),
            ],
        );
        let mut words = Vec::new();
        if self.kind == CollectionKind::Posts {
            words.push(self.date());
        }
        words.push(title.bind(self.slug, Some("$title"), &[("href", "$url")]));
        words.extend(self.about(&[
            ("margin", "0"),
            ("max-width", "38em"),
            ("font-size", "1.0625rem"),
            ("line-height", "1.65"),
        ]));
        let words = Block::new("container")
            .style(STACK)
            .style(&[("gap", "8px"), ("min-width", "0")])
            .with(words);
        let image = self.image(&[
            ("width", "220px"),
            ("height", "auto"),
            ("aspect-ratio", "3 / 2"),
            ("object-fit", "cover"),
            ("border-radius", "8px"),
            ("mobile:width", "100%"),
            ("mobile:order", "-1"),
        ]);
        let columns = match &image {
            Some(_) => "1fr auto",
            None => "1fr",
        };
        Block::new("container")
            .style(&[
                ("display", "grid"),
                ("grid-template-columns", columns),
                ("gap", "16px 40px"),
                ("padding", "32px 0"),
                ("border-top", "1px solid var(--site-line)"),
                ("mobile:grid-template-columns", "1fr"),
                ("mobile:padding", "24px 0"),
            ])
            .with([words])
            .with(image)
    }

    fn rows(&self, level: u8, list: ListConfig) -> Block {
        let newest = match self.kind {
            CollectionKind::Posts => vec![SortKey {
                field: "$published_at".into(),
                dir: Dir::Desc,
            }],
            _ => Vec::new(),
        };
        Block::new("collection-list")
            .style(&[("width", "100%")])
            .bind(self.slug, None, &[])
            .list(ListConfig {
                sort: newest,
                ..list
            })
            .with([self.row(level)])
    }

    /// Everything in the collection, spread over pages.
    pub fn list(&self) -> Block {
        self.rows(2, paged(Vec::new()))
    }

    pub fn list_page(&self, style: &[(&str, &str)]) -> Block {
        let title = heading(1, TITLE_STYLE).text(self.name);
        page(
            vec![
                band(TOP, WIDE, vec![title]),
                band(MORE, WIDE, vec![self.list()]),
            ],
            style,
        )
    }

    /// The names of all, side by side.
    fn tiles(&self) -> Block {
        let name = heading(
            3,
            &[
                ("margin", "0"),
                ("font-size", "1.125rem"),
                ("font-weight", "600"),
                ("line-height", "1.25"),
                ("letter-spacing", "-0.01em"),
            ],
        );
        let tile = Block::new("container")
            .style(STACK)
            .style(&[
                ("gap", "6px"),
                ("padding", "20px 0 0"),
                ("border-top", "1px solid var(--site-line)"),
            ])
            .with([name.bind(self.slug, Some("$title"), &[("href", "$url")])])
            .with(self.about(SMALL));
        Block::new("collection-list")
            .style(&[
                ("display", "grid"),
                ("grid-template-columns", "1fr 1fr 1fr"),
                ("gap", "24px 32px"),
                ("width", "100%"),
                ("mobile:grid-template-columns", "1fr 1fr"),
            ])
            .bind(self.slug, None, &[])
            .list(ListConfig {
                filter: vec![Filter {
                    field: "$slug".into(),
                    op: FilterOp::Ne,
                    value: json!(UNCATEGORIZED),
                }],
                limit: Some(GROUPS_ON_START_PAGE),
                ..ListConfig::default()
            })
            .with([tile])
    }
}

/// Where WordPress puts what has no category.
const UNCATEGORIZED: &str = "uncategorized";

fn paged(filter: Vec<Filter>) -> ListConfig {
    ListConfig {
        filter,
        per_page: Some(PER_PAGE),
        ..ListConfig::default()
    }
}

/// The categories or tags of the current post, each with its address.
fn groups(of: &Shape<'_>, key: &str, target: &str) -> Block {
    let link = Block::new("link").style(SMALL);
    Block::new("collection-list")
        .style(&[
            ("display", "flex"),
            ("flex-wrap", "wrap"),
            ("gap", "4px 14px"),
        ])
        .bind(of.slug, Some(key), &[])
        .list(ListConfig::default())
        .with([link.bind(target, Some("$title"), &[("href", "$url")])])
}

/// The page of one item of `of`.
pub(super) fn template(of: &Shape<'_>, all: &[Shape<'_>], style: &[(&str, &str)]) -> Block {
    match of.kind {
        CollectionKind::Terms | CollectionKind::Authors => group_page(of, all, style),
        _ => item_page(of, all, style),
    }
}

/// A post, or anything else that is there to be read.
fn item_page(of: &Shape<'_>, all: &[Shape<'_>], style: &[(&str, &str)]) -> Block {
    let mut blocks = Vec::new();
    if of.kind == CollectionKind::Posts {
        blocks.push(of.date());
    }
    blocks.push(heading(1, TITLE_STYLE).bind(of.slug, Some("$title"), &[]));
    let author = of.field(AUTHOR).map(|(key, _)| key);
    let mut about = Vec::new();
    if of.kind == CollectionKind::Posts {
        about.extend(of.field(AUTHOR).map(|(key, kind)| {
            match kind {
                FieldKind::Ref => {
                    let (name, url) = (format!("{key}.$title"), format!("{key}.$url"));
                    let link = Block::new("link").style(SMALL);
                    link.style(&[("color", "var(--site-link)")]).bind(
                        of.slug,
                        Some(&name),
                        &[("href", &url)],
                    )
                }
                _ => Block::new("text")
                    .style(SMALL)
                    .bind(of.slug, Some(key), &[]),
            }
        }));
    }
    for (key, kind, target) in of.refs(None) {
        let target = all.iter().find(|s| s.key() == target).map(|s| s.slug);
        let Some(target) = target.filter(|_| Some(key) != author) else {
            continue;
        };
        about.push(match kind {
            FieldKind::MultiRef => groups(of, key, target),
            _ => {
                let (name, url) = (format!("{key}.$title"), format!("{key}.$url"));
                let link = Block::new("link").style(SMALL);
                link.bind(of.slug, Some(&name), &[("href", &url)])
            }
        });
    }
    if !about.is_empty() {
        let line = Block::new("container").style(&[
            ("display", "flex"),
            ("flex-wrap", "wrap"),
            ("gap", "4px 20px"),
        ]);
        blocks.push(line.with(about));
    }
    blocks.extend(of.image(IMAGE_STYLE));
    if of.kind != CollectionKind::Posts {
        blocks.extend(of.shown(EXCERPT, LEAD));
        blocks.extend(others(of, &[TITLE, IMAGE, EXCERPT, BODY]));
    }
    blocks.extend(of.shown(BODY, TEXT));
    page(vec![band(ARTICLE, NARROW, blocks)], style)
}

/// A category, a tag or a writer, with everything that belongs to it.
fn group_page(of: &Shape<'_>, all: &[Shape<'_>], style: &[(&str, &str)]) -> Block {
    let mut top = Vec::new();
    top.extend(of.image(&[
        ("width", "112px"),
        ("height", "auto"),
        ("aspect-ratio", "1 / 1"),
        ("object-fit", "cover"),
        ("border-radius", "56px"),
    ]));
    top.push(heading(1, TITLE_STYLE).bind(of.slug, Some("$title"), &[]));
    top.extend(of.about(LEAD));
    let shown = [TITLE, IMAGE, EXCERPT, "description", "bio", BODY];
    top.extend(others(of, &shown));
    top.extend(of.shown(BODY, TEXT));
    let mut lists = Vec::new();
    for other in all.iter().filter(|s| s.path.is_some()) {
        if matches!(other.kind, CollectionKind::Terms | CollectionKind::Authors) {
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
            lists.push((other, filter));
        }
    }
    let is_one = lists.len() == 1;
    let mut more = Vec::new();
    for (at, (other, filter)) in lists.into_iter().enumerate() {
        if !is_one {
            more.push(heading(2, HEADING).text(other.name));
        }
        // One list of a page can be spread over several.
        let list = match at {
            0 => paged(vec![filter]),
            _ => ListConfig {
                filter: vec![filter],
                limit: Some(PER_PAGE),
                ..ListConfig::default()
            },
        };
        more.push(other.rows(if is_one { 2 } else { 3 }, list));
    }
    let mut sections = vec![band(TOP, WIDE, top)];
    if !more.is_empty() {
        sections.push(band(MORE, WIDE, more));
    }
    page(sections, style)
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
            | FieldKind::Select => {
                let style = [("margin", "0"), ("line-height", "1.65")];
                Block::new("text")
                    .style(&style)
                    .bind(of.slug, Some(key), &[])
            }
            FieldKind::Date | FieldKind::DateTime => Block::new("text")
                .style(SMALL)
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
    let about = description.trim();
    let mut top = vec![heading(1, TITLE_STYLE).text(title)];
    if !about.is_empty() {
        top.push(Block::new("text").style(LEAD).text(about));
    }
    let mut sections = vec![band(TOP, WIDE, top)];
    let posts = all.iter().find(|s| s.kind == CollectionKind::Posts);
    if let Some((posts, path)) = posts.and_then(|s| Some((s, s.path?))) {
        let newest = posts.rows(
            3,
            ListConfig {
                limit: Some(ON_START_PAGE),
                ..ListConfig::default()
            },
        );
        let all_of_them = Block::new("link")
            .style(&[
                ("color", "var(--site-link)"),
                ("font-size", "1.0625rem"),
                ("line-height", "1.5"),
            ])
            .text(&format!("{} \u{2192}", posts.name))
            .prop("href", json!(format!("/{path}/")));
        let name = heading(2, HEADING).text(posts.name);
        sections.push(band(MORE, WIDE, vec![name, newest, all_of_them]));
    }
    let named = |s: &&Shape<'_>| {
        let real = |i: &&BundleItem| i.slug != UNCATEGORIZED;
        s.kind == CollectionKind::Terms
            && s.path.is_some()
            && s.source.items.iter().filter(real).count() > 1
    };
    if let Some(groups) = all.iter().find(named) {
        let name = heading(2, HEADING).text(groups.name);
        sections.push(band(MORE, WIDE, vec![name, groups.tiles()]));
    }
    page(sections, style)
}
