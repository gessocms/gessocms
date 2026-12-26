//! Post meta: search engine fields, Advanced Custom Fields, WooCommerce and
//! plain custom fields.

use super::php;
use super::RawPost;
use crate::import::migrate::assets::Assets;
use crate::import::migrate::build::{field_key, label, some};
use crate::import::migrate::bundle::*;
use crate::import::migrate::dates;
use crate::import::migrate::infer::{self, Column, Guess};
use crate::import::migrate::markup;
use crate::import::migrate::notes::NoteKind;
use crate::import::migrate::slug::Taken;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Shop fields: key in WordPress, key here, label, type.
const SHOP: &[(&str, &str, &str, FieldKind)] = &[
    ("_sku", "sku", "SKU", FieldKind::Text),
    ("_price", "price", "Price", FieldKind::Number),
    (
        "_regular_price",
        "regular_price",
        "Regular price",
        FieldKind::Number,
    ),
    ("_sale_price", "sale_price", "Sale price", FieldKind::Number),
    (
        "_stock_status",
        "stock_status",
        "Stock status",
        FieldKind::Select,
    ),
    (
        "_product_image_gallery",
        "gallery",
        "Gallery",
        FieldKind::Gallery,
    ),
];

const SEO: &[&str] = &[
    "rank_math_title",
    "rank_math_description",
    "rank_math_canonical_url",
    "rank_math_robots",
    "rank_math_facebook_image",
    "jetpack_seo_html_title",
    "advanced_seo_description",
];

/// Left behind by plugins and themes. Nobody typed these as content.
const PLUGIN_PREFIXES: &[&str] = &[
    "rank_math_",
    "jetpack_",
    "onesignal_",
    "ast-",
    "astra-",
    "ocean_",
    "pyre_",
    "fusion_",
    "et_",
    "wpex_",
    "geo_",
    "wpil_",
    "litespeed_",
    "saswp_",
    "ampforwp",
    "wp_",
    "eg_",
    "sbg_",
    "rs_",
    "avada_",
];

const PLUGIN_KEYS: &[&str] = &[
    "total_sales",
    "classic-editor-remember",
    "inline_featured_image",
    "site-sidebar-layout",
    "site-content-layout",
    "theme-transparent-header-meta",
    "spay_email",
    "dsq_thread_id",
    "amazonS3_cache",
    "post_views_count",
    "slide_template",
    "enclosure",
    "om_disable_all_campaigns",
    "hide_page_title",
    "import_id",
    "original_post_id",
];

pub fn is_seo(key: &str) -> bool {
    SEO.contains(&key)
}

/// Whether a meta value is worth remembering while reading.
pub fn is_kept(key: &str, value: &str) -> bool {
    if key.is_empty() || key.len() > 200 || value.trim().is_empty() {
        return false;
    }
    if key.starts_with('_') {
        return value.starts_with("field_")
            || SHOP.iter().any(|(k, ..)| *k == key)
            || matches!(
                key,
                "_thumbnail_id"
                    | "_wp_attachment_image_alt"
                    | "_wp_old_slug"
                    | "_elementor_edit_mode"
                    | "_elementor_data"
                    | "_elementor_page_settings"
                    | "_elementor_template_type"
                    | "_bricks_page_content"
                    | "_bricks_page_content_2"
                    | "_bricks_editor_mode"
                    | "_form"
                    | "_hash"
            )
            || [
                "_menu_item_",
                "_yoast_wpseo_",
                "_aioseo",
                "_seopress_",
                "_genesis_",
            ]
            .iter()
            .any(|p| key.starts_with(p));
    }
    SEO.contains(&key)
        || !(PLUGIN_KEYS.contains(&key) || PLUGIN_PREFIXES.iter().any(|p| key.starts_with(p)))
}

