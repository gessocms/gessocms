//! Pages and items: their drafts, and what of them is online.

use super::{camel, changed, parameter, snake, Answer, Ctx};
use crate::http::wire::{misshapen_at, Fail, Res};
use crate::http::ApiError;
use axum::http::{Method, StatusCode};
use gesso_core::changes::{editor_page_tree, patch_to, Node};
use gesso_core::content::{
    id_of, is_address, new_id, validate_id, Collection, Dir, Field, FieldType, Filter, FilterOp,
    SortKey, Target, TargetKind,
};
use gesso_core::sections::Drafted;
use gesso_db::listing::{self, State, Want};
use gesso_db::standing::{self, Pending, Standing};
use gesso_db::{approvals, collections, pages, targets, DbError};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

/// The page or item in the address of the request.
struct Found {
    target: Target,
    revision: i64,
}

impl Found {
    fn path(&self) -> String {
        let kind = match self.target.kind {
            TargetKind::Page => "pages",
            TargetKind::Item => "items",
        };
        format!("/{kind}/{}", self.target.id)
    }
}

/// Ask the editor to write. When it refuses because somebody was faster than the
/// revision that this is based on, that is the 412 of `If-Match`: a race looks
/// the same as a revision that was old from the start.
async fn write(
    ctx: &Ctx,
    found: &Found,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Res<Value> {
    let refused = match ctx.call(method, path, body).await {
        Err(Fail::Body(StatusCode::CONFLICT, body)) if body["error"] == "conflict" => body,
        done => return done,
    };
    let now = targets::info_in(&mut *conn(ctx).await?, &found.target).await?;
    // Search settings that are saved again as they were do not move the revision,
    // and are newer than the ones that were read.
    let resaved = path.ends_with("/seo");
    match now {
        Some(now) if resaved || now.revision != ctx.seen.unwrap_or(found.revision) => {
            Err(changed(Some(now.revision)))
        }
        _ => Err(Fail::Body(StatusCode::CONFLICT, refused)),
    }
}

/// Whether something can be in the trash to be found.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Draft,
    Trash,
}

async fn conn(ctx: &Ctx) -> Res<sqlx::pool::PoolConnection<sqlx::Sqlite>> {
    Ok(ctx.state.pool.acquire().await.map_err(DbError::from)?)
}

/// The collection in the address, by its id or slug, if the key is for it.
pub(super) async fn collection(ctx: &Ctx, conn: &mut SqliteConnection) -> Res<Collection> {
    let name = ctx.param("collection");
    let found = match validate_id(name) {
        Ok(()) => collections::get_in(conn, name).await?,
        Err(_) => None,
    };
    let found = match found {
        Some(found) => Some(found),
        None => collections::by_slug_in(conn, ctx.site(), name).await?,
    };
    let mine = |c: &Collection| c.site_id == ctx.site() && knows(ctx, &c.id);
    Ok(found.filter(mine).ok_or_else(ApiError::not_found)?)
}

pub(super) fn knows(ctx: &Ctx, collection: &str) -> bool {
    let only = ctx.key.collections.as_ref();
    only.is_none_or(|ids| ids.iter().any(|id| id == collection))
}

