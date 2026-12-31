//! Builds the read-only GraphQL schema of one site from its collections.
//!
//! For a collection `blog-posts` (fields `title`, `rank`, and `author`, which
//! refers to `people`):
//!
//! ```graphql
//! type Query {
//!   blogPosts(first: Int = 20, after: String, sort: ItemSort = SLUG_ASC,
//!             orderBy: BlogPostsOrder, filter: BlogPostsFilter): BlogPostsConnection!
//!   blogPostsItem(slug: String!): BlogPostsItem
//!   pages(first: Int = 20, after: String): PageConnection!
//!   page(slug: String!): Page
//! }
//! type BlogPostsConnection { items: [BlogPostsItem!]! nextCursor: String
//!                            hasNextPage: Boolean! totalCount: Int! }
//! type BlogPostsItem { id: ID! slug: String! url: String publishedAt: Float!
//!                      updatedAt: Float! data: BlogPostsData! }
//! type BlogPostsData { title: String rank: Float author: String authorItem: PeopleItem }
//! enum BlogPostsOrder { title_ASC title_DESC rank_ASC rank_DESC }
//! input BlogPostsFilter { title: StringFilter rank: FloatFilter author: IdFilter
//!                         publishedAt: DateFilter updatedAt: DateFilter
//!                         anyOf: [BlogPostsFilter!] whereRelated: BlogPostsRelated }
//! input BlogPostsRelated { author: PeopleFilter }
//! ```
//!
//! What a reference or a file field points at stands next to its id, under a
//! name with a capital letter, which no field key can have.
//!
//! There is no mutation or subscription root. Every resolver reads through
//! `gesso_db::published`, so only published rows are reachable.

