//! Comment threads on pages and items, the editorial inbox, and notifications.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::share::news;
use crate::subject::{Facts, Subject};
use crate::suggest::person;
use crate::webhooks::Event;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{new_id, validate_id, Node, Target, TargetKind};
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::own_roles::Within;
use gesso_db::targets::{targets, Doc};
use gesso_db::translations::names_of;
use gesso_db::{audit, collections, connections, links, own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqliteConnection;
use std::collections::HashMap;

/// Reviewers comment but cannot edit, so these sit outside the editor guard and
/// check [`Permission::Comment`] themselves.
pub(crate) fn routes() -> Router<AppState> {
    let threads = Router::new()
        .route("/{target}/comments", get(comments).post(create))
        .route(
            "/{target}/comments/{thread}",
            post(set_status).delete(remove),
        )
        .route("/{target}/comments/{thread}/replies", post(reply))
        .route(
            "/{target}/suggestions",
            get(crate::suggest::person::words).post(suggest),
        );
    Router::new()
        .nest("/pages", threads.clone())
        .nest("/items", threads)
        .route("/sites/{site}/inbox", get(inbox))
        .route("/people", get(people))
}

pub(crate) fn notification_routes() -> Router<AppState> {
    Router::new()
        .route("/notifications", get(notifications))
        .route("/notifications/{id}/read", post(read_one))
        .route("/notifications/read-all", post(read_all))
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: String,
    page_id: Option<String>,
    item_id: Option<String>,
    /// The element of a page, or the key of the field of an item.
    node_id: Option<String>,
    status: String,
    created_at: String,
    resolved_at: Option<String>,
    /// A guest began it through a link that still exists, and reads the answers.
    shared: bool,
    /// What it stood at in the words of whoever began it.
    quote: String,
    /// The suggestion that somebody made with it, and what became of that.
    change_id: Option<String>,
    change_state: Option<String>,
    #[sqlx(skip)]
    messages: Vec<Message>,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    #[serde(skip)]
    thread_id: String,
    author_id: Option<String>,
    author_name: Option<String>,
    /// Wrote through a preview link, under a name nobody has checked.
    guest: bool,
    body: String,
    created_at: String,
}

#[derive(Serialize)]
struct Threads {
    threads: Vec<Thread>,
}

async fn load_threads(
    conn: &mut SqliteConnection,
    target: &Target,
    thread: Option<&str>,
) -> Res<Vec<Thread>> {
    let mut threads: Vec<Thread> = sqlx::query_as(
        "SELECT t.id, iif(target_kind = 'page', target_id, NULL) AS page_id,
          iif(target_kind = 'item', target_id, NULL) AS item_id, node_id, t.created_at, resolved_at,
          link_id IS NOT NULL AS shared, quote, change_id,
          iif(s.state = 'open' AND s.expires_at <= CAST(unixepoch('subsec') * 1000 AS INTEGER),
              'expired', s.state) AS change_state,
          CASE WHEN resolved_at IS NULL THEN 'open' ELSE 'resolved' END AS status
         FROM comment_threads t LEFT JOIN change_sets s ON s.id = t.change_id
         WHERE target_id = ? AND target_kind = ? AND (? IS NULL OR t.id = ?)
         ORDER BY t.created_at, t.id",
    )
    .bind(&target.id)
    .bind(target.kind.as_str())
    .bind(thread)
    .bind(thread)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let messages: Vec<Message> = sqlx::query_as(
        "SELECT m.id, m.thread_id, m.author_id,
          coalesce(m.guest_name, u.display_name, u.name) AS author_name,
          m.guest_name IS NOT NULL AS guest, m.body, m.created_at
         FROM comment_threads t JOIN comment_messages m ON m.thread_id = t.id
         LEFT JOIN users u ON u.id = m.author_id
         WHERE t.target_id = ? AND t.target_kind = ? AND (? IS NULL OR t.id = ?)
         ORDER BY m.sequence",
    )
    .bind(&target.id)
    .bind(target.kind.as_str())
    .bind(thread)
    .bind(thread)
    .fetch_all(conn)
    .await
    .map_err(DbError::from)?;
    let mut by_thread: HashMap<String, Vec<Message>> = HashMap::new();
    for message in messages {
        by_thread
            .entry(message.thread_id.clone())
            .or_default()
            .push(message);
    }
    for thread in &mut threads {
        thread.messages = by_thread.remove(&thread.id).unwrap_or_default();
    }
    Ok(threads)
}

async fn load_thread(conn: &mut SqliteConnection, target: &Target, thread: &str) -> Res<Thread> {
    load_threads(conn, target, Some(thread))
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found().into())
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| ApiError::not_found().into())
}