async fn find(ctx: &Ctx, look: Look) -> Res<Found> {
    let mut conn = conn(ctx).await?;
    let target = if ctx.params.contains_key("item") {
        let of = collection(ctx, &mut conn).await?;
        let name = ctx.param("item");
        // Two items can have had one slug when the first is in the trash.
        let id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM items WHERE collection_id = ?1 AND (id = ?2 OR slug = ?2)
               AND (deleted_at IS NOT NULL) = ?3
             ORDER BY id = ?2 DESC, deleted_at DESC LIMIT 1",
        )
        .bind(&of.id)
        .bind(name)
        .bind(look == Look::Trash)
        .fetch_optional(&mut *conn)
        .await
        .map_err(DbError::from)?;
        id.map(|id| Target::item(&id))
    } else {
        // As in the public API: `index` is the home page, unless a page is
        // called that.
        let name = ctx.param("page").trim_matches('/');
        let id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM pages WHERE site_id = ?1 AND page_kind = 'page'
               AND (id = ?2 OR slug = ?2 OR (?2 = 'index' AND slug = ''))
               AND (deleted_at IS NOT NULL) = ?3
             ORDER BY id = ?2 DESC, slug = ?2 DESC, deleted_at DESC LIMIT 1",
        )
        .bind(ctx.site())
        .bind(name)
        .bind(look == Look::Trash)
        .fetch_optional(&mut *conn)
        .await
        .map_err(DbError::from)?;
        id.map(|id| Target::page(&id))
    };
    let target = target.ok_or_else(ApiError::not_found)?;
    let info = targets::info_in(&mut conn, &target).await?;
    let info = info.ok_or_else(ApiError::not_found)?;
    if target.kind == TargetKind::Page && !is_address(&info.slug) {
        return Err(ApiError::not_found().into());
    }
    Ok(Found {
        target,
        revision: info.revision,
    })
}

/// Where a draft stands, in the words of the editor's lists.
fn place(standing: &Standing, live_at: Option<i64>) -> Map<String, Value> {
    let state = match (standing.public, standing.pending) {
        (false, _) => State::Draft,
        (true, Pending::None) => State::Published,
        (true, _) => State::Changed,
    };
    let mut out = Map::new();
    out.insert("state".into(), json!(state.as_str()));
    out.insert("publishedAt".into(), json!(live_at));
    out.insert("scheduledFor".into(), json!(standing.goes_live_at));
    out.insert("review".into(), json!(standing.review));
    out
}

async fn page_of(ctx: &Ctx, id: &str) -> Res<Answer> {
    let draft = pages::draft(&ctx.state.pool, id).await?;
    let draft = draft.ok_or_else(ApiError::not_found)?;
    let standing = standing::of(&mut *conn(ctx).await?, &Target::page(id)).await?;
    let seo = ctx
        .call(Method::GET, &format!("/pages/{id}/seo"), None)
        .await?;
    let page = draft.page;
    let mut out = json!({
        "id": page.id,
        "slug": page.slug,
        "title": page.title,
        "revision": draft.revision,
        "updatedAt": page.updated_at,
        "seo": camel(seo["metadata"].clone()),
        "content": editor_page_tree(&page.id, &page.tree, &page.seo),
    });
    let place = place(&standing.unwrap_or_default(), draft.published_at);
    out.as_object_mut()
        .into_iter()
        .for_each(|out| out.extend(place.clone()));
    Ok(Answer::of(out).at(Some(draft.revision)))
}

/// An item as the editor answers with it.
fn item_of(mut body: Value) -> Answer {
    let standing = body["standing"].take();
    let revision = body["revision"].as_i64();
    let out = json!({
        "id": body["id"],
        "slug": body["slug"],
        "title": body["title"],
        "state": body["state"],
        "publishedAt": body["live"]["published_at"],
        "scheduledFor": standing["goesLiveAt"],
        "review": standing["review"],
        "revision": revision,
        "createdAt": body["created_at"],
        "updatedAt": body["updated_at"],
        "position": body["position"],
        "data": body["data"].take(),
        "seo": camel(body["seo"].take()),
        // What keeps it from being published.
        "problems": body["problems"].take(),
    });
    Answer::of(out).at(revision)
}

async fn now(ctx: &Ctx, target: &Target) -> Res<Answer> {
    match target.kind {
        TargetKind::Page => page_of(ctx, &target.id).await,
        TargetKind::Item => {
            let path = format!("/items/{}", target.id);
            Ok(item_of(ctx.call(Method::GET, &path, None).await?))
        }
    }
}

pub(super) async fn read(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    now(&ctx, &found.target).await
}