use crate::api_rest::{
    check_limit, decode_item_cursor, decode_page_cursor, encode_item_cursor, encode_page_cursor,
    expands, filter_key, find_named, item_json_with, ops_for, page_summary_json, parse_op, sorts,
    typed_filter, way, Busy, Expand, Expanded, Filters, Tongues, Turn, DEFAULT_PAGE_SIZE,
};
use crate::field_indexes::Used;
use async_graphql::dynamic::{
    Enum, EnumItem, Field, FieldFuture, FieldValue, InputObject, InputValue, Object,
    ObjectAccessor, ResolverContext, Scalar, Schema, SchemaError, TypeRef,
};
use async_graphql::{Error, Lookahead, Value as GqlValue};
use gesso_core::content::value::weight;
use gesso_core::content::{self, FieldType, Shape};
use gesso_db::published::{
    self, FilterValue, ItemKey, ItemQuery, ItemSort, MAX_FILTERS, MAX_RELATED,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

/// Per-request data handed to resolvers.
pub(crate) struct GqlCtx {
    pub pool: sqlx::SqlitePool,
    pub site_id: String,
    /// Public address of the site, empty while it has none.
    pub base: String,
    pub tongues: Tongues,
    pub used: Used,
    /// Held around every query: async-graphql resolves aliases concurrently,
    /// and this keeps one request on one pool connection at a time.
    pub db: tokio::sync::Mutex<()>,
    /// The place of this request among those that read at once.
    pub turn: Turn,
    /// Bytes of content this request has read.
    pub read: AtomicUsize,
    /// How many filters look at other collections, in all of its lists.
    pub related: AtomicUsize,
}

/// Most bytes of content one request may read, over all its lists and pages.
const MAX_CONTENT_BYTES: usize = 8 << 20;

impl GqlCtx {
    fn spend(&self, bytes: usize) -> Result<(), Error> {
        let read = self.read.fetch_add(bytes, Relaxed) + bytes;
        match read > MAX_CONTENT_BYTES {
            true => Err(Error::new(
                "the answer is too large, ask for fewer items at once",
            )),
            false => Ok(()),
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Str,
    Num,
    Bool,
    Json,
    Object,
    ObjectList,
}

/// What a request was refused for, in the words REST uses.
fn refused(e: crate::http::ApiError) -> Error {
    Error::new(e.message())
}

fn internal(e: gesso_db::DbError) -> Error {
    tracing::error!(error = %e, "graphql database error");
    Error::new("internal error")
}

fn each(all: &[Value]) -> FieldValue<'_> {
    FieldValue::list(all.iter().map(|one| FieldValue::borrowed_any(one)))
}

/// Field that reads `key` from a JSON parent value.
fn pick(name: &str, ty: TypeRef, key: &str, shape: Kind) -> Field {
    let key = key.to_owned();
    Field::new(name, ty, move |ctx: ResolverContext| {
        let key = key.clone();
        FieldFuture::new(async move {
            // Only what is written into the answer is copied, not what leads to it.
            let parent = ctx.parent_value.try_downcast_ref::<Value>()?;
            let v = parent.get(&key).unwrap_or(&Value::Null);
            let copy = |v: &Value| GqlValue::from_json(v.clone()).map(FieldValue::value);
            Ok(match (shape, v) {
                (Kind::Str, Value::String(_))
                | (Kind::Num, Value::Number(_))
                | (Kind::Bool, Value::Bool(_)) => Some(copy(v)?),
                (Kind::Json, v) if !v.is_null() => Some(copy(v)?),
                (Kind::Object, Value::Object(_)) => Some(FieldValue::borrowed_any(v)),
                (Kind::ObjectList, Value::Array(all)) => Some(each(all)),
                _ => None,
            })
        })
    })
}

/// What `field` points at, next to its ids in the same JSON object: the list or
/// item above it has read everything the query asks for in one go. An item that
/// was reached this way has nothing next to its own references.
fn reached(field: &content::Field, ty: TypeRef) -> Field {
    let key = reached_key(field);
    Field::new(key.clone(), ty, move |ctx: ResolverContext| {
        let key = key.clone();
        FieldFuture::new(async move {
            let parent = ctx.parent_value.try_downcast_ref::<Value>()?;
            Ok(match parent.get(&key) {
                None => return Err(Error::new("references are followed one step only")),
                Some(Value::Array(all)) => Some(each(all)),
                Some(one @ Value::Object(_)) => Some(FieldValue::borrowed_any(one)),
                Some(_) => None,
            })
        })
    })
}

/// `authorItem`, `tagsItems`, `coverFile`, `photosFiles`.
fn reached_key(field: &content::Field) -> String {
    let end = match field.field_type {
        FieldType::Reference => "Item",
        FieldType::MultiRef => "Items",
        FieldType::Gallery => "Files",
        _ => FILE,
    };
    format!("{}{end}", field.key)
}

const FILE: &str = "File";

/// The fields under `data` that lead to other items and files.
fn wanted<'a>(shape: &'a Shape, schema: &[Shape], data: &Lookahead<'_>) -> Vec<Expand<'a>> {
    let mut out = Vec::new();
    for field in shape.fields.iter().filter(|f| expands(f)) {
        let asked = data.field(&reached_key(field));
        if !asked.exists() {
            continue;
        }
        let to = schema
            .iter()
            .find(|s| Some(s.collection.slug.as_str()) == field.refers_to());
        let inner = to.into_iter().flat_map(|s| &s.fields);
        let inner = inner.filter(|f| expands(f) && !f.field_type.refers());
        let inner = inner.filter(|f| asked.field("data").field(&reached_key(f)).exists());
        out.push(Expand {
            field,
            inner: inner.map(|f| f.key.clone()).collect(),
        });
    }
    out
}

fn camel(slug: &str) -> String {
    let mut out = String::with_capacity(slug.len());
    let mut upper = false;
    for c in slug.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.push(c.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'c');
    }
    out
}

fn pascal(camel: &str) -> String {
    let mut c = camel.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

const SHARED_TYPES: &[&str] = &[
    "Query",
    "JSON",
    "ItemSort",
    "Page",
    "PageSummary",
    "PageConnection",
    "StringFilter",
    "FloatFilter",
    "DateFilter",
    "BooleanFilter",
    "IdFilter",
    "EmptyCheck",
    "MediaFile",
    "MediaSize",
    "String",
    "Int",
    "Float",
    "Boolean",
    "ID",
];

fn filter_type(field: &content::Field) -> Option<&'static str> {
    if ops_for(field).is_empty() {
        return None;
    }
    Some(match field.field_type {
        FieldType::Number => "FloatFilter",
        FieldType::Date | FieldType::DateTime => "DateFilter",
        FieldType::Bool => "BooleanFilter",
        FieldType::Reference | FieldType::MultiRef => "IdFilter",
        FieldType::Image | FieldType::Gallery | FieldType::File | FieldType::Repeater => {
            "EmptyCheck"
        }
        _ => "StringFilter",
    })
}

fn output_type(field: &content::Field) -> (&'static str, Kind) {
    match field.field_type {
        FieldType::Number => (TypeRef::FLOAT, Kind::Num),
        FieldType::Bool => (TypeRef::BOOLEAN, Kind::Bool),
        FieldType::Gallery | FieldType::MultiRef | FieldType::Repeater | FieldType::Json => {
            ("JSON", Kind::Json)
        }
        FieldType::Select if field.options.multiple => ("JSON", Kind::Json),
        _ => (TypeRef::STRING, Kind::Str),
    }
}

fn filter_input(name: &str, ty: &str, ops: &[&str]) -> InputObject {
    let ops = ops.iter().map(|op| (*op, ty));
    let filled = ["empty", "not_empty"].map(|op| (op, TypeRef::BOOLEAN));
    ops.chain(filled)
        .fold(InputObject::new(name), |o, (op, ty)| {
            o.field(InputValue::new(op, TypeRef::named(ty)))
        })
}

/// Fields of the same shape in one go: name, type and how it is read.
fn plain_object(name: &str, fields: &[(&str, TypeRef, Kind)]) -> Object {
    fields
        .iter()
        .fold(Object::new(name), |o, (name, ty, kind)| {
            o.field(pick(name, ty.clone(), name, *kind))
        })
}

/// Build the schema for `collections` (one site).
/// With `several` languages, whatever has an address says its own, and lists can
/// be of one.
pub(crate) fn build(
    collections: &[Shape],
    several: bool,
    introspection: bool,
) -> Result<Schema, SchemaError> {
    let cmp = ["eq", "ne", "lt", "lte", "gt", "gte"];
    let text = || TypeRef::named_nn(TypeRef::STRING);
    let number = || TypeRef::named_nn(TypeRef::FLOAT);
    let mut builder = Schema::build("Query", None, None)
        .register(Scalar::new("JSON"))
        .register(
            Enum::new("ItemSort")
                .item(EnumItem::new("SLUG_ASC"))
                .item(EnumItem::new("SLUG_DESC"))
                .item(EnumItem::new("UPDATED_ASC"))
                .item(EnumItem::new("UPDATED_DESC"))
                .item(EnumItem::new("PUBLISHED_ASC"))
                .item(EnumItem::new("PUBLISHED_DESC"))
                .item(EnumItem::new("POSITION_ASC"))
                .item(EnumItem::new("POSITION_DESC")),
        )
        .register(filter_input(
            "StringFilter",
            TypeRef::STRING,
            &["eq", "ne", "contains"],
        ))
        .register(filter_input("FloatFilter", TypeRef::FLOAT, &cmp))
        .register(filter_input("DateFilter", TypeRef::STRING, &cmp))
        .register(filter_input(
            "BooleanFilter",
            TypeRef::BOOLEAN,
            &["eq", "ne"],
        ))
        .register(filter_input("IdFilter", TypeRef::ID, &["eq", "ne"]))
        .register(filter_input("EmptyCheck", TypeRef::BOOLEAN, &[]))
        .register(spoken(
            several,
            false,
            plain_object(
                "PageSummary",
                &[
                    ("slug", text(), Kind::Str),
                    ("url", text(), Kind::Str),
                    ("title", text(), Kind::Str),
                    ("publishedAt", number(), Kind::Num),
                ],
            ),
        ))
        .register(spoken(
            several,
            false,
            plain_object(
                "Page",
                &[
                    ("slug", text(), Kind::Str),
                    ("url", text(), Kind::Str),
                    ("title", text(), Kind::Str),
                    ("publishedAt", number(), Kind::Num),
                    ("seo", TypeRef::named_nn("JSON"), Kind::Json),
                    ("tree", TypeRef::named_nn("JSON"), Kind::Json),
                ],
            ),
        ))
        .register(plain_object(
            "MediaFile",
            &[
                ("id", TypeRef::named_nn(TypeRef::ID), Kind::Str),
                ("url", text(), Kind::Str),
                ("type", text(), Kind::Str),
                ("name", TypeRef::named(TypeRef::STRING), Kind::Str),
                ("bytes", TypeRef::named(TypeRef::FLOAT), Kind::Num),
                ("alt", TypeRef::named(TypeRef::STRING), Kind::Str),
                ("width", TypeRef::named(TypeRef::INT), Kind::Num),
                ("height", TypeRef::named(TypeRef::INT), Kind::Num),
                (
                    "sizes",
                    TypeRef::named_nn_list("MediaSize"),
                    Kind::ObjectList,
                ),
            ],
        ))
        .register(plain_object(
            "MediaSize",
            &[
                ("url", text(), Kind::Str),
                ("width", TypeRef::named_nn(TypeRef::INT), Kind::Num),
                ("height", TypeRef::named_nn(TypeRef::INT), Kind::Num),
            ],
        ))
        .register(connection("PageConnection", "PageSummary"));
    if several {
        builder = builder.register(plain_object(
            "Translation",
            &[
                ("language", text(), Kind::Str),
                ("slug", text(), Kind::Str),
                ("url", TypeRef::named(TypeRef::STRING), Kind::Str),
            ],
        ));
    }
    let of_one = |list: Field| match several {
        true => list.argument(InputValue::new("language", TypeRef::named(TypeRef::STRING))),
        false => list,
    };

    let mut query = Object::new("Query")
        .field(of_one(pages_field()))
        .field(page_field());
    let mut taken: HashSet<String> = SHARED_TYPES.iter().map(|s| (*s).to_owned()).collect();
    let mut roots: HashSet<String> = ["pages", "page"].iter().map(|s| (*s).to_owned()).collect();

    // Which collections have types is settled first: any may refer to any.
    let mut named: Vec<(&Shape, String)> = Vec::new();
    for c in collections {
        let list = camel(&c.collection.slug);
        let one = format!("{list}Item");
        let p = pascal(&list);
        let names =
            ["Item", "Data", "Connection", "Filter", "Order", "Related"].map(|t| format!("{p}{t}"));
        if roots.contains(&list) || roots.contains(&one) || names.iter().any(|n| taken.contains(n))
        {
            tracing::warn!(collection = %c.collection.slug, "graphql name clash; collection skipped");
            continue;
        }
        roots.extend([list.clone(), one]);
        taken.extend(names);
        named.push((c, list));
    }
    let all: Arc<[Shape]> = named.iter().map(|(c, _)| (*c).clone()).collect();
    let item_type = |slug: Option<&str>| {
        let found = named
            .iter()
            .find(|(c, _)| Some(c.collection.slug.as_str()) == slug);
        found.map(|(_, list)| format!("{}Item", pascal(list)))
    };

    for (at, (c, list)) in named.iter().enumerate() {
        let p = pascal(list);
        let [item_t, data_t, conn_t, filter_t, order_t, related_t] =
            ["Item", "Data", "Connection", "Filter", "Order", "Related"].map(|t| format!("{p}{t}"));

        let mut item = plain_object(
            &item_t,
            &[
                ("id", TypeRef::named_nn(TypeRef::ID), Kind::Str),
                ("slug", text(), Kind::Str),
                ("url", TypeRef::named(TypeRef::STRING), Kind::Str),
                ("publishedAt", number(), Kind::Num),
                ("updatedAt", number(), Kind::Num),
            ],
        );
        item = spoken(several, true, item);
        if !c.fields.is_empty() {
            let mut data = Object::new(&data_t);
            for f in &c.fields {
                let (ty, shape) = output_type(f);
                data = data.field(pick(&f.key, TypeRef::named(ty), &f.key, shape));
                let to = match f.field_type.refers() {
                    true => item_type(f.refers_to()),
                    false => expands(f).then(|| "MediaFile".to_owned()),
                };
                let several = matches!(f.field_type, FieldType::MultiRef | FieldType::Gallery);
                if let Some(to) = to {
                    data = data.field(reached(
                        f,
                        match several {
                            true => TypeRef::named_nn_list_nn(to),
                            false => TypeRef::named(to),
                        },
                    ));
                }
            }
            builder = builder.register(data);
            item = item.field(pick(
                "data",
                TypeRef::named_nn(&data_t),
                "data",
                Kind::Object,
            ));
        }
        builder = builder
            .register(item)
            .register(connection(&conn_t, &item_t));

        let own = c.fields.iter();
        let input = own
            .filter_map(|f| filter_type(f).map(|t| (f.key.as_str(), t)))
            .chain([("publishedAt", "DateFilter"), ("updatedAt", "DateFilter")])
            .fold(InputObject::new(&filter_t), |o, (key, ty)| {
                o.field(InputValue::new(key, TypeRef::named(ty)))
            });
        // The keys of fields have no capitals, so none is called like these two.
        let mut input = input.field(InputValue::new("anyOf", TypeRef::named_nn_list(&filter_t)));
        let mut related = InputObject::new(&related_t);
        let mut ways = false;
        for f in &c.fields {
            let to = named
                .iter()
                .find(|(c, _)| Some(c.collection.slug.as_str()) == f.refers_to());
            if let Some((_, list)) = to {
                let filter = TypeRef::named(format!("{}Filter", pascal(list)));
                related = related.field(InputValue::new(f.key.as_str(), filter));
                ways = true;
            }
        }
        if ways {
            input = input.field(InputValue::new("whereRelated", TypeRef::named(&related_t)));
            builder = builder.register(related);
        }
        builder = builder.register(input);
        let coll = Coll {
            all: all.clone(),
            at,
        };
        let mut list_field = list_items_field(list, &conn_t, coll.clone())
            .argument(InputValue::new("filter", TypeRef::named(&filter_t)));
        if c.fields.iter().any(sorts) {
            let order = c.fields.iter().filter(|f| sorts(f));
            let order = order.fold(Enum::new(&order_t), |o, f| {
                o.item(EnumItem::new(format!("{}_ASC", f.key)))
                    .item(EnumItem::new(format!("{}_DESC", f.key)))
            });
            builder = builder.register(order);
            list_field = list_field.argument(InputValue::new("orderBy", TypeRef::named(&order_t)));
        }
        query = query.field(of_one(list_field)).field(item_field(
            &format!("{list}Item"),
            &item_t,
            coll,
        ));
    }

    let mut builder = builder
        .register(query)
        .limit_depth(super::limits::max_depth(introspection))
        .limit_complexity(super::limits::MAX_SELECTIONS)
        .limit_recursive_depth(32)
        .limit_directives(super::limits::MAX_DIRECTIVES)
        .disable_suggestions();
    if !introspection {
        builder = builder.disable_introspection();
    }
    builder.finish()
}

fn connection(name: &str, item: &str) -> Object {
    Object::new(name)
        .field(pick(
            "items",
            TypeRef::named_nn_list_nn(item),
            "items",
            Kind::ObjectList,
        ))
        .field(pick(
            "nextCursor",
            TypeRef::named(TypeRef::STRING),
            "nextCursor",
            Kind::Str,
        ))
        .field(pick(
            "hasNextPage",
            TypeRef::named_nn(TypeRef::BOOLEAN),
            "hasNextPage",
            Kind::Bool,
        ))
        .field(pick(
            "totalCount",
            TypeRef::named_nn(TypeRef::INT),
            "totalCount",
            Kind::Num,
        ))
}

/// What an item or a page says about its language on a site with `several`.
fn spoken(several: bool, item: bool, of: Object) -> Object {
    if !several {
        return of;
    }
    let language = Field::new(
        "language",
        TypeRef::named_nn(TypeRef::STRING),
        move |ctx: ResolverContext| {
            FieldFuture::new(async move {
                let tongues = &ctx.data::<GqlCtx>()?.tongues;
                let parent = ctx.parent_value.try_downcast_ref::<Value>()?;
                let slug = parent["slug"].as_str().unwrap_or_default();
                Ok(Some(GqlValue::from(match item {
                    true => tongues.of_item(slug),
                    false => tongues.of_page(slug),
                })))
            })
        },
    );
    of.field(language).field(Field::new(
        "translations",
        TypeRef::named_nn_list_nn("Translation"),
        |ctx: ResolverContext| {
            FieldFuture::new(async move {
                let parent = ctx.parent_value.try_downcast_ref::<Value>()?;
                let all = parent.get("translations").and_then(Value::as_array);
                let all = all.ok_or_else(|| Error::new("references are followed one step only"))?;
                Ok(Some(each(all)))
            })
        },
    ))
}

/// The folder of the `language` that was asked for.
fn folder_arg(ctx: &ResolverContext<'_>, g: &GqlCtx) -> Result<Option<String>, Error> {
    let asked = ctx.args.get("language").filter(|v| !v.is_null());
    let asked = asked.map(|v| v.string()).transpose()?;
    g.tongues.folder(asked).map_err(Error::new)
}

/// Whether a connection was asked how many there are, which takes a query.
fn counts(ctx: &ResolverContext<'_>) -> bool {
    ctx.look_ahead().field("totalCount").exists()
}

/// A collection among all that the schema has.
#[derive(Clone)]
struct Coll {
    all: Arc<[Shape]>,
    at: usize,
}

impl Coll {
    fn shape(&self) -> &Shape {
        &self.all[self.at]
    }

    /// Items as JSON, with everything the query wants under their `data`.
    async fn items(
        &self,
        g: &GqlCtx,
        items: &[published::PublishedItem],
        data: &Lookahead<'_>,
    ) -> Result<Vec<Value>, Error> {
        let shape = self.shape();
        let expand = wanted(shape, &self.all, data);
        let load = Expanded::load(&g.pool, &self.all, &g.base, &expand, items, FILE);
        let mut expanded = load.await.map_err(refused)?;
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let asked = |f: &content::Field| data.field(&f.key).exists();
            let mut json = item_json_with(item, shape, &g.base, asked);
            for Expand { field, .. } in &expand {
                json["data"][reached_key(field)] = expanded.of(field, item).map_err(refused)?;
            }
            // What nobody asked for was read all the same.
            let others = shape.fields.iter().filter(|f| !asked(f));
            let others = others.filter_map(|f| item.data.get(&f.key));
            g.spend(weight(&json) + others.map(weight).sum::<usize>())?;
            out.push(json);
        }
        Ok(out)
    }
}