/// Search engine fields of the well-known plugins.
pub fn seo(post: &RawPost, site: &str, assets: &mut Assets) -> SeoFields {
    let first = |keys: &[&str]| keys.iter().find_map(|k| post.meta(k));
    let title = first(&[
        "_yoast_wpseo_title",
        "rank_math_title",
        "_aioseo_title",
        "_aioseop_title",
        "_seopress_titles_title",
        "_genesis_title",
        "jetpack_seo_html_title",
    ]);
    let description = first(&[
        "_yoast_wpseo_metadesc",
        "rank_math_description",
        "_aioseo_description",
        "_aioseop_description",
        "_seopress_titles_desc",
        "_genesis_description",
        "advanced_seo_description",
    ]);
    let image = first(&[
        "_yoast_wpseo_opengraph-image",
        "rank_math_facebook_image",
        "_aioseo_og_image_custom_url",
        "_seopress_social_fb_img",
    ])
    .filter(|v| infer::is_url(v))
    .and_then(|url| assets.media_ref(url, ""));
    let canonical = first(&[
        "_yoast_wpseo_canonical",
        "rank_math_canonical_url",
        "_seopress_robots_canonical",
        "_genesis_canonical_uri",
    ])
    .filter(|v| infer::is_url(v) && post.link.trim_end_matches('/') != v.trim_end_matches('/'))
    .map(str::to_owned);
    let noindex = post.meta("_yoast_wpseo_meta-robots-noindex") == Some("1")
        || post.meta("_seopress_robots_index") == Some("yes")
        || post.meta("_genesis_noindex") == Some("1")
        || post
            .meta("rank_math_robots")
            .is_some_and(|v| php::list(v).iter().any(|r| r == "noindex"));
    SeoFields {
        title: title.and_then(|t| template(t, &post.title, site)),
        description: description.and_then(|t| template(t, &post.title, site)),
        image,
        canonical,
        noindex,
    }
}