async fn comments(State(state): State<AppState>, Subject(target): Subject) -> Res<Json<Threads>> {
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    Facts::of(&mut tx, &target).await?;
    let threads = load_threads(&mut tx, &target, None).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Threads { threads }))
}

/// The thread in the path, beside its page or item.
#[derive(Deserialize)]
struct InThread {
    thread: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewThread {
    body: String,
    node_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    body: String,
}

pub(crate) fn check_body(body: &str) -> Res<()> {
    if !(1..=2000).contains(&body.trim().chars().count()) || body.contains('\0') {
        return Err(Fail::field(
            "body",
            "Enter a comment of 1 to 2000 characters.",
        ));
    }
    Ok(())
}

impl WireBody for NewThread {
    const MAX_BYTES: usize = 24 * 1024;

    fn validate(&self) -> Res<()> {
        check_body(&self.body)
    }
}

impl WireBody for Reply {
    const MAX_BYTES: usize = 24 * 1024;

    fn validate(&self) -> Res<()> {
        check_body(&self.body)
    }
}

/// People who can be mentioned in a comment.
async fn people(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<serde_json::Value>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let comment = Some(Permission::Comment);
    let ids = own_roles::holding_in(&mut conn, comment, own_roles::About::Any).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, COALESCE(display_name, name) FROM users
         WHERE id IN (SELECT value FROM json_each(?)) ORDER BY 2 COLLATE NOCASE, id",
    )
    .bind(json!(ids).to_string())
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let people: Vec<_> = rows
        .into_iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect();
    Ok(Json(json!({ "people": people })))
}

/// Tell the team about a message: "you were mentioned" for those named in it,
/// and `kind` for the rest.
async fn announce(
    conn: &mut SqliteConnection,
    state: &AppState,
    about: &Facts,
    thread: &str,
    author: &str,
    kind: Kind,
    body: &str,
) -> Res<()> {
    let mentioned = notify::mentioned(conn, body, &about.target).await?;
    let notice = |kind| Notice {
        kind,
        site: &about.site,
        title: &about.title,
        about: About::Draft {
            target: &about.target,
            thread: Some(thread),
        },
        actor: Some(author),
        detail: "",
        quote: body,
    };
    let named = notice(Kind::Mention);
    notify::send(conn, state, &named, To::People(&mentioned)).await?;
    let others = To::Holding(Permission::Comment, &mentioned);
    notify::send(conn, state, &notice(kind), others).await?;
    if kind != Kind::Resolved && kind != Kind::Reopened {
        tell(conn, "comment.created", about, thread, author, Some(body)).await?;
    }
    Ok(())
}

async fn tell(
    conn: &mut SqliteConnection,
    name: &'static str,
    about: &Facts,
    thread: &str,
    author: &str,
    body: Option<&str>,
) -> Res<()> {
    let by = notify::name_of(conn, author).await?;
    let mut data = about.data_with(json!({ "threadId": thread, "by": by }));
    if let Some(body) = body {
        data["body"] = json!(body.trim());
    }
    crate::webhooks::queue_in(conn, &Event::Named { name, data }).await?;
    Ok(())
}

fn has_node(node: &Node, id: &str) -> bool {
    node.id == id || node.children.iter().any(|child| has_node(child, id))
}