fn first_arg(ctx: &ResolverContext<'_>) -> Result<i64, Error> {
    let n = match ctx.args.get("first") {
        Some(v) if !v.is_null() => v.i64()?,
        _ => DEFAULT_PAGE_SIZE,
    };
    check_limit(n).map_err(Error::new)
}

fn after_arg<'a>(ctx: &'a ResolverContext<'_>) -> Result<Option<&'a str>, Error> {
    match ctx.args.get("after") {
        Some(v) if !v.is_null() => Ok(Some(v.string()?)),
        _ => Ok(None),
    }
}

/// `sort`, or `orderBy` for one of the fields, which goes first.
fn sort_arg<'a>(ctx: &ResolverContext<'_>, shape: &'a Shape) -> Result<ItemSort<'a>, Error> {
    let given = |name: &str| ctx.args.get(name).filter(|v| !v.is_null());
    if let Some(by) = given("orderBy") {
        let by = by.enum_name()?;
        let (key, desc) = match by.strip_suffix("_DESC") {
            Some(key) => (key, true),
            None => (by.strip_suffix("_ASC").unwrap_or(by), false),
        };
        let field = shape.fields.iter().find(|f| f.key == key);
        let key = field.map(ItemKey::Field);
        let key = key.ok_or_else(|| Error::new("unknown field to order by"))?;
        return Ok(ItemSort { key, desc });
    }
    let Some(sort) = given("sort") else {
        return Ok(ItemSort::default());
    };
    let (key, dir) = sort.enum_name()?.split_once('_').unwrap_or_default();
    let key = match key {
        "UPDATED" => ItemKey::UpdatedAt,
        "PUBLISHED" => ItemKey::PublishedAt,
        "POSITION" => ItemKey::Position,
        _ => ItemKey::Slug,
    };
    Ok(ItemSort {
        key,
        desc: dir == "DESC",
    })
}