/// Fill in `%%title%%` and friends. `None` when only the default is left.
fn template(text: &str, title: &str, site: &str) -> Option<String> {
    let text = markup::plain(text);
    if !text.contains('%') && !text.contains('#') {
        return some(&text);
    }
    let title = markup::plain(title);
    let mut out = String::new();
    let mut rest = text.as_str();
    let mut own_words = false;
    while !rest.is_empty() {
        let variable = ["%%", "%", "#"].iter().find_map(|mark| {
            let body = rest.strip_prefix(mark)?;
            let len = body
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                .count();
            // `#hashtag` and `50%` are words: only names in use here count.
            let name = &body[..len];
            let closed = *mark == "#" || body[len..].starts_with(mark);
            let known = matches!(
                name,
                "title"
                    | "post_title"
                    | "sitename"
                    | "site_title"
                    | "sitetitle"
                    | "sep"
                    | "separator_sa"
                    | "page"
                    | "pagenumber"
                    | "pagetotal"
                    | "excerpt"
                    | "excerpt_only"
                    | "post_excerpt"
                    | "sitedesc"
                    | "tagline"
                    | "primary_category"
                    | "category"
                    | "currentyear"
            );
            let tail = if *mark == "#" { len } else { len + mark.len() };
            (closed && known).then(|| (name, &body[tail..]))
        });
        match variable {
            Some((name, after)) => {
                match name {
                    "title" | "post_title" => out.push_str(&title),
                    "sitename" | "site_title" | "sitetitle" => out.push_str(site),
                    "sep" | "separator_sa" => out.push('-'),
                    _ => {}
                }
                rest = after;
            }
            None => {
                let c = rest.chars().next()?;
                own_words |= c.is_alphanumeric();
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let text = words.join(" ");
    let text = text.trim_matches(|c: char| c == '-' || c.is_whitespace());
    if own_words {
        some(text)
    } else {
        None
    }
}

/// Uploads by post id.
pub type Uploads = BTreeMap<u64, Upload>;

pub struct Upload {
    pub url: String,
    pub alt: String,
    pub caption: String,
}

/// Where posts and terms went, by their WordPress id.
#[derive(Default)]
pub struct Links {
    pub posts: BTreeMap<u64, Target>,
    /// Collection and slug.
    pub terms: BTreeMap<u64, (String, String)>,
}

/// Fields set up in Advanced Custom Fields, by their `field_…` key.
#[derive(Default)]
pub struct Definitions(BTreeMap<String, Definition>);

struct Definition {
    name: String,
    kind: String,
    choices: BTreeMap<String, String>,
}

impl Definitions {
    pub fn read(posts: &[RawPost]) -> Self {
        let mut map = BTreeMap::new();
        for post in posts.iter().filter(|p| p.kind == "acf-field") {
            let settings = php::unserialize(&post.content).unwrap_or_default();
            let choices = match settings.get("choices") {
                Some(Value::Object(map)) => map
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect(),
                _ => BTreeMap::new(),
            };
            let definition = Definition {
                name: post.title.clone(),
                kind: settings
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                choices,
            };
            map.insert(post.name.clone(), definition);
        }
        Self(map)
    }

    fn of(&self, post: &RawPost, key: &str) -> Option<&Definition> {
        self.0.get(post.meta(&format!("_{key}"))?)
    }
}

pub struct Context<'a> {
    pub uploads: &'a Uploads,
    pub links: &'a Links,
    pub definitions: &'a Definitions,
}

/// The custom fields of one collection.
#[derive(Default)]
pub struct MetaFields(Vec<MetaField>);

struct MetaField {
    source: String,
    spec: FieldSpec,
    read: Read,
}

enum Read {
    Guessed(Guess),
    Upload(FieldKind),
    Gallery,
    Posts,
    Terms,
    /// Stored value → label.
    Choices(BTreeMap<String, String>),
    Bool,
    Link,
    Day,
    Moment,
    Data,
    /// The fields of a row.
    Rows(MetaFields),
}

/// Rows of one value, and fields of a row. Forms do not have more.
const MAX_ROWS: usize = 500;
const MAX_ROW_FIELDS: usize = 20;

impl MetaFields {
    /// Settle on names and types by looking at every post of the collection.
    pub fn find(
        posts: &[&RawPost],
        cx: &Context<'_>,
        taken: &mut Taken,
        max: usize,
        assets: &mut Assets,
    ) -> Self {
        let mut keys: BTreeMap<&str, usize> = BTreeMap::new();
        for post in posts {
            for (key, _) in &post.meta {
                let shop = SHOP.iter().any(|(k, ..)| k == key);
                let seo = SEO.contains(&key.as_str());
                if (shop || !key.starts_with('_'))
                    && !seo
                    && key != "footnotes"
                    && !is_row(post, key)
                {
                    *keys.entry(key).or_default() += 1;
                }
            }
        }
        // With too many fields the most used ones win.
        let mut order: Vec<(&str, usize)> = keys.into_iter().collect();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        for (key, count) in order.iter().skip(max) {
            assets.notes.add_many(
                NoteKind::Field,
                key,
                "The content type has too many fields. The least used ones are left out.",
                None,
                *count,
            );
        }
        order.truncate(max);
        order.sort_by_key(|(key, _)| *key);
        let fields = order
            .into_iter()
            .map(|(key, _)| MetaField::find(key, posts, cx, taken, assets))
            .collect();
        Self(fields)
    }

    pub fn specs(&self) -> impl Iterator<Item = FieldSpec> + '_ {
        self.0.iter().map(|f| f.spec.clone())
    }

    pub fn values(
        &self,
        post: &RawPost,
        cx: &Context<'_>,
        assets: &mut Assets,
    ) -> BTreeMap<String, FieldValue> {
        let mut values = BTreeMap::new();
        for field in &self.0 {
            let Some(raw) = post.meta(&field.source) else {
                continue;
            };
            match field.value(raw, post, cx, assets) {
                Some(value) => {
                    values.insert(field.spec.key.clone(), value);
                }
                None if matches!(field.read, Read::Posts | Read::Terms) => assets.note(
                    NoteKind::Reference,
                    &field.source,
                    "It points outside the content type the rest of this field points at.",
                ),
                None => assets.note(
                    NoteKind::Field,
                    &field.source,
                    "A value could not be read as the type of its field and was left out.",
                ),
            }
        }
        values
    }
}

/// `prices_0_amount`: part of a repeating group stored next to `prices`.
fn is_row(post: &RawPost, key: &str) -> bool {
    row_parts(key).any(|(base, _, _)| {
        post.meta(base).is_some()
            && post
                .meta(&format!("_{base}"))
                .is_some_and(|v| v.starts_with("field_"))
    })
}

/// All ways to read `a_0_b_1_c` as base, row and rest.
fn row_parts(key: &str) -> impl Iterator<Item = (&str, usize, &str)> {
    key.match_indices('_').filter_map(move |(i, _)| {
        let after = &key[i + 1..];
        let (row, rest) = after.split_once('_')?;
        let row = row
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| row.parse().ok())??;
        (i > 0 && !rest.is_empty()).then_some((&key[..i], row, rest))
    })
}

