use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{new_id, validate_id, Node};
use gesso_db::{pages, DbError};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::collections::HashMap;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/pages/{page}/comments", get(comments).post(create))
        .route("/pages/{page}/comments/{thread}", post(set_status))
        .route("/pages/{page}/comments/{thread}/replies", post(reply))
        .route("/sites/{site}/inbox", get(inbox))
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
    page_id: String,
    node_id: Option<String>,
    status: String,
    created_at: String,
    resolved_at: Option<String>,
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
    body: String,
    created_at: String,
}

#[derive(Serialize)]
struct Threads {
    threads: Vec<Thread>,
}

async fn load_threads(
    conn: &mut SqliteConnection,
    page: &str,
    thread: Option<&str>,
) -> Res<Vec<Thread>> {
    let mut threads: Vec<Thread> = sqlx::query_as(
        "SELECT id, page_id, node_id, created_at, resolved_at,
          CASE WHEN resolved_at IS NULL THEN 'open' ELSE 'resolved' END AS status
         FROM page_comment_threads WHERE page_id = ? AND (? IS NULL OR id = ?)
         ORDER BY created_at, id",
    )
    .bind(page)
    .bind(thread)
    .bind(thread)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let messages: Vec<Message> = sqlx::query_as(
        "SELECT m.id, m.thread_id, m.author_id, coalesce(u.display_name, u.name) AS author_name, m.body, m.created_at
         FROM page_comment_threads t JOIN page_comment_messages m ON m.thread_id = t.id
         LEFT JOIN users u ON u.id = m.author_id
         WHERE t.page_id = ? AND (? IS NULL OR t.id = ?) ORDER BY m.sequence",
    )
    .bind(page)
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

async fn load_thread(conn: &mut SqliteConnection, page: &str, thread: &str) -> Res<Thread> {
    load_threads(conn, page, Some(thread))
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found().into())
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| ApiError::not_found().into())
}

async fn comments(State(state): State<AppState>, Path(page): Path<String>) -> Res<Json<Threads>> {
    check_id(&page)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?)")
        .bind(&page)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if !exists {
        return Err(ApiError::not_found().into());
    }
    let threads = load_threads(&mut tx, &page, None).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Threads { threads }))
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