fn filter_args<'a>(
    ctx: &ResolverContext<'_>,
    shape: &'a Shape,
    schema: &'a [Shape],
) -> Result<Filters<'a>, Error> {
    let mut filters = Filters::default();
    let Some(given) = ctx.args.get("filter").filter(|v| !v.is_null()) else {
        return Ok(filters);
    };
    let given = given.object()?;
    filters.all = group(&given, shape, schema)?;
    if let Some(any) = given.get("anyOf").filter(|v| !v.is_null()) {
        for one in any.list()?.iter() {
            let one = one.object()?;
            if one.get("anyOf").is_some_and(|v| !v.is_null()) {
                return Err(Error::new("anyOf cannot be inside anyOf"));
            }
            if filters.any.len() >= MAX_FILTERS {
                return Err(Error::new("too many filters"));
            }
            filters.any.push(group(&one, shape, schema)?);
        }
        if filters.any.is_empty() {
            return Err(Error::new("anyOf needs a filter"));
        }
    }
    filters.check().map_err(Error::new)?;
    Ok(filters)
}

/// Filters that hold together: those of the item, and those of what it refers
/// to.
fn group<'a>(
    given: &ObjectAccessor<'_>,
    shape: &'a Shape,
    schema: &'a [Shape],
) -> Result<Vec<published::ItemFilter<'a>>, Error> {
    let mut filters = Vec::new();
    own_filters(given, &shape.fields, None, &mut filters)?;
    let Some(related) = given.get("whereRelated").filter(|v| !v.is_null()) else {
        return Ok(filters);
    };
    for (key, of) in related.object()?.iter() {
        if of.is_null() {
            continue;
        }
        let of = of.object()?;
        let deeper = |name| of.get(name).is_some_and(|v| !v.is_null());
        if deeper("anyOf") || deeper("whereRelated") {
            return Err(Error::new("whereRelated goes one step, to plain filters"));
        }
        let to = way(key.as_str(), &shape.fields, schema);
        let (through, fields) = to.ok_or_else(|| Error::new("unknown filter field"))?;
        own_filters(&of, fields, Some(through), &mut filters)?;
    }
    Ok(filters)
}