impl MetaField {
    fn find(
        key: &str,
        posts: &[&RawPost],
        cx: &Context<'_>,
        taken: &mut Taken,
        assets: &mut Assets,
    ) -> Self {
        let values = || posts.iter().filter_map(|p| Some((*p, p.meta(key)?)));
        let shop = SHOP.iter().find(|(k, ..)| *k == key);
        let definition = posts.iter().find_map(|p| cx.definitions.of(p, key));
        let is_acf = posts.iter().any(|p| {
            p.meta(&format!("_{key}"))
                .is_some_and(|v| v.starts_with("field_"))
        });
        let name = match (shop, definition) {
            (Some((_, _, name, _)), _) => (*name).to_owned(),
            (_, Some(d)) if !d.name.is_empty() => d.name.clone(),
            _ => label(key),
        };
        let mut column = Column::default();
        for (_, v) in values() {
            column.observe(v);
        }
        let guess = column.guess();
        let kind = definition.map_or("", |d| d.kind.as_str());
        let all = |test: &dyn Fn(&str) -> bool| values().all(|(_, v)| test(v));
        let is_upload = |v: &str| v.parse().is_ok_and(|id| cx.uploads.contains_key(&id));
        let read = match kind {
            _ if shop.is_some_and(|s| s.3 == FieldKind::Gallery) => Read::Gallery,
            "image" => Read::Upload(FieldKind::Image),
            "file" => Read::Upload(FieldKind::File),
            "gallery" => Read::Gallery,
            "wysiwyg" => Read::Guessed(Guess {
                kind: FieldKind::RichText,
                day_first: false,
            }),
            "textarea" if guess.kind == FieldKind::Text => Read::Guessed(Guess {
                kind: FieldKind::LongText,
                day_first: false,
            }),
            "text" | "password" => Read::Guessed(Guess {
                kind: FieldKind::Text,
                day_first: false,
            }),
            "true_false" => Read::Bool,
            "link" => Read::Link,
            "post_object" | "relationship" | "page_link" => Read::Posts,
            "taxonomy" => Read::Terms,
            "date_picker" => Read::Day,
            "date_time_picker" => Read::Moment,
            "google_map" | "clone" => Read::Data,
            "select" | "radio" | "button_group" | "checkbox" => {
                Read::Choices(definition.map(|d| d.choices.clone()).unwrap_or_default())
            }
            _ if is_acf && posts.iter().any(|p| has_rows(p, key)) => {
                let rows: Vec<RawPost> = values().flat_map(|(p, raw)| rows(p, key, raw)).collect();
                let rows: Vec<&RawPost> = rows.iter().collect();
                let mut taken = Taken::default();
                let fields = MetaFields::find(&rows, cx, &mut taken, MAX_ROW_FIELDS, assets);
                Read::Rows(fields)
            }
            _ if is_acf && all(&is_upload) => Read::Upload(FieldKind::Image),
            _ if is_acf && all(&|v| matches!(v.len(), 8) && acf_day(v).is_some()) => Read::Day,
            _ if all(&|v| {
                let ids = php::list(v);
                !ids.is_empty() && ids.iter().all(|id| is_upload(id))
            }) =>
            {
                Read::Gallery
            }
            _ if all(&php::looks_serialized) => Read::Data,
            _ => Read::Guessed(guess),
        };
        let field_name = shop.map_or(key, |s| s.1);
        let mut spec =
            FieldSpec::new(&field_key(field_name, taken), &name, FieldKind::Text).source(key);
        spec.kind = match &read {
            Read::Guessed(guess) => guess.kind,
            Read::Upload(kind) => *kind,
            Read::Gallery => FieldKind::Gallery,
            Read::Bool => FieldKind::Bool,
            Read::Link => FieldKind::Url,
            Read::Day => FieldKind::Date,
            Read::Moment => FieldKind::DateTime,
            Read::Data => FieldKind::Json,
            Read::Rows(_) => FieldKind::Repeater,
            Read::Posts | Read::Terms | Read::Choices(_) => FieldKind::Text,
        };
        match &read {
            Read::Rows(fields) => spec.fields = fields.specs().collect(),
            Read::Guessed(g) if g.kind == FieldKind::Select => spec.choices = column.choices(),
            Read::Choices(labels) => {
                let used: BTreeSet<String> =
                    values().flat_map(|(_, v)| choices(v, labels)).collect();
                spec.kind = FieldKind::Select;
                spec.multiple = values().any(|(_, v)| choices(v, labels).len() > 1);
                spec.choices = labels.values().cloned().chain(used).collect();
                spec.choices.sort();
                spec.choices.dedup();
            }
            Read::Posts | Read::Terms => {
                let find = |v: &str| match read {
                    Read::Posts => post_refs(v, cx.links),
                    _ => term_refs(v, cx.links),
                };
                let mut targets: BTreeMap<String, usize> = BTreeMap::new();
                let mut several = false;
                for (_, v) in values() {
                    let refs = find(v);
                    several |= refs.len() > 1;
                    for (collection, _) in refs {
                        *targets.entry(collection).or_default() += 1;
                    }
                }
                // A field points into one collection: the one most used.
                spec.target = targets
                    .into_iter()
                    .rev()
                    .max_by_key(|(_, n)| *n)
                    .map(|(c, _)| c);
                spec.kind = match (&spec.target, several) {
                    (None, _) => FieldKind::Json,
                    (_, true) => FieldKind::MultiRef,
                    (_, false) => FieldKind::Ref,
                };
            }
            _ => {}
        }
        Self {
            source: key.to_owned(),
            spec,
            read,
        }
    }