fn check_body(body: &str) -> Res<()> {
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

fn has_node(node: &Node, id: &str) -> bool {
    node.id == id || node.children.iter().any(|child| has_node(child, id))
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(page): Path<String>,
    Wire(input): Wire<NewThread>,
) -> Res<Json<Thread>> {
    check_id(&page)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let draft = pages::get_in(&mut tx, &page)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if input
        .node_id
        .as_ref()
        .is_some_and(|id| !has_node(&draft.tree, id))
    {
        return Err(Fail::field(
            "nodeId",
            "This element is no longer on the page.",
        ));
    }
    let thread = new_id();
    sqlx::query("INSERT INTO page_comment_threads (id, page_id, node_id) VALUES (?, ?, ?)")
        .bind(&thread)
        .bind(&page)
        .bind(input.node_id)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    insert_message(&mut tx, &thread, &user.0.user_id, &input.body).await?;
    notify(
        &mut tx,
        &page,
        &user.0.user_id,
        "comment",
        Some(&thread),
        None,
    )
    .await?;
    let result = load_thread(&mut tx, &page, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(result))
}

async fn insert_message(
    conn: &mut SqliteConnection,
    thread: &str,
    author: &str,
    body: &str,
) -> Res<()> {
    sqlx::query(
        "INSERT INTO page_comment_messages (id, thread_id, author_id, body) VALUES (?, ?, ?, ?)",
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
    Path((page, thread)): Path<(String, String)>,
    Wire(input): Wire<Reply>,
) -> Res<Json<Thread>> {
    check_id(&page)?;
    check_id(&thread)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let resolved_at: Option<String> = sqlx::query_scalar(
        "SELECT resolved_at FROM page_comment_threads WHERE page_id = ? AND id = ?",
    )
    .bind(&page)
    .bind(&thread)
    .fetch_optional(&mut *tx)
    .await
    .map_err(DbError::from)?
    .ok_or_else(ApiError::not_found)?;
    if resolved_at.is_some() {
        return Err(ApiError::conflict("Reopen the thread before replying.").into());
    }
    insert_message(&mut tx, &thread, &user.0.user_id, &input.body).await?;
    notify(
        &mut tx,
        &page,
        &user.0.user_id,
        "reply",
        Some(&thread),
        None,
    )
    .await?;
    let result = load_thread(&mut tx, &page, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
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
    Path((page, thread)): Path<(String, String)>,
    Wire(input): Wire<StatusChange>,
) -> Res<Json<Thread>> {
    check_id(&page)?;
    check_id(&thread)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let (query, kind) = match input.action {
        Action::Resolve => (
            "UPDATE page_comment_threads SET resolved_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE page_id = ? AND id = ? AND resolved_at IS NULL",
            "resolved",
        ),
        Action::Reopen => (
            "UPDATE page_comment_threads SET resolved_at = NULL
             WHERE page_id = ? AND id = ? AND resolved_at IS NOT NULL",
            "reopened",
        ),
    };
    let changed = sqlx::query(query)
        .bind(&page)
        .bind(&thread)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if changed.rows_affected() > 0 {
        notify(&mut tx, &page, &user.0.user_id, kind, Some(&thread), None).await?;
    }
    let result = load_thread(&mut tx, &page, &thread).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(result))
}

/// Fan out a single event to eligible editors other than its actor.
pub(crate) async fn notify(
    conn: &mut SqliteConnection,
    page: &str,
    actor: &str,
    kind: &str,
    thread: Option<&str>,
    recipient: Option<&str>,
) -> Res<()> {
    sqlx::query(
        "INSERT INTO editorial_notifications (recipient_id, actor_id, kind, page_id, thread_id)
         SELECT id, ?, ?, ?, ? FROM users
         WHERE id != ? AND role IN ('editor', 'owner') AND (? IS NULL OR id = ?)",
    )
    .bind(actor)
    .bind(kind)
    .bind(page)
    .bind(thread)
    .bind(actor)
    .bind(recipient)
    .bind(recipient)
    .execute(conn)
    .await
    .map_err(DbError::from)?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct InboxComment {
    id: String,
    page_id: String,
    page_title: String,
    node_id: Option<String>,
    body: String,
    author_name: Option<String>,
    created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct InboxReview {
    page_id: String,
    page_title: String,
    status: String,
    note: String,
}

#[derive(Serialize)]
struct Inbox {
    comments: Vec<InboxComment>,
    reviews: Vec<InboxReview>,
}

async fn inbox(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Inbox>> {
    if !user.0.role.can_edit() {
        return Err(ApiError::forbidden("Editorial inbox requires an editor role.").into());
    }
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
    let comments = sqlx::query_as(
        "SELECT t.id, p.id AS page_id, p.title AS page_title, t.node_id, t.created_at,
          m.body, coalesce(u.display_name, u.name) AS author_name
         FROM pages p JOIN page_comment_threads t ON t.page_id = p.id
         JOIN page_comment_messages m ON m.sequence = (
             SELECT sequence FROM page_comment_messages WHERE thread_id = t.id ORDER BY sequence LIMIT 1
         )
         LEFT JOIN users u ON u.id = m.author_id
         WHERE p.site_id = ? AND t.resolved_at IS NULL
         ORDER BY t.created_at DESC, t.id DESC",
    )
    .bind(&site).fetch_all(&mut *tx).await.map_err(DbError::from)?;
    let reviews = sqlx::query_as(
        "SELECT p.id AS page_id, p.title AS page_title, a.status, a.note
         FROM pages p JOIN page_approvals a ON a.page_id = p.id
         WHERE p.site_id = ? AND a.status IN ('in_review', 'changes_requested')
         ORDER BY p.updated_at DESC, p.id DESC",
    )
    .bind(&site)
    .fetch_all(&mut *tx)
    .await
    .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Inbox { comments, reviews }))
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Notification {
    id: String,
    kind: String,
    site_id: String,
    page_id: String,
    page_title: String,
    thread_id: Option<String>,
    actor_name: Option<String>,
    created_at: String,
    read_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Notifications {
    unread_count: i64,
    notifications: Vec<Notification>,
}

async fn notifications(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Notifications>> {
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let unread_count = sqlx::query_scalar(
        "SELECT count(*) FROM editorial_notifications WHERE recipient_id = ? AND read_at IS NULL",
    )
    .bind(&user.0.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let notifications = sqlx::query_as(
        "SELECT n.id, n.kind, p.site_id, n.page_id, p.title AS page_title, n.thread_id,
          coalesce(u.display_name, u.name) AS actor_name, n.created_at, n.read_at
         FROM editorial_notifications n JOIN pages p ON p.id = n.page_id
         LEFT JOIN users u ON u.id = n.actor_id
         WHERE n.recipient_id = ?
         ORDER BY n.created_at DESC, n.rowid DESC LIMIT 100",
    )
    .bind(&user.0.user_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Notifications {
        unread_count,
        notifications,
    }))
}

async fn read_one(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let result = sqlx::query(
        "UPDATE editorial_notifications SET read_at = coalesce(read_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         WHERE recipient_id = ? AND id = ?",
    )
    .bind(&user.0.user_id).bind(id).execute(&state.pool).await.map_err(DbError::from)?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found().into());
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn read_all(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<StatusCode> {
    sqlx::query(
        "UPDATE editorial_notifications SET read_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE recipient_id = ? AND read_at IS NULL",
    )
    .bind(&user.0.user_id)
    .execute(&state.pool)
    .await
    .map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