fn own_filters<'a>(
    given: &ObjectAccessor<'_>,
    fields: &'a [content::Field],
    through: Option<published::Through<'a>>,
    filters: &mut Vec<published::ItemFilter<'a>>,
) -> Result<(), Error> {
    for (key, ops) in given.iter() {
        if ops.is_null() || matches!(key.as_str(), "anyOf" | "whereRelated") {
            continue;
        }
        let key = filter_key(key.as_str(), fields).map_err(refused)?;
        for (op, v) in ops.object()?.iter() {
            if v.is_null() {
                continue;
            }
            let op = parse_op(op.as_str()).ok_or_else(|| Error::new("unknown filter operator"))?;
            let value = match key {
                _ if !op.takes_value() => FilterValue::Bool(v.boolean()?),
                ItemKey::Field(f) if f.field_type == FieldType::Number => {
                    FilterValue::Number(v.f64()?)
                }
                ItemKey::Field(f) if f.field_type == FieldType::Bool => {
                    FilterValue::Bool(v.boolean()?)
                }
                _ => FilterValue::Text(v.string()?.to_owned()),
            };
            if filters.len() >= MAX_FILTERS {
                return Err(Error::new("too many filters"));
            }
            let mut filter = typed_filter(key, op, value).map_err(Error::new)?;
            filter.through = through;
            filters.push(filter);
        }
    }
    Ok(())
}