    fn value(
        &self,
        raw: &str,
        post: &RawPost,
        cx: &Context<'_>,
        assets: &mut Assets,
    ) -> Option<FieldValue> {
        let upload = |id: &str, assets: &mut Assets| {
            let upload = cx.uploads.get(&id.trim().parse().ok()?)?;
            assets.media_ref(&upload.url, &upload.alt)
        };
        Some(match &self.read {
            Read::Guessed(guess) => infer::value(raw, *guess, assets)?,
            Read::Upload(_) => FieldValue::Media(match raw.parse::<u64>() {
                Ok(_) => upload(raw, assets)?,
                Err(_) => assets.media_ref(raw, "")?,
            }),
            Read::Gallery => {
                let ids = match php::list(raw) {
                    ids if ids.is_empty() => raw.split(',').map(str::to_owned).collect(),
                    ids => ids,
                };
                let list: Vec<MediaRef> = ids.iter().filter_map(|id| upload(id, assets)).collect();
                (!list.is_empty()).then_some(FieldValue::Gallery(list))?
            }
            Read::Bool => FieldValue::Bool(raw == "1" || infer::boolean(raw) == Some(true)),
            Read::Link => {
                let href = match php::unserialize(raw) {
                    Some(v) => v.get("url")?.as_str()?.to_owned(),
                    None => raw.to_owned(),
                };
                FieldValue::Text(assets.link(&href)?)
            }
            Read::Day => FieldValue::Date(dates::iso_day(acf_day(raw)?)),
            Read::Moment => FieldValue::DateTime(dates::millis(raw)?),
            Read::Choices(labels) => {
                let list = choices(raw, labels);
                match self.spec.multiple {
                    true => FieldValue::Choices(list),
                    false => FieldValue::Text(list.into_iter().next()?),
                }
            }
            Read::Posts | Read::Terms => {
                let refs = match self.read {
                    Read::Posts => post_refs(raw, cx.links),
                    _ => term_refs(raw, cx.links),
                };
                let slugs: Vec<String> = refs
                    .into_iter()
                    .filter(|(c, _)| Some(c) == self.spec.target.as_ref())
                    .map(|(_, slug)| slug)
                    .collect();
                (!slugs.is_empty()).then_some(FieldValue::Refs(slugs))?
            }
            Read::Data => FieldValue::Json(php::unserialize(raw)?),
            Read::Rows(fields) => {
                let rows = rows(post, &self.source, raw);
                let rows = rows.iter().map(|row| fields.values(row, cx, assets));
                FieldValue::Rows(rows.collect())
            }
        })
    }
}