/// What a thread can point at: an element of a page, or a field of an item.
async fn has_part(conn: &mut SqliteConnection, doc: &Doc, part: &str) -> Result<bool, DbError> {
    match doc {
        Doc::Page(page) => Ok(has_node(&page.tree, part)),
        Doc::Item { item, .. } => {
            let fields = collections::list_fields_on(conn, &item.collection_id).await?;
            Ok(fields.iter().any(|field| field.key == part))
        }
    }
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
    Wire(input): Wire<NewThread>,
) -> Res<Json<Thread>> {
    user.require(Permission::Comment)?;
    let mut tx = user.begin(&state.pool).await?;
    let (doc, about) = Facts::draft(&mut tx, &target).await?;
    if let Some(part) = &input.node_id {
        if !has_part(&mut tx, &doc, part).await? {
            return Err(Fail::field(
                "nodeId",
                match target.kind {
                    TargetKind::Page => "This element is no longer on the page.",
                    TargetKind::Item => "This field is no longer in the content type.",
                },
            ));
        }
    }
    let thread = new_id();
    sqlx::query(
        "INSERT INTO comment_threads (id, target_kind, target_id, node_id) VALUES (?, ?, ?, ?)",
    )
    .bind(&thread)
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(input.node_id)
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    insert_message(&mut tx, &thread, &user.0.user_id, &input.body).await?;
    let author = user.0.user_id.as_str();
    announce(
        &mut tx,
        &state,
        &about,
        &thread,
        author,
        Kind::Comment,
        &input.body,
    )
    .await?;
    let result = load_thread(&mut tx, &target, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}

/// Another text for one block or field, with a comment that says why. It waits
/// in the same review as what an app suggests.
async fn suggest(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Wire(input): Wire<person::Suggestion>,
) -> Res<Json<Thread>> {
    user.require(Permission::Comment)?;
    let mut tx = user.begin(&state.pool).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    let ip = ip.to_string();
    let change = person::suggest(&mut tx, &user, &ip, &about, &input).await?;
    let thread = new_id();
    sqlx::query(
        "INSERT INTO comment_threads (id, target_kind, target_id, node_id, change_id)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&thread)
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(&input.node_id)
    .bind(&change)
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let author = user.0.user_id.as_str();
    insert_message(&mut tx, &thread, author, &input.body).await?;
    // Whoever is named hears that, everybody who can decide of the suggestion.
    let mentioned = notify::mentioned(&mut tx, &input.body, &target).await?;
    let notice = |kind| Notice {
        kind,
        site: &about.site,
        title: &about.title,
        about: About::Draft {
            target: &about.target,
            thread: Some(&thread),
        },
        actor: Some(author),
        detail: "",
        quote: &input.body,
    };
    let named = notice(Kind::Mention);
    notify::send(&mut tx, &state, &named, To::People(&mentioned)).await?;
    let others = To::Holding(Permission::Edit, &mentioned);
    notify::send(&mut tx, &state, &notice(Kind::Suggested), others).await?;
    let said = Some(input.body.as_str());
    tell(&mut tx, "comment.created", &about, &thread, author, said).await?;
    let result = load_thread(&mut tx, &target, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}

async fn insert_message(
    conn: &mut SqliteConnection,
    thread: &str,
    author: &str,
    body: &str,
) -> Res<()> {
    sqlx::query(
        "INSERT INTO comment_messages (id, thread_id, author_id, body) VALUES (?, ?, ?, ?)",
    )
    .bind(new_id())
    .bind(thread)
    .bind(author)
    .bind(body.trim())
    .execute(conn)
    .await
    .map_err(DbError::from)?;
    Ok(())
}

async fn reply(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
    Path(InThread { thread }): Path<InThread>,
    Wire(input): Wire<Reply>,
) -> Res<Json<Thread>> {
    user.require(Permission::Comment)?;
    check_id(&thread)?;
    let mut tx = user.begin(&state.pool).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    let resolved_at: Option<String> = sqlx::query_scalar(
        "SELECT resolved_at FROM comment_threads
         WHERE target_id = ? AND target_kind = ? AND id = ?",
    )
    .bind(&target.id)
    .bind(target.kind.as_str())
    .bind(&thread)
    .fetch_optional(&mut *tx)
    .await
    .map_err(DbError::from)?
    .ok_or_else(ApiError::not_found)?;
    if resolved_at.is_some() {
        return Err(ApiError::conflict("Reopen the thread before replying.").into());
    }
    insert_message(&mut tx, &thread, &user.0.user_id, &input.body).await?;
    let author = user.0.user_id.as_str();
    announce(
        &mut tx,
        &state,
        &about,
        &thread,
        author,
        Kind::Reply,
        &input.body,
    )
    .await?;
    let result = load_thread(&mut tx, &target, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Resolve,
    Reopen,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusChange {
    action: Action,
}

impl WireBody for StatusChange {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn set_status(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
    Path(InThread { thread }): Path<InThread>,
    Wire(input): Wire<StatusChange>,
) -> Res<Json<Thread>> {
    user.require(Permission::Comment)?;
    check_id(&thread)?;
    let mut tx = user.begin(&state.pool).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    let (query, kind, event) = match input.action {
        Action::Resolve => (
            "UPDATE comment_threads SET resolved_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE target_id = ? AND target_kind = ? AND id = ? AND resolved_at IS NULL",
            Kind::Resolved,
            "comment.resolved",
        ),
        Action::Reopen => (
            "UPDATE comment_threads SET resolved_at = NULL
             WHERE target_id = ? AND target_kind = ? AND id = ? AND resolved_at IS NOT NULL",
            Kind::Reopened,
            "comment.reopened",
        ),
    };
    let changed = sqlx::query(query)
        .bind(&target.id)
        .bind(target.kind.as_str())
        .bind(&thread)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if changed.rows_affected() > 0 {
        let author = user.0.user_id.as_str();
        announce(&mut tx, &state, &about, &thread, author, kind, "").await?;
        tell(&mut tx, event, &about, &thread, author, None).await?;
    }
    let result = load_thread(&mut tx, &target, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(result))
}

/// Delete a conversation that a guest began. Strangers can write anything there,
/// so it has to go for good. What the team says to each other stays.
async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(InThread { thread }): Path<InThread>,
) -> Res<StatusCode> {
    user.require(Permission::Publish)?;
    check_id(&thread)?;
    let mut tx = user.begin(&state.pool).await?;
    let gone = links::delete_talk_in(&mut tx, &target, &thread).await;
    let name = gone.map_err(|err| match err {
        DbError::Conflict => ApiError::conflict("Only comments of guests can be deleted.").into(),
        err => Fail::from(err),
    })?;
    audit::record(
        &mut *tx,
        "comment.delete",
        Some(&user.0.user_id),
        Some(&target.id),
        Some(&ip.to_string()),
        Some(&format!("{name} (guest)")),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Columns that say which page or item a row is about, with `p` as the target.
const NAMED: &str = "iif(p.kind = 'page', p.id, NULL) AS page_id,
    iif(p.kind = 'item', p.id, NULL) AS item_id, p.collection_id, p.title AS page_title";

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct InboxComment {
    id: String,
    page_id: Option<String>,
    item_id: Option<String>,
    collection_id: Option<String>,
    /// Title of the page or the item.
    page_title: String,
    node_id: Option<String>,
    body: String,
    author_name: Option<String>,
    guest: bool,
    created_at: String,
    /// What the language of the page or the item is called, on a site with several.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct InboxReview {
    page_id: Option<String>,
    item_id: Option<String>,
    collection_id: Option<String>,
    page_title: String,
    status: String,
    note: String,
    /// Who sent it for review, or asked for the changes, and when.
    by: Option<String>,
    at: Option<i64>,
}

#[derive(Serialize)]
struct Inbox {
    comments: Vec<InboxComment>,
    reviews: Vec<InboxReview>,
    /// Changes without a draft that wait for a decision.
    requests: Vec<crate::reviews::Summary>,
}

async fn inbox(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Inbox>> {
    user.require(Permission::Comment)?;
    check_id(&site)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sites WHERE id = ?)")
        .bind(&site)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if !exists {
        return Err(ApiError::not_found().into());
    }
    let reach = user.0.reach();
    let mut comments = open_comments(&mut tx, &site, &reach).await?;
    let about = |one: &InboxComment| one.page_id.clone().or_else(|| one.item_id.clone());
    let ids: Vec<_> = comments.iter().filter_map(about).collect();
    let languages = names_of(&mut tx, &site, ids.iter().map(String::as_str)).await?;
    for one in &mut comments {
        one.language = about(one).and_then(|id| languages.get(&id).cloned());
    }
    let reviews = open_reviews(&mut tx, &site, &reach).await?;
    let pending = crate::reviews::Status::Pending;
    let requests = crate::reviews::list_in(&mut tx, &site, pending, None, &reach).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Inbox {
        comments,
        reviews,
        requests,
    }))
}

async fn open_comments(
    conn: &mut SqliteConnection,
    site: &str,
    reach: &Reach,
) -> Result<Vec<InboxComment>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT t.id, {NAMED}, t.node_id, t.created_at,
          m.body, coalesce(m.guest_name, u.display_name, u.name) AS author_name,
          m.guest_name IS NOT NULL AS guest
         FROM comment_threads t JOIN targets p ON p.id = t.target_id
         JOIN comment_messages m ON m.sequence = (
             SELECT sequence FROM comment_messages WHERE thread_id = t.id ORDER BY sequence LIMIT 1
         )
         LEFT JOIN users u ON u.id = m.author_id
         WHERE p.site_id = ? AND p.deleted_at IS NULL AND t.resolved_at IS NULL AND {inside}
         ORDER BY t.created_at DESC, t.id DESC",
        inside = reach.targets("p.id"),
        targets = targets("SELECT target_id FROM comment_threads WHERE resolved_at IS NULL")
    )))
    .bind(site)
    .fetch_all(conn)
    .await?)
}