fn list_items_field(name: &str, conn: &str, coll: Coll) -> Field {
    Field::new(
        name,
        TypeRef::named_nn(conn),
        move |ctx: ResolverContext| {
            let coll = coll.clone();
            FieldFuture::new(async move {
                let g = ctx.data::<GqlCtx>()?;
                let shape = coll.shape();
                let first = first_arg(&ctx)?;
                let sort = sort_arg(&ctx, shape)?;
                let after = after_arg(&ctx)?
                    .map(|c| decode_item_cursor(c, sort))
                    .transpose()
                    .map_err(Error::new)?;
                let mut filters = filter_args(&ctx, shape, &coll.all)?;
                let related = filters.related();
                if g.related.fetch_add(related, Relaxed) + related > MAX_RELATED {
                    return Err(Error::new(
                        "too many filters on fields of related items in one request",
                    ));
                }
                let folder = folder_arg(&ctx, g)?;
                let data = ctx.look_ahead().field("items").field("data");
                let id = &shape.collection.id;
                let _db = g.db.lock().await;
                find_named(&g.pool, &coll.all, &mut filters)
                    .await
                    .map_err(internal)?;
                let query = ItemQuery {
                    filters: filters.all,
                    any: filters.any,
                    sort,
                    after,
                    folder: folder.as_deref(),
                    limit: first,
                    count: counts(&ctx),
                };
                if query.looks_at_all() {
                    g.turn.long().await.map_err(|Busy| Error::new("busy"))?;
                }
                let found = published::list_items(&g.pool, id, &query)
                    .await
                    .map_err(internal)?;
                g.used.note(&g.pool, &query);
                let rows = found.items;
                let last = rows.last().filter(|_| found.more);
                let next = last.map(|last| encode_item_cursor(sort, last));
                let mut items = coll.items(g, &rows, &data).await?;
                if ctx
                    .look_ahead()
                    .field("items")
                    .field("translations")
                    .exists()
                {
                    let all = g.tongues.items(&g.pool, &g.base, &mut items);
                    all.await.map_err(internal)?;
                }
                let mut out = json!({
                    "items": null,
                    "nextCursor": next,
                    "hasNextPage": found.more,
                    "totalCount": found.total,
                });
                // `json!` would copy all of them.
                out["items"] = Value::Array(items);
                Ok(Some(FieldValue::owned_any(out)))
            })
        },
    )
    .argument(
        InputValue::new("first", TypeRef::named(TypeRef::INT)).default_value(DEFAULT_PAGE_SIZE),
    )
    .argument(InputValue::new("after", TypeRef::named(TypeRef::STRING)))
    .argument(
        InputValue::new("sort", TypeRef::named("ItemSort"))
            .default_value(GqlValue::Enum(async_graphql::Name::new("SLUG_ASC"))),
    )
}

