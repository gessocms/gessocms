//! Builds the read-only GraphQL schema of one site from its collections.
//!
//! For a collection `blog-posts` (fields `title`, `rank`):
//!
//! ```graphql
//! type Query {
//!   blogPosts(first: Int = 20, after: String, sort: ItemSort = SLUG_ASC,
//!             filter: BlogPostsFilter): BlogPostsConnection!
//!   blogPostsItem(slug: String!): BlogPostsItem
//!   pages(first: Int = 20, after: String): PageConnection!
//!   page(slug: String!): Page
//! }
//! type BlogPostsItem { id: ID! slug: String! updatedAt: Float! data: BlogPostsData! }
//! type BlogPostsData { title: String rank: Float }
//! input BlogPostsFilter { title: StringFilter rank: FloatFilter }
//! ```
//!
//! There is no mutation or subscription root. Every resolver reads through
//! `gesso_db::published`, so only published rows are reachable.

use crate::api_rest::{
    check_limit, decode_item_cursor, decode_page_cursor, encode_item_cursor, encode_page_cursor,
    item_json, ops_for, parse_op, typed_filter, DEFAULT_PAGE_SIZE,
};
use async_graphql::dynamic::{
    Enum, EnumItem, Field, FieldFuture, FieldValue, InputObject, InputValue, Object,
    ResolverContext, Scalar, Schema, SchemaError, TypeRef,
};
use async_graphql::{Error, Value as GqlValue};
use gesso_core::content::{self, FieldType, Shape};
use gesso_db::published::{self, FilterValue, ItemQuery, ItemSort, MAX_FILTERS};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// Per-request data handed to resolvers.
pub(crate) struct GqlCtx {
    pub pool: sqlx::SqlitePool,
    pub site_id: String,
    /// Held around every query: async-graphql resolves aliases concurrently,
    /// and this keeps one request on one pool connection at a time.
    pub db: tokio::sync::Mutex<()>,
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

fn internal(e: gesso_db::DbError) -> Error {
    tracing::error!(error = %e, "graphql database error");
    Error::new("internal error")
}

/// Field that reads `key` from a JSON parent value.
fn pick(name: &str, ty: TypeRef, key: &str, shape: Kind) -> Field {
    let key = key.to_owned();
    Field::new(name, ty, move |ctx: ResolverContext| {
        let key = key.clone();
        FieldFuture::new(async move {
            let parent = ctx.parent_value.try_downcast_ref::<Value>()?;
            let v = parent.get(&key).cloned().unwrap_or(Value::Null);
            Ok(match (shape, v) {
                (Kind::Str, v @ Value::String(_))
                | (Kind::Num, v @ Value::Number(_))
                | (Kind::Bool, v @ Value::Bool(_)) => {
                    Some(FieldValue::value(GqlValue::from_json(v)?))
                }
                (Kind::Json, v) if !v.is_null() => Some(FieldValue::value(GqlValue::from_json(v)?)),
                (Kind::Object, v @ Value::Object(_)) => Some(FieldValue::owned_any(v)),
                (Kind::ObjectList, Value::Array(a)) => {
                    Some(FieldValue::list(a.into_iter().map(FieldValue::owned_any)))
                }
                _ => None,
            })
        })
    })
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
        FieldType::Reference => "IdFilter",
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
    ops.iter().fold(InputObject::new(name), |o, op| {
        o.field(InputValue::new(*op, TypeRef::named(ty)))
    })
}

/// Build the schema for `collections` (one site).
pub(crate) fn build(collections: &[Shape], introspection: bool) -> Result<Schema, SchemaError> {
    let cmp = ["eq", "ne", "lt", "lte", "gt", "gte"];
    let mut builder = Schema::build("Query", None, None)
        .register(Scalar::new("JSON"))
        .register(
            Enum::new("ItemSort")
                .item(EnumItem::new("SLUG_ASC"))
                .item(EnumItem::new("SLUG_DESC"))
                .item(EnumItem::new("UPDATED_ASC"))
                .item(EnumItem::new("UPDATED_DESC")),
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
        .register(
            Object::new("PageSummary")
                .field(pick(
                    "slug",
                    TypeRef::named_nn(TypeRef::STRING),
                    "slug",
                    Kind::Str,
                ))
                .field(pick(
                    "title",
                    TypeRef::named_nn(TypeRef::STRING),
                    "title",
                    Kind::Str,
                ))
                .field(pick(
                    "publishedAt",
                    TypeRef::named_nn(TypeRef::FLOAT),
                    "publishedAt",
                    Kind::Num,
                )),
        )
        .register(
            Object::new("Page")
                .field(pick(
                    "slug",
                    TypeRef::named_nn(TypeRef::STRING),
                    "slug",
                    Kind::Str,
                ))
                .field(pick(
                    "title",
                    TypeRef::named_nn(TypeRef::STRING),
                    "title",
                    Kind::Str,
                ))
                .field(pick(
                    "publishedAt",
                    TypeRef::named_nn(TypeRef::FLOAT),
                    "publishedAt",
                    Kind::Num,
                ))
                .field(pick("seo", TypeRef::named_nn("JSON"), "seo", Kind::Json))
                .field(pick("tree", TypeRef::named_nn("JSON"), "tree", Kind::Json)),
        )
        .register(connection("PageConnection", "PageSummary"));

    let mut query = Object::new("Query")
        .field(pages_field())
        .field(page_field());
    let mut taken: HashSet<String> = SHARED_TYPES.iter().map(|s| (*s).to_owned()).collect();
    let mut roots: HashSet<String> = ["pages", "page"].iter().map(|s| (*s).to_owned()).collect();

    for c in collections {
        let list = camel(&c.collection.slug);
        let one = format!("{list}Item");
        let p = pascal(&list);
        let names = [
            format!("{p}Item"),
            format!("{p}Data"),
            format!("{p}Connection"),
            format!("{p}Filter"),
        ];
        if roots.contains(&list) || roots.contains(&one) || names.iter().any(|n| taken.contains(n))
        {
            tracing::warn!(collection = %c.collection.slug, "graphql name clash; collection skipped");
            continue;
        }
        roots.insert(list.clone());
        roots.insert(one.clone());
        taken.extend(names.iter().cloned());
        let [item_t, data_t, conn_t, filter_t] = names;

        let mut item = Object::new(&item_t)
            .field(pick("id", TypeRef::named_nn(TypeRef::ID), "id", Kind::Str))
            .field(pick(
                "slug",
                TypeRef::named_nn(TypeRef::STRING),
                "slug",
                Kind::Str,
            ))
            .field(pick(
                "updatedAt",
                TypeRef::named_nn(TypeRef::FLOAT),
                "updatedAt",
                Kind::Num,
            ));
        if !c.fields.is_empty() {
            let data = c.fields.iter().fold(Object::new(&data_t), |o, f| {
                let (ty, shape) = output_type(f);
                o.field(pick(&f.key, TypeRef::named(ty), &f.key, shape))
            });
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

        let filterable: Vec<_> = c
            .fields
            .iter()
            .filter_map(|f| filter_type(f).map(|t| (f.key.as_str(), t)))
            .collect();
        let coll = Arc::new(c.clone());
        let mut list_field = list_items_field(&list, &conn_t, coll.clone());
        if !filterable.is_empty() {
            let input = filterable
                .iter()
                .fold(InputObject::new(&filter_t), |o, (k, t)| {
                    o.field(InputValue::new(*k, TypeRef::named(*t)))
                });
            builder = builder.register(input);
            list_field = list_field.argument(InputValue::new("filter", TypeRef::named(&filter_t)));
        }
        query = query
            .field(list_field)
            .field(item_field(&one, &item_t, coll));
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

fn list_items_field(name: &str, conn: &str, coll: Arc<Shape>) -> Field {
    Field::new(
        name,
        TypeRef::named_nn(conn),
        move |ctx: ResolverContext| {
            let coll = coll.clone();
            FieldFuture::new(async move {
                let g = ctx.data::<GqlCtx>()?;
                let first = first_arg(&ctx)?;
                let sort = match ctx.args.get("sort") {
                    Some(v) if !v.is_null() => match v.enum_name()? {
                        "SLUG_DESC" => ItemSort::SlugDesc,
                        "UPDATED_ASC" => ItemSort::UpdatedAsc,
                        "UPDATED_DESC" => ItemSort::UpdatedDesc,
                        _ => ItemSort::SlugAsc,
                    },
                    _ => ItemSort::SlugAsc,
                };
                let after = after_arg(&ctx)?
                    .map(|c| decode_item_cursor(c, sort))
                    .transpose()
                    .map_err(Error::new)?;
                let mut filters = Vec::new();
                if let Some(f) = ctx.args.get("filter").filter(|v| !v.is_null()) {
                    for (key, ops) in f.object()?.iter() {
                        let Some(def) = coll.fields.iter().find(|d| d.key == key.as_str()) else {
                            return Err(Error::new("unknown filter field"));
                        };
                        if ops.is_null() {
                            continue;
                        }
                        for (op, v) in ops.object()?.iter() {
                            if v.is_null() {
                                continue;
                            }
                            let op = parse_op(op.as_str())
                                .ok_or_else(|| Error::new("unknown filter operator"))?;
                            let value = match def.field_type {
                                FieldType::Number => FilterValue::Number(v.f64()?),
                                FieldType::Bool => FilterValue::Bool(v.boolean()?),
                                _ => FilterValue::Text(v.string()?.to_owned()),
                            };
                            if filters.len() >= MAX_FILTERS {
                                return Err(Error::new("too many filters"));
                            }
                            filters.push(typed_filter(def, op, value).map_err(Error::new)?);
                        }
                    }
                }
                let _db = g.db.lock().await;
                let rows = published::list_items(
                    &g.pool,
                    &coll.collection.id,
                    &ItemQuery {
                        filters,
                        sort,
                        after,
                        limit: first + 1,
                    },
                )
                .await
                .map_err(internal)?;
                let limit = usize::try_from(first).unwrap_or(0);
                let more = rows.len() > limit;
                let next = more.then(|| encode_item_cursor(sort, &rows[limit - 1]));
                let items: Vec<Value> = rows
                    .iter()
                    .take(limit)
                    .map(|i| item_json(i, &coll.fields))
                    .collect();
                Ok(Some(FieldValue::owned_any(json!({
                    "items": items,
                    "nextCursor": next,
                    "hasNextPage": more,
                }))))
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

fn item_field(name: &str, item_t: &str, coll: Arc<Shape>) -> Field {
    Field::new(name, TypeRef::named(item_t), move |ctx: ResolverContext| {
        let coll = coll.clone();
        FieldFuture::new(async move {
            let g = ctx.data::<GqlCtx>()?;
            let slug = ctx.args.try_get("slug")?.string()?;
            if content::validate_slug(slug, false).is_err() {
                return Ok(None);
            }
            let _db = g.db.lock().await;
            let found = published::item_by_slug(&g.pool, &coll.collection.id, slug)
                .await
                .map_err(internal)?;
            Ok(found.map(|i| FieldValue::owned_any(item_json(&i, &coll.fields))))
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
                let _db = g.db.lock().await;
                let rows =
                    published::list_page_summaries(&g.pool, &g.site_id, after.as_deref(), first + 1)
                        .await
                        .map_err(internal)?;
                let limit = usize::try_from(first).unwrap_or(0);
                let more = rows.len() > limit;
                let next = more.then(|| encode_page_cursor(&rows[limit - 1].slug));
                let items: Vec<Value> = rows
                    .iter()
                    .take(limit)
                    .map(|p| json!({ "slug": p.slug, "title": p.title, "publishedAt": p.published_at }))
                    .collect();
                Ok(Some(FieldValue::owned_any(json!({
                    "items": items,
                    "nextCursor": next,
                    "hasNextPage": more,
                }))))
            })
        },
    )
    .argument(InputValue::new("first", TypeRef::named(TypeRef::INT)).default_value(DEFAULT_PAGE_SIZE))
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
            Ok(page.map(|p| FieldValue::owned_any(crate::api_rest::page_json(p))))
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