async fn open_reviews(
    conn: &mut SqliteConnection,
    site: &str,
    reach: &Reach,
) -> Result<Vec<InboxReview>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH open AS (SELECT * FROM approvals WHERE status IN ('in_review', 'changes_requested')),
          targets AS ({targets})
         SELECT {NAMED}, a.status, a.note, coalesce(u.display_name, u.name) AS by, h.at
         FROM open a JOIN targets p ON p.id = a.target_id
         LEFT JOIN review_history h ON h.id = (
             SELECT max(id) FROM review_history WHERE target_id = a.target_id
             AND action = CASE a.status WHEN 'in_review' THEN 'submitted' ELSE a.status END
         )
         LEFT JOIN users u ON u.id = CASE a.status WHEN 'in_review' THEN a.submitted_by ELSE a.reviewed_by END
         WHERE p.site_id = ? AND p.deleted_at IS NULL AND {inside}
         ORDER BY coalesce(h.at, p.updated_at) DESC, p.id DESC",
        inside = reach.targets("p.id"),
        targets = targets("SELECT target_id FROM open")
    )))
    .bind(site)
    .fetch_all(conn)
    .await?)
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Notification {
    id: String,
    kind: String,
    site_id: String,
    page_id: Option<String>,
    item_id: Option<String>,
    collection_id: Option<String>,
    /// Title of the page or the item, or of the request.
    page_title: String,
    thread_id: Option<String>,
    review_id: Option<String>,
    release_id: Option<String>,
    detail: String,
    actor_name: Option<String>,
    /// It is about comments of guests, and the name is one that a guest gave.
    /// See [`news`] for what these stand for.
    guest: bool,
    /// How many of those comments are new.
    count: i64,
    created_at: String,
    read_at: Option<String>,
}