fn item_field(name: &str, item_t: &str, coll: Coll) -> Field {
    Field::new(name, TypeRef::named(item_t), move |ctx: ResolverContext| {
        let coll = coll.clone();
        FieldFuture::new(async move {
            let g = ctx.data::<GqlCtx>()?;
            let slug = ctx.args.try_get("slug")?.string()?;
            if gesso_core::languages::validate_item_slug(slug).is_err() {
                return Ok(None);
            }
            let _db = g.db.lock().await;
            let found = published::item_by_slug(&g.pool, &coll.shape().collection.id, slug)
                .await
                .map_err(internal)?;
            let found: Vec<_> = found.into_iter().collect();
            let data = ctx.look_ahead().field("data");
            let mut json = coll.items(g, &found, &data).await?;
            if ctx.look_ahead().field("translations").exists() {
                let all = g.tongues.items(&g.pool, &g.base, &mut json);
                all.await.map_err(internal)?;
            }
            Ok(json.pop().map(FieldValue::owned_any))
        })
    })
    .argument(InputValue::new("slug", TypeRef::named_nn(TypeRef::STRING)))
}

fn pages_field() -> Field {
    Field::new(
        "pages",
        TypeRef::named_nn("PageConnection"),
        |ctx: ResolverContext| {
            FieldFuture::new(async move {
                let g = ctx.data::<GqlCtx>()?;
                let first = first_arg(&ctx)?;
                let after = after_arg(&ctx)?
                    .map(decode_page_cursor)
                    .transpose()
                    .map_err(Error::new)?;
                let folder = folder_arg(&ctx, g)?;
                let only = folder.as_deref().map(|folder| g.tongues.pages_in(folder));
                let _db = g.db.lock().await;
                let total = match (counts(&ctx), only) {
                    (true, None) => Some(published::count_pages(&g.pool, &g.site_id).await),
                    (true, Some(only)) => {
                        Some(published::count_pages_in(&g.pool, &g.site_id, only).await)
                    }
                    (false, _) => None,
                };
                let total = total.transpose().map_err(internal)?;
                let (site, after) = (&*g.site_id, after.as_deref());
                let rows = match only {
                    None => published::list_page_summaries(&g.pool, site, after, first + 1).await,
                    Some(only) => {
                        published::list_page_summaries_in(&g.pool, site, only, after, first + 1)
                            .await
                    }
                };
                let rows = rows.map_err(internal)?;
                let limit = usize::try_from(first).unwrap_or(0);
                let more = rows.len() > limit;
                let next = more.then(|| encode_page_cursor(&rows[limit - 1].slug));
                let mut items: Vec<Value> = rows
                    .iter()
                    .take(limit)
                    .map(|p| page_summary_json(p, &g.base))
                    .collect();
                if ctx
                    .look_ahead()
                    .field("items")
                    .field("translations")
                    .exists()
                {
                    let all = g.tongues.pages(&g.pool, &g.base, &mut items);
                    all.await.map_err(internal)?;
                }
                let mut out = json!({
                    "items": null,
                    "nextCursor": next,
                    "hasNextPage": more,
                    "totalCount": total,
                });
                out["items"] = Value::Array(items);
                Ok(Some(FieldValue::owned_any(out)))
            })
        },
    )
    .argument(
        InputValue::new("first", TypeRef::named(TypeRef::INT)).default_value(DEFAULT_PAGE_SIZE),
    )
    .argument(InputValue::new("after", TypeRef::named(TypeRef::STRING)))
}