pub(super) async fn list_pages(ctx: Ctx) -> Res<Answer> {
    let limit = ctx.limit()?;
    let after = ctx.asks("cursor");
    let pool = &ctx.state.pool;
    let all = pages::list_summaries(pool, ctx.site(), after, limit + 1).await;
    let mut all = all.map_err(|err| match err {
        DbError::Validation(_) => parameter("cursor", "This is not from an answer of this list."),
        err => err.into(),
    })?;
    let more = all.len() as i64 > limit;
    all.truncate(limit as usize);
    let next = all.last().filter(|_| more).map(|page| page.slug.clone());
    let mut conn = conn(&ctx).await?;
    let mut out = Vec::with_capacity(all.len());
    for page in all.into_iter().filter(|page| is_address(&page.slug)) {
        let target = Target::page(&page.id);
        let standing = standing::of(&mut conn, &target).await?.unwrap_or_default();
        let draft = targets::info_in(&mut conn, &target).await?;
        let mut line = place(&standing, None);
        line.remove("publishedAt");
        line.extend([
            ("id".to_owned(), json!(page.id)),
            ("slug".to_owned(), json!(page.slug)),
            ("title".to_owned(), json!(page.title)),
            ("revision".to_owned(), json!(draft.map(|d| d.revision))),
            ("updatedAt".to_owned(), json!(page.updated_at)),
        ]);
        out.push(Value::Object(line));
    }
    Ok(Answer::part(out, limit, next, None))
}

pub(super) async fn create_page(ctx: Ctx) -> Res<Answer> {
    let mut body = Value::Object(ctx.body.clone());
    body["site_id"] = json!(ctx.site());
    let made = ctx.call(Method::POST, "/pages", Some(body)).await?;
    let id = made["id"].as_str().unwrap_or_default();
    Ok(page_of(&ctx, id).await?.made())
}

/// Blocks without an id are new and get one.
fn name_blocks(node: &mut Value) {
    let Some(map) = node.as_object_mut() else {
        return;
    };
    let id = map.entry("id").or_insert(Value::Null);
    if id.is_null() {
        *id = json!(new_id());
    }
    let children = map.get_mut("children").and_then(Value::as_array_mut);
    children.into_iter().flatten().for_each(name_blocks);
}

pub(super) async fn change_page(ctx: Ctx) -> Res<Answer> {
    ctx.settle(|ctx| Box::pin(change_page_now(ctx))).await
}