/// An app was connected with the person's account, or a key made. See
/// `connect::notice`.
pub(crate) fn app_kind(app: &connections::Notice) -> &'static str {
    match app.kind.as_str() {
        "key" => "key_made",
        "api" => "api_key_made",
        _ => "app_connected",
    }
}

impl From<gesso_db::connections::Notice> for Notification {
    fn from(app: gesso_db::connections::Notice) -> Self {
        Self {
            kind: app_kind(&app).into(),
            id: app.id,
            site_id: app.site_id,
            page_id: None,
            item_id: None,
            collection_id: None,
            page_title: app.name,
            thread_id: None,
            review_id: None,
            release_id: None,
            detail: app.host,
            actor_name: None,
            guest: false,
            count: 0,
            created_at: app.created_at,
            read_at: app.noticed_at,
        }
    }
}

/// How far a list of notifications goes. Whoever marks something as read sends
/// this back, so that what came after they loaded it stays unread. A part that is
/// missing stands for now.
#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub(crate) struct Seen {
    /// When the newest notice about the team or an app was made.
    at: Option<String>,
    /// The number of the last comment.
    guests: Option<i64>,
}

impl Seen {
    /// Everything there is now. `apps` are the latest notices about apps.
    pub(crate) async fn now(
        conn: &mut SqliteConnection,
        member: &str,
        apps: &[connections::Notice],
    ) -> Result<Self, DbError> {
        let newest_app = apps.iter().map(|one| one.created_at.as_str()).max();
        Ok(sqlx::query_as(
            "SELECT max((SELECT coalesce(max(created_at), '') FROM editorial_notifications
                         WHERE recipient_id = ?1), ?2) AS at,
                    (SELECT coalesce(max(sequence), 0) FROM comment_messages) AS guests",
        )
        .bind(member)
        .bind(newest_app.unwrap_or_default())
        .fetch_one(conn)
        .await?)
    }
}

const MAX_FROM_TEAM: i64 = 100;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Notifications {
    /// Entries, also those that are not in the list.
    unread_count: i64,
    notifications: Vec<Notification>,
    seen: Seen,
}

async fn notifications(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Notifications>> {
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let member = user.0.user_id.as_str();
    let from_team: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM editorial_notifications WHERE recipient_id = ? AND read_at IS NULL",
    )
    .bind(member)
    .fetch_one(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let mut unread_count = from_team + news::unread(&mut tx, member).await?;
    let apps = connections::notices(&mut tx, member).await?;
    let seen = Seen::now(&mut tx, member, &apps).await?;
    let mut notifications = listed(&mut tx, member).await?;
    let reach = user.0.reach();
    if reach.is_limited() {
        notifications = only_own(&mut tx, &reach, notifications).await?;
        let new = notifications.iter().filter(|one| one.read_at.is_none());
        unread_count = i64::try_from(new.count()).unwrap_or(i64::MAX);
    }
    unread_count += connections::unread(&mut tx, member).await?;
    tx.commit().await.map_err(DbError::from)?;
    notifications.extend(apps.into_iter().map(Notification::from));
    notifications.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(Notifications {
        unread_count,
        notifications,
        seen,
    }))
}