fn page_field() -> Field {
    Field::new("page", TypeRef::named("Page"), |ctx: ResolverContext| {
        FieldFuture::new(async move {
            let g = ctx.data::<GqlCtx>()?;
            let slug = ctx.args.try_get("slug")?.string()?;
            if content::validate_path(slug, true).is_err() {
                return Ok(None);
            }
            let _db = g.db.lock().await;
            let mut page = None;
            if slug == "index" || slug.is_empty() {
                page = published::page_by_slug(&g.pool, &g.site_id, "")
                    .await
                    .map_err(internal)?;
            }
            if page.is_none() && !slug.is_empty() {
                page = published::page_by_slug(&g.pool, &g.site_id, slug)
                    .await
                    .map_err(internal)?;
            }
            let page = page.map(|p| crate::api_rest::page_json(p, &g.base));
            let mut page: Vec<Value> = page.into_iter().collect();
            if ctx.look_ahead().field("translations").exists() {
                let all = g.tongues.pages(&g.pool, &g.base, &mut page);
                all.await.map_err(internal)?;
            }
            let page = page.pop();
            if let Some(page) = &page {
                g.spend(weight(page))?;
            }
            Ok(page.map(FieldValue::owned_any))
        })
    })
    .argument(InputValue::new("slug", TypeRef::named_nn(TypeRef::STRING)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_graphql_safe() {
        assert_eq!(camel("blog-posts"), "blogPosts");
        assert_eq!(camel("2024-news"), "c2024News");
        assert_eq!(pascal("blogPosts"), "BlogPosts");
    }
}