async fn change_page_now(ctx: &Ctx) -> Res<Answer> {
    let found = find(ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let id = found.target.id.as_str();
    let names = ctx.body.contains_key("title") || ctx.body.contains_key("slug");
    let parts = ["seo", "changes", "content"];
    let sent = parts.iter().filter(|part| ctx.body.contains_key(**part));
    // Each is one step in the history and either happens or not. Two in one
    // request could end half way.
    if sent.count() + usize::from(names) != 1 {
        let message = "Send one of these at a time: title and slug, seo, changes, or content.";
        return Err(ApiError::unprocessable(message).into());
    }
    if names {
        let mut body = Value::Object(ctx.body.clone());
        body["base"] = json!(ctx.seen);
        write(ctx, &found, Method::PATCH, &found.path(), Some(body)).await?;
    } else if let Some(seo) = ctx.map("seo")? {
        let path = format!("{}/seo", found.path());
        let mut now = ctx.call(Method::GET, &path, None).await?;
        // Somebody may have been faster than this look at the settings.
        let read = targets::info_in(&mut *conn(ctx).await?, &found.target).await?;
        ctx.check_seen(read.map_or(found.revision, |now| now.revision))?;
        let known = now["metadata"].as_object().cloned().unwrap_or_default();
        for (key, value) in snake(Value::Object(seo.clone()))
            .as_object()
            .into_iter()
            .flatten()
        {
            let Some(was) = known.get(key) else {
                return Err(Fail::field(
                    "seo",
                    format!("There is no such setting: {key}."),
                ));
            };
            now["metadata"][key] = match (value, was) {
                (Value::Null, Value::Bool(_)) => json!(false),
                (Value::Null, Value::Array(_)) => json!([]),
                (Value::Null, _) => json!(""),
                (value, _) => value.clone(),
            };
        }
        let body = json!({ "revision": now["revision"], "metadata": now["metadata"] });
        write(ctx, &found, Method::PUT, &path, Some(body)).await?;
    } else {
        let patch = match ctx.body.get("content") {
            None => {
                let mut ops = ctx.body["changes"].clone();
                let nodes = ops.as_array_mut().into_iter().flatten();
                nodes
                    .filter_map(|op| op.get_mut("node"))
                    .for_each(name_blocks);
                for (n, op) in ops.as_array().into_iter().flatten().enumerate() {
                    Drafted::read(vec![op.clone()])
                        .map_err(|why| misshapen_at(&format!("changes[{n}]"), &why))?;
                }
                ops
            }
            Some(content) => {
                let mut content = content.clone();
                content["id"] = json!(id);
                name_blocks(&mut content);
                let to: Node = serde_json::from_value(content).map_err(|err| {
                    Fail::field("content", format!("These are not blocks of a page: {err}."))
                })?;
                let page = pages::draft(&ctx.state.pool, id).await?;
                let page = page.ok_or_else(ApiError::not_found)?.page;
                json!(patch_to(&editor_page_tree(id, &page.tree, &page.seo), &to))
            }
        };
        if patch.as_array().is_some_and(|ops| !ops.is_empty()) {
            let path = format!("/sites/{}/pages/{id}/changes", ctx.site());
            // What `content` replaces is what was read a moment ago.
            let base = ctx.seen.or(ctx.body.get("content").map(|_| found.revision));
            let body = json!({ "patch": patch, "keep": true, "base": base, "batch": ctx.batch,
                "exact": ctx.seen.is_some() });
            write(ctx, &found, Method::POST, &path, Some(body)).await?;
        } else if !patch.is_array() {
            return Err(Fail::field("changes", "This has to be a list."));
        }
    }
    page_of(ctx, id).await
}

/// `-publishedAt` and `filter[price][gte]` in the names of the lists of the
/// editor. As in the public API, a field that is called like a column is
/// reached as `data.slug`.
fn column(name: &str, fields: &[Field]) -> Option<String> {
    let system = match name {
        "slug" => Some("$slug"),
        "title" if !fields.iter().any(|f| f.key == "title") => Some("$title"),
        "createdAt" => Some("$created_at"),
        "updatedAt" => Some("$updated_at"),
        "publishedAt" => Some("$published_at"),
        _ => None,
    };
    if let Some(system) = system {
        return Some(system.to_owned());
    }
    let key = name.strip_prefix("data.").unwrap_or(name);
    let known = fields.iter().any(|field| field.key == key);
    known.then(|| key.to_owned())
}

fn filter(name: &str, raw: &str, fields: &[Field]) -> Res<Filter> {
    let bad = |message: &str| parameter(name, message);
    let form = || bad("Write filter[field]=value or filter[field][op]=value.");
    let inner = name
        .strip_prefix("filter[")
        .and_then(|rest| rest.strip_suffix(']'));
    let inner = inner.ok_or_else(form)?;
    let (field, op) = inner.split_once("][").unwrap_or((inner, "eq"));
    let field = column(field, fields).ok_or_else(|| bad("There is no such field."))?;
    let op: FilterOp = serde_json::from_value(json!(op))
        .map_err(|_| bad("Compare with eq, ne, contains, lt, lte, gt, gte, empty or not_empty."))?;
    let kind = fields.iter().find(|f| f.key == field).map(|f| f.field_type);
    let truth = |raw: &str| raw.parse::<bool>().map_err(|_| bad("Use true or false."));
    let (op, value) = match (op, kind) {
        (FilterOp::Empty | FilterOp::NotEmpty, _) => {
            let yes = raw.is_empty() || truth(raw)?;
            let op = match (op, yes) {
                (FilterOp::Empty, false) => FilterOp::NotEmpty,
                (FilterOp::NotEmpty, false) => FilterOp::Empty,
                (op, _) => op,
            };
            (op, Value::Null)
        }
        (op, Some(FieldType::Number)) => {
            let number = raw.parse::<f64>().ok().filter(|n| n.is_finite());
            (op, json!(number.ok_or_else(|| bad("Use a number."))?))
        }
        (op, Some(FieldType::Bool)) => (op, json!(truth(raw)?)),
        (op, _) => (op, json!(raw)),
    };
    Ok(Filter { field, op, value })
}

pub(super) async fn list_items(ctx: Ctx) -> Res<Answer> {
    let limit = ctx.limit()?;
    let _turn = ctx.turn().await;
    let mut conn = conn(&ctx).await?;
    let of = collection(&ctx, &mut conn).await?;
    let fields = collections::list_fields_on(&mut conn, &of.id).await?;
    let state = match ctx.asks("state") {
        None => None,
        Some(name) => Some(State::parse(name).ok_or_else(|| {
            let message = "Use draft, live, published, changed, scheduled or trashed.";
            parameter("state", message)
        })?),
    };
    let sort = match ctx.asks("sort") {
        None => None,
        Some(raw) => {
            let (name, dir) = match raw.strip_prefix('-') {
                Some(name) => (name, Dir::Desc),
                None => (raw, Dir::Asc),
            };
            let field = column(name, &fields);
            let field = field.ok_or_else(|| parameter("sort", "There is no such field."))?;
            Some(SortKey { field, dir })
        }
    };
    let filters = ctx
        .query
        .iter()
        .filter(|(name, _)| name.starts_with("filter"));
    let filters: Vec<Filter> = filters
        .map(|(name, raw)| filter(name, raw, &fields))
        .collect::<Res<_>>()?;
    let query = listing::Query {
        collection_id: &of.id,
        state,
        text: ctx.asks("q").unwrap_or_default(),
        filters: &filters,
        sort,
        after: ctx.asks("cursor"),
        limit,
        want: Want::Whole,
        ..listing::Query::default()
    };
    let page = listing::list_in(&mut conn, &query, &fields).await?;
    let line = |listed: listing::Listed| {
        let item = listed.item;
        json!({
            "id": item.id,
            "slug": item.slug,
            "title": listed.title,
            "state": listed.state,
            "publishedAt": item.live.map(|live| live.published_at),
            "scheduledFor": listed.standing.goes_live_at,
            "review": listed.standing.review,
            "revision": item.revision,
            "createdAt": item.created_at,
            "updatedAt": item.updated_at,
            "position": item.position,
            "data": item.data,
            "seo": camel(Value::Object(item.seo)),
        })
    };
    let data = page.items.into_iter().map(line).collect();
    Ok(Answer::part(data, limit, page.next, Some(page.total)))
}

pub(super) async fn create_item(ctx: Ctx) -> Res<Answer> {
    let of = collection(&ctx, &mut *conn(&ctx).await?).await?;
    let mut body = json!({ "data": ctx.map("data")?, "seo": seo_of(&ctx)? });
    if body["data"].is_null() {
        body["data"] = json!({});
    }
    if body["seo"].is_null() {
        body["seo"] = json!({});
    }
    if let Some(slug) = ctx.text("slug")? {
        body["slug"] = json!(slug);
    }
    if let Some(batch) = &ctx.batch {
        // The same call makes the same item, also when nobody knows whether
        // it had made it.
        let hash = Sha256::digest(batch);
        let mut bytes = [0; 10];
        bytes.copy_from_slice(&hash[..10]);
        body["id"] = json!(id_of(ctx.began, bytes));
    }
    let path = format!("/collections/{}/items", of.id);
    let made = ctx.call(Method::POST, &path, Some(body)).await?;
    Ok(item_of(made).made())
}

fn seo_of(ctx: &Ctx) -> Res<Option<Value>> {
    let seo = ctx.map("seo")?.cloned();
    Ok(seo.map(|seo| snake(Value::Object(seo))))
}

pub(super) async fn change_item(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    if ctx.body.is_empty() {
        return Err(ApiError::unprocessable("Send data, seo or slug to change.").into());
    }
    let mut body = json!({ "set": ctx.map("data")?, "seo": seo_of(&ctx)?, "base": ctx.seen,
        "exact": ctx.seen.is_some() });
    body["batch"] = json!(ctx.batch);
    if body["set"].is_null() {
        // Without fields it would be the whole item of an older client.
        body["set"] = json!({});
    }
    if let Some(slug) = ctx.text("slug")? {
        body["slug"] = json!(slug);
    }
    let same = ctx.map("data")?.is_none_or(Map::is_empty)
        && ctx.map("seo")?.is_none_or(Map::is_empty)
        && !ctx.body.contains_key("slug");
    if same {
        return now(&ctx, &found.target).await;
    }
    let path = found.path();
    let done = write(&ctx, &found, Method::PATCH, &path, Some(body)).await?;
    Ok(item_of(done))
}

pub(super) async fn trash(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let detach = match ctx.asks("detach") {
        None | Some("false") => false,
        // It writes into items of other collections.
        Some("true") if ctx.key.collections.is_some() => {
            return Err(parameter(
                "detach",
                "This key only works with some collections.",
            ))
        }
        Some("true") => true,
        Some(_) => return Err(parameter("detach", "Use true or false.")),
    };
    let mut path = format!("{}?detach={detach}", found.path());
    if let Some(seen) = ctx.seen {
        path.push_str(&format!("&base={seen}"));
    }
    match write(&ctx, &found, Method::DELETE, &path, None).await {
        Ok(_) => Ok(Answer::nothing()),
        Err(fail) => Err(without_others(&ctx, fail)),
    }
}

/// A key for some collections does not learn the names of what is in others.
fn without_others(ctx: &Ctx, fail: Fail) -> Fail {
    match fail {
        Fail::Body(status, mut body) if ctx.key.collections.is_some() => {
            if let Some(body) = body.as_object_mut() {
                for key in ["referrers", "pages", "items", "fields", "places"] {
                    body.remove(key);
                }
            }
            Fail::Body(status, body)
        }
        fail => fail,
    }
}

pub(super) async fn restore(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Trash).await?;
    let path = format!("{}/restore", found.path());
    ctx.call(Method::POST, &path, None).await?;
    now(&ctx, &found.target).await
}