/// `20240131`, or any other way to write a day.
fn acf_day(raw: &str) -> Option<i64> {
    if raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_digit()) {
        return dates::day(
            raw[..4].parse().ok()?,
            raw[4..6].parse().ok()?,
            raw[6..].parse().ok()?,
        );
    }
    dates::millis(raw)
}

fn ids(raw: &str) -> Vec<u64> {
    match raw.parse() {
        Ok(id) => vec![id],
        Err(_) => php::list(raw)
            .iter()
            .filter_map(|v| v.parse().ok())
            .collect(),
    }
}

fn post_refs(raw: &str, links: &Links) -> Vec<(String, String)> {
    ids(raw)
        .iter()
        .filter_map(|id| match links.posts.get(id)? {
            Target::Item { collection, slug } => Some((collection.clone(), slug.clone())),
            Target::Page(_) | Target::Url(_) => None,
        })
        .collect()
}

fn term_refs(raw: &str, links: &Links) -> Vec<(String, String)> {
    ids(raw)
        .iter()
        .filter_map(|id| links.terms.get(id).cloned())
        .collect()
}

fn choices(raw: &str, labels: &BTreeMap<String, String>) -> Vec<String> {
    let values = match php::looks_serialized(raw) {
        true => php::list(raw),
        false => vec![raw.to_owned()],
    };
    values
        .into_iter()
        .map(|v| labels.get(&v).cloned().unwrap_or(v))
        .collect()
}

fn has_rows(post: &RawPost, base: &str) -> bool {
    post.meta(base).is_some() && row_values(post, base).next().is_some()
}

/// Row, name inside the row, and value.
fn row_values<'a>(
    post: &'a RawPost,
    base: &str,
) -> impl Iterator<Item = (usize, &'a str, &'a str)> {
    let prefix = format!("{base}_");
    let from = post.meta.partition_point(|(k, _)| *k < prefix);
    post.meta[from..]
        .iter()
        .map_while(move |(k, v)| k.strip_prefix(&prefix).map(|rest| (rest, v.as_str())))
        .filter_map(|(rest, v)| {
            let (row, sub) = rest.split_once('_')?;
            let is_row = !row.is_empty() && row.bytes().all(|b| b.is_ascii_digit());
            Some((is_row.then(|| row.parse().ok())??, sub, v))
        })
}