/// What came before somebody got a limit can be about anything.
async fn only_own(
    conn: &mut SqliteConnection,
    reach: &Reach,
    all: Vec<Notification>,
) -> Result<Vec<Notification>, DbError> {
    let about = |one: &Notification| one.page_id.clone().or_else(|| one.item_id.clone());
    let ids: Vec<String> = all.iter().filter_map(about).collect();
    let own = own_roles::within_in(conn, reach, &ids).await?;
    let mut out = Vec::with_capacity(all.len());
    for one in all {
        let inside = match (about(&one), &one.review_id) {
            (Some(id), _) => own.contains(&id),
            (None, Some(id)) => own_roles::has_request_in(conn, reach, id).await?,
            (None, None) => false,
        };
        if inside {
            out.push(one);
        }
    }
    Ok(out)
}

/// The news of the team and of guests that the bell lists. Unread ones first,
/// so that those left out move up as others are read.
async fn listed(conn: &mut SqliteConnection, member: &str) -> Result<Vec<Notification>, DbError> {
    let latest = |read: &str| {
        format!(
            "SELECT * FROM (SELECT rowid AS number, * FROM editorial_notifications
             WHERE recipient_id = ?1 AND read_at {read}
             ORDER BY created_at DESC, rowid DESC LIMIT {MAX_FROM_TEAM})"
        )
    };
    let news = format!(
        "SELECT * FROM ({} UNION ALL {})
         ORDER BY read_at IS NOT NULL, created_at DESC, number DESC LIMIT {MAX_FROM_TEAM}",
        latest("IS NULL"),
        latest("IS NOT NULL")
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH news AS ({news}), targets AS ({targets})
         SELECT * FROM (
             SELECT n.id, n.kind, coalesce(p.site_id, r.site_id, e.site_id) AS site_id,
              iif(p.kind = 'page', p.id, NULL) AS page_id,
              iif(p.kind = 'item', p.id, NULL) AS item_id,
              p.collection_id, coalesce(p.title, r.title, e.name) AS page_title,
              n.thread_id, n.review_id, n.detail, coalesce(u.display_name, u.name) AS actor_name,
              0 AS guest, 0 AS count, n.created_at, n.read_at, n.number, n.release_id
             FROM news n LEFT JOIN targets p ON p.id = n.target_id
             LEFT JOIN review_requests r ON r.id = n.review_id
             LEFT JOIN releases e ON e.id = n.release_id
             LEFT JOIN users u ON u.id = n.actor_id)
         UNION ALL
         SELECT *, 0, NULL FROM ({} LIMIT {})
         ORDER BY created_at DESC, number DESC",
        news::ENTRIES,
        news::MAX_ENTRIES,
        targets = targets(&format!(
            "SELECT target_id FROM news UNION ALL {}",
            news::ABOUT
        ))
    )))
    .bind(member)
    .fetch_all(conn)
    .await?)
}

async fn read_one(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    Query(seen): Query<Seen>,
) -> Res<StatusCode> {
    let member = user.0.user_id.as_str();
    let mut conn = gesso_db::turn(&state.pool).await?;
    let result = sqlx::query(
        "UPDATE editorial_notifications
         SET read_at = coalesce(read_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         WHERE recipient_id = ? AND id = ?",
    )
    .bind(member)
    .bind(&id)
    .execute(&mut *conn)
    .await
    .map_err(DbError::from)?;
    if result.rows_affected() == 0
        && !news::read(&mut conn, member, Some(&id), seen.guests).await?
        && !connections::read(&mut conn, member, Some(&id), None).await?
    {
        return Err(ApiError::not_found().into());
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn read_all(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(seen): Query<Seen>,
) -> Res<StatusCode> {
    let member = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    sqlx::query(
        "UPDATE editorial_notifications SET read_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE recipient_id = ?1 AND read_at IS NULL AND (?2 IS NULL OR created_at <= ?2)",
    )
    .bind(member)
    .bind(&seen.at)
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    news::read(&mut tx, member, None, seen.guests).await?;
    connections::read(&mut tx, member, None, seen.at.as_deref()).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