pub(super) async fn checks(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    let path = format!("{}/checks", found.path());
    let said = ctx.call(Method::GET, &path, None).await?;
    let places = ctx.key.collections.is_none();
    let findings = said["findings"].as_array().cloned().unwrap_or_default();
    let findings = findings.into_iter().map(|mut one| {
        let mut out = json!({
            "level": one["level"].take(),
            "code": one["code"].take(),
            "title": one["title"].take(),
            "message": one["message"].take(),
            "known": one["known"].take(),
        });
        for key in ["fields", "nodes", "links"] {
            if one[key].is_array() && (key != "links" || places) {
                out[key] = one[key].take();
            }
        }
        out
    });
    Ok(Answer::of(json!({
        "atOnce": said["atOnce"],
        "seen": said["seen"],
        "url": said["url"],
        "live": said["live"],
        "findings": findings.collect::<Vec<_>>(),
    })))
}

/// What a step that visitors see comes to.
async fn told(ctx: &Ctx, found: &Found, said: &Value) -> Res<Answer> {
    let info = targets::info_in(&mut *conn(ctx).await?, &found.target).await?;
    let info = info.ok_or_else(ApiError::not_found)?;
    let standing = standing::of(&mut *conn(ctx).await?, &found.target).await?;
    let live_at = said["publishedAt"].as_i64();
    let mut out = place(&standing.unwrap_or_default(), live_at);
    out.extend([
        ("id".to_owned(), json!(found.target.id)),
        ("slug".to_owned(), json!(info.slug)),
        ("title".to_owned(), json!(info.title)),
        ("revision".to_owned(), json!(info.revision)),
        ("url".to_owned(), said["url"].clone()),
        // How the static site is: `ok`, `building`, `failed` or `no_site`.
        ("site".to_owned(), said["staticExport"].clone()),
        ("siteError".to_owned(), said["error"].clone()),
    ]);
    Ok(Answer::of(Value::Object(out)).at(Some(info.revision)))
}