/// The rows of a repeating group, each like a post with fields of its own.
/// What repeats in a row again is a list of values there.
fn rows(post: &RawPost, base: &str, raw: &str) -> Vec<RawPost> {
    let layouts = php::list(raw);
    let mut rows: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();
    let mut inner: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();
    for (row, sub, value) in row_values(post, base) {
        if rows.len() >= MAX_ROWS && !rows.contains_key(&row) {
            continue;
        }
        let is_inner = row_parts(sub).any(|(inner, _, _)| {
            let field = post.meta(&format!("_{base}_{row}_{inner}"));
            field.is_some_and(|f| f.starts_with("field_"))
        });
        let own = rows.entry(row).or_insert_with(|| {
            let layout = layouts.get(row).filter(|_| raw.starts_with('a'));
            layout
                .map(|l| ("layout".to_owned(), l.clone()))
                .into_iter()
                .collect()
        });
        if is_inner {
            inner
                .entry(row)
                .or_default()
                .push((sub.to_owned(), value.to_owned()));
            continue;
        }
        if let Some(field) = post.meta(&format!("_{base}_{row}_{sub}")) {
            own.push((format!("_{sub}"), field.to_owned()));
        }
        own.push((sub.to_owned(), value.to_owned()));
    }
    for (row, all) in inner {
        let Some(own) = rows.get_mut(&row) else {
            continue;
        };
        // Its own value only says how many there are.
        for (key, value) in own.iter_mut().filter(|(k, _)| !k.starts_with('_')) {
            let prefix = format!("{key}_");
            let within = all.iter().filter_map(|(sub, v)| {
                let (row, _) = sub.strip_prefix(&prefix)?.split_once('_')?;
                row.parse::<usize>().ok().map(|_| v.trim())
            });
            let words: Vec<&str> = within.collect();
            if !words.is_empty() {
                *value = words.join("\n");
            }
        }
        own.retain(|(k, v)| {
            !(k.starts_with('_')
                && v.starts_with("field_")
                && all
                    .iter()
                    .any(|(sub, _)| sub.starts_with(&format!("{}_", &k[1..]))))
        });
    }
    let row = |mut meta: Vec<(String, String)>| {
        meta.sort();
        RawPost {
            meta,
            ..RawPost::default()
        }
    };
    rows.into_values().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_templates_are_filled_in_or_dropped() {
        let fill = |t: &str| template(t, "My <b>post</b>", "Site");
        for (raw, want) in [
            ("%%title%% %%page%% %%sep%% %%sitename%%", None),
            ("%title% %sep% %sitename%", None),
            ("Buy now %%sep%% %%sitename%%", Some("Buy now - Site")),
            ("#post_title | Best", Some("My post | Best")),
            ("50% off #sale", Some("50% off #sale")),
            ("Plain", Some("Plain")),
            ("%%excerpt%%", None),
            ("  ", None),
        ] {
            assert_eq!(fill(raw).as_deref(), want, "{raw}");
        }
    }

    #[test]
    fn rows_are_split_from_their_key() {
        let parts: Vec<_> = row_parts("a_b_0_c_12_d").collect();
        assert_eq!(parts, [("a_b", 0, "c_12_d"), ("a_b_0_c", 12, "d")]);
        assert_eq!(row_parts("plain_key").count(), 0);
        assert_eq!(row_parts("_0_").count(), 0);
    }

    #[test]
    fn plugin_leftovers_are_not_fields() {
        for (key, value, kept) in [
            ("price", "5", true),
            ("price", " ", false),
            ("_price", "5", true),
            ("_edit_lock", "1", false),
            ("_subtitle", "field_5f", true),
            ("rank_math_title", "x", true),
            ("rank_math_seo_score", "80", false),
            ("total_sales", "3", false),
        ] {
            assert_eq!(is_kept(key, value), kept, "{key}");
        }
    }
}