pub(super) async fn publish(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let mut body = json!({ "revision": ctx.seen });
    if let Some(seen) = ctx.text("seen")? {
        body["seen"] = json!(seen);
    }
    let path = format!("{}/publish", found.path());
    let said = write(&ctx, &found, Method::POST, &path, Some(body)).await?;
    told(&ctx, &found, &said).await
}

pub(super) async fn unpublish(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let mut path = format!("{}/unpublish", found.path());
    if let Some(seen) = ctx.seen {
        path.push_str(&format!("?base={seen}"));
    }
    let said = write(&ctx, &found, Method::POST, &path, None).await?;
    told(&ctx, &found, &said).await
}

pub(super) async fn plan(ctx: Ctx) -> Res<Answer> {
    ctx.settle(|ctx| Box::pin(plan_now(ctx))).await
}

async fn plan_now(ctx: &Ctx) -> Res<Answer> {
    let found = find(ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let at = ctx
        .text("at")?
        .ok_or_else(|| Fail::field("at", "Say when, like 2030-01-31T09:00:00Z."))?;
    // The plan holds this draft, and the handler asks which one was meant.
    let mut read = conn(ctx).await?;
    let doc = targets::Doc::get_in(&mut read, &found.target).await?;
    let doc = doc.ok_or_else(ApiError::not_found)?;
    let info = targets::info_in(&mut read, &found.target).await?;
    let info = info.ok_or_else(ApiError::not_found)?;
    drop(read);
    if info.revision != found.revision {
        return Err(changed(Some(info.revision)));
    }
    let mut body = json!({ "revision": approvals::doc_revision(&doc), "publish_at": at });
    if let Some(seen) = ctx.text("seen")? {
        body["seen"] = json!(seen);
    }
    let path = format!("{}/schedule", found.path());
    write(ctx, &found, Method::POST, &path, Some(body)).await?;
    now(ctx, &found.target).await
}

pub(super) async fn unplan(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    let path = format!("{}/schedule", found.path());
    ctx.call(Method::DELETE, &path, None).await?;
    Ok(Answer::nothing())
}

pub(super) async fn versions(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    let limit = ctx.limit()?;
    let mut path = format!(
        "/sites/{}{}/versions?limit={limit}",
        ctx.site(),
        found.path()
    );
    if let Some(after) = ctx.asks("cursor") {
        if validate_id(after).is_err() {
            return Err(parameter(
                "cursor",
                "This is not from an answer of this list.",
            ));
        }
        path.push_str(&format!("&after={after}"));
    }
    let said = ctx.call(Method::GET, &path, None).await?;
    let all = said["versions"].as_array().cloned().unwrap_or_default();
    let line = |one: Value| {
        json!({
            "id": one["id"], "name": one["name"], "kind": one["kind"],
            "author": one["author"], "createdAt": one["created_at"],
        })
    };
    let next = said["nextAfter"].as_str().map(str::to_owned);
    Ok(Answer::part(
        all.into_iter().map(line).collect(),
        limit,
        next,
        None,
    ))
}

pub(super) async fn go_back(ctx: Ctx) -> Res<Answer> {
    let found = find(&ctx, Look::Draft).await?;
    ctx.check_seen(found.revision)?;
    let version = ctx.param("version");
    validate_id(version).map_err(|_| ApiError::not_found())?;
    let path = format!(
        "/sites/{}{}/versions/{version}/restore",
        ctx.site(),
        found.path()
    );
    let body = json!({ "base": ctx.seen, "batch": ctx.batch });
    write(&ctx, &found, Method::POST, &path, Some(body)).await?;
    now(&ctx, &found.target).await
}
