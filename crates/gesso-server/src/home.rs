//! What a person finds on the first screen: their drafts, what waits for them,
//! and what goes live next. The bell shows the same list of what waits.

use crate::auth::AuthUser;
use crate::collaboration::{app_kind, Seen};
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use crate::reviews;
use crate::share::news;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, Target, TargetKind};
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::dashboard::Entered;
use gesso_db::own_roles::{self, About, Within};
use gesso_db::standing::{self, Pending, Standing, READY, WAITING_HERE};
use gesso_db::targets::targets;
use gesso_db::{change_sets, connections, translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, SqliteConnection};

/// Most of the own drafts and planned things on the first screen.
const FEW: usize = 6;
/// Nobody works through more than this in one go.
const MOST: usize = 100;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/home", get(home))
        .route("/sites/{site}/desk", get(desk))
}

fn target_of(about: &Entered) -> Target {
    let kind = match about.kind.as_str() {
        "item" => TargetKind::Item,
        _ => TargetKind::Page,
    };
    Target {
        kind,
        id: about.id.clone(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Work {
    /// `page`, `item`, or `part` for a shared part.
    kind: String,
    id: String,
    collection_id: Option<String>,
    title: String,
    /// When it was edited last, or when it goes live.
    at: i64,
    standing: Standing,
    /// What its language is called, on a site with several: two pages can have
    /// the same title.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
}

#[derive(Serialize)]
struct Home {
    drafts: Vec<Work>,
    next: Vec<Work>,
    /// What head office planned for many locations, the next ones first.
    many: Vec<serde_json::Value>,
    /// A newer Gesso, for those who look after the server, where an owner lets
    /// it look for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<crate::host::updates::News>,
    /// For them as well: that new work is in no backup.
    #[serde(skip_serializing_if = "Option::is_none")]
    backup: Option<crate::backup::nightly::Notice>,
}

#[derive(sqlx::FromRow)]
struct Found {
    #[sqlx(flatten)]
    about: Entered,
    at: i64,
}

/// SQL that is true when `a.target_id` is on the site `?1` and not in the trash.
const HERE: &str = "(EXISTS (SELECT 1 FROM pages p
         WHERE p.id = a.target_id AND p.site_id = ?1 AND p.deleted_at IS NULL)
     OR EXISTS (SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE i.id = a.target_id AND c.site_id = ?1 AND i.deleted_at IS NULL))";

/// The first pages and items by a query for `target_id` and `at`, which looks at
/// the site `?1` only. What they are called is only read of those: somebody can
/// have thousands of drafts.
async fn find(
    conn: &mut SqliteConnection,
    from: &str,
    order: &str,
    reach: &Reach,
    (site, person, most): (&str, &str, usize),
) -> Result<Vec<Found>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH found AS ({from}), shown AS (
             SELECT a.target_id, a.at FROM found a WHERE {inside}
             ORDER BY {order}, a.target_id LIMIT {most}
         ), targets AS ({targets})
         SELECT iif(EXISTS (SELECT 1 FROM pages p WHERE p.id = t.id AND p.page_kind = 'part'),
                    'part', t.kind) AS kind, t.id, t.collection_id, t.title, a.at
         FROM shown a JOIN targets t ON t.id = a.target_id ORDER BY {order}, t.id",
        inside = reach.targets("a.target_id"),
        targets = targets("SELECT target_id FROM shown")
    )))
    .bind(site)
    .bind(person)
    .fetch_all(conn)
    .await?)
}

#[derive(Deserialize)]
struct Asked {
    /// Every draft instead of the latest few.
    #[serde(default)]
    all: bool,
}

async fn home(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(asked): Query<Asked>,
) -> Res<Json<Home>> {
    validate_id(&site).map_err(|_| ApiError::not_found())?;
    let looks_after = user.0.access().can(Permission::ManageSettings);
    // Before this takes a connection: it takes one of its own, and as many people
    // as there are connections would wait for each other.
    let backup = match looks_after {
        true => crate::backup::nightly::notice(&state).await?,
        false => None,
    };
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let reach = user.0.reach();
    let most = if asked.all { MOST } else { FEW };
    // From what waits to its authors: whatever anybody ever made has some, also
    // when it went online long ago. Who made it, and the words of blocks that were
    // taken out, stay noted for good and say nothing about the changes to what is
    // online. What is planned stands in `next`.
    let edited = find(
        &mut conn,
        &format!(
            "SELECT a.target_id, max(h.value ->> 'at') AS at
             FROM ({WAITING_HERE}) w CROSS JOIN text_authors a ON a.target_id = w.id, json_each(a.who_json) h
             WHERE a.seen = 0 AND h.value ->> 'user_id' = ?2 AND h.value ->> 'past' IS NULL
               AND (w.draft OR a.field NOT IN ('$made', '$words'))
               AND w.id NOT IN (SELECT target_id FROM schedules WHERE status = 'pending')
             GROUP BY a.target_id"
        ),
        "a.at DESC",
        &reach,
        (&site, &user.0.user_id, most),
    )
    .await?;
    let due = find(
        &mut conn,
        &format!(
            "SELECT a.target_id, a.due_at AS at FROM schedules a
             WHERE a.status = 'pending' AND ?2 <> '' AND {HERE}"
        ),
        "a.at",
        &reach,
        (&site, &user.0.user_id, FEW),
    )
    .await?;
    let mut out = Home {
        drafts: Vec::new(),
        next: Vec::new(),
        many: Vec::new(),
        update: None,
        backup,
    };
    if looks_after {
        let news = crate::host::updates::news(&mut *conn).await?;
        out.update = news.filter(|news| news.newer.is_some());
    }
    for row in edited {
        let Some(standing) = standing::of(&mut conn, &target_of(&row.about)).await? else {
            continue;
        };
        // Somebody may have published it a moment ago.
        let open = !standing.public || standing.pending == Pending::Changes;
        if open && standing.pending != Pending::Planned {
            out.drafts.push(work(row.about, row.at, standing));
        }
    }
    for row in due {
        if let Some(standing) = standing::of(&mut conn, &target_of(&row.about)).await? {
            out.next.push(work(row.about, row.at, standing));
        }
    }
    let ids = out.drafts.iter().chain(&out.next).map(|work| &*work.id);
    let languages = translations::names_of(&mut conn, &site, ids).await?;
    for work in out.drafts.iter_mut().chain(&mut out.next) {
        work.language = languages.get(&work.id).cloned();
    }
    if !reach.is_limited() {
        let ahead = (gesso_db::now_ms(), i64::MAX);
        out.many = crate::locations::planned_in(&mut conn, &site, ahead).await?;
        out.many
            .extend(crate::brand::planned_in(&mut conn, &site, ahead).await?);
        out.many.retain(|one| one["what"] == "start");
        out.many.sort_by_key(|one| one["at"].as_i64());
        out.many.truncate(FEW);
    }
    Ok(Json(out))
}

fn work(about: Entered, at: i64, standing: Standing) -> Work {
    Work {
        kind: about.kind,
        id: about.id,
        collection_id: about.collection_id,
        title: about.title,
        at,
        standing,
        language: None,
    }
}

/// One thing that waits for the person who asks.
#[derive(Default, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Waiting {
    /// `review`, `changes`, `ready` for what is approved and nobody has
    /// published, `request`,
    /// `request_back` for one that came back, `unread`, `suggestion` of an app,
    /// `suggested` by a person, `location_request` of somebody who works for a
    /// location, or the kind of a notification.
    pub kind: String,
    /// Of the notification, which is marked as read, or of the request.
    pub id: String,
    pub page_id: Option<String>,
    pub item_id: Option<String>,
    pub collection_id: Option<String>,
    pub thread_id: Option<String>,
    pub review_id: Option<String>,
    #[sqlx(default)]
    pub release_id: Option<String>,
    /// The day a review is needed by.
    #[sqlx(default)]
    pub due_on: Option<String>,
    pub title: String,
    pub by: Option<String>,
    pub note: String,
    pub at: i64,
    /// Somebody with a preview link wrote it, under a name nobody has checked.
    #[sqlx(default)]
    pub guest: bool,
    /// How many comments of guests on this draft are new: the row is about the
    /// last one. Of a suggestion, how many changes wait in it.
    #[sqlx(default)]
    pub count: i64,
    /// What the language of the page or the item is called, on a site with several.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl Waiting {
    fn about(&self) -> Option<&str> {
        self.page_id.as_deref().or(self.item_id.as_deref())
    }
}

#[derive(Serialize)]
struct Messages {
    forms: i64,
    unread: i64,
}

/// What stands around every screen: the bell, the entry for messages and the
/// way to the site.
#[derive(Serialize)]
struct Desk {
    waiting: Vec<Waiting>,
    /// News that are not in the list. They move up as others are read.
    more: i64,
    /// How far the list goes, for marking it as read.
    seen: Seen,
    /// Conversations of the site that nobody has settled.
    comments: i64,
    messages: Messages,
    /// Where visitors find the site. Nothing until a page is online.
    url: Option<String>,
    /// They find other pages there, or entries that have pages of their own, and
    /// nothing at the address of the site.
    #[serde(rename = "homeWaits")]
    home_waits: bool,
    /// Only this computer can open it.
    #[serde(rename = "onlyHere", skip_serializing_if = "std::ops::Not::not")]
    only_here: bool,
    /// The site has more than one language.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    languages: bool,
    /// Only while the brand network is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    brand: Option<crate::brand::Side>,
    /// Whether this person has other installations to look after.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    installations: bool,
}

/// The start of the last thing that somebody wrote in a thread. Home shows one
/// or two lines of it.
macro_rules! words {
    ($thread:literal, $who:literal) => {
        concat!(
            "(SELECT substr(w.body, 1, 200) FROM comment_messages w WHERE w.thread_id = ",
            $thread,
            " AND ",
            $who,
            " ORDER BY w.sequence DESC LIMIT 1)"
        )
    };
}

/// Told by the task itself, which stays until it is done.
const TASKS: &str =
    "'review_submitted', 'review_withdrawn', 'changes_requested', 'request_submitted',
     'release_submitted', 'release_changes_requested', 'suggested'";

/// They go online with their release.
const WITH_A_RELEASE: &str = "SELECT e.target_id FROM release_entries e JOIN releases r
     ON r.id = e.release_id WHERE r.state IN ('open', 'planned')";

/// What apps suggest and nobody has decided about, one row each. Their drafts
/// are in there, and not a second time by themselves.
macro_rules! suggested {
    () => {
        "SELECT id FROM change_sets
         WHERE site_id = ?1 AND state = 'open' AND (connection_id IS NOT NULL OR by_person = 1)
          AND expires_at > ?6"
    };
}

/// SQL that is true when the person `?3` was asked for the review of `$about`:
/// by name, or because nobody was who may still approve.
macro_rules! asked {
    ($about:literal) => {
        concat!(
            "(NOT EXISTS (SELECT 1 FROM asked_reviewers w
                WHERE w.user_id IN (SELECT value FROM json_each(?7)) AND w.about = ",
            $about,
            ") OR EXISTS (SELECT 1 FROM asked_reviewers w WHERE w.about = ",
            $about,
            " AND w.user_id = ?3))"
        )
    };
}

/// Reviews, answers, suggestions and drafts of agents that wait for this
/// person, and what happened that they have not read yet.
async fn waiting(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<Vec<Waiting>, DbError> {
    let person = &user.0.user_id;
    let reach = user.0.reach();
    let approve = own_roles::holding_in(conn, Some(Permission::Approve), About::Any).await?;
    let news = format!(
        "SELECT *, rowid AS made FROM editorial_notifications
         WHERE recipient_id = ?3 AND read_at IS NULL AND kind NOT IN ({TASKS})
           AND (review_id IS NULL OR kind NOT IN ('request_declined', 'request_stale')
                OR review_id NOT IN (SELECT id FROM review_requests WHERE came_back = 1))
           AND NOT (?8 AND (kind = 'release_approved' OR (kind = 'review_approved'
               AND target_id NOT IN (SELECT target_id FROM schedules WHERE status = 'pending')
               AND target_id NOT IN ({WITH_A_RELEASE}))))"
    );
    let open = format!(
        "SELECT * FROM approvals WHERE status IN ('in_review', 'changes_requested')
         UNION ALL SELECT * FROM approvals WHERE ?8 AND target_id IN ({READY})
           AND target_id NOT IN ({WITH_A_RELEASE})"
    );
    let targets = targets(
        "SELECT target_id FROM open UNION ALL SELECT target_id FROM unread_drafts
         UNION ALL SELECT target_id FROM news",
    );
    let mut out: Vec<Waiting> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH open AS ({open}), news AS ({news}), targets AS ({targets})
         SELECT CASE a.status WHEN 'in_review' THEN 'review' WHEN 'approved' THEN 'ready' ELSE 'changes' END AS kind,
          a.target_id AS id,
          iif(t.kind = 'page', t.id, NULL) AS page_id, iif(t.kind = 'item', t.id, NULL) AS item_id,
          t.collection_id, NULL AS thread_id, NULL AS review_id, t.title,
          coalesce(u.display_name, u.name) AS by, a.note, coalesce(h.at, t.updated_at) AS at, 0 AS made,
          NULL AS release_id, a.due_on
         FROM open a JOIN targets t ON t.id = a.target_id
         LEFT JOIN review_history h ON h.id = (
             SELECT max(id) FROM review_history WHERE target_id = a.target_id
             AND action = CASE a.status WHEN 'in_review' THEN 'submitted' ELSE a.status END
         )
         LEFT JOIN users u ON u.id = CASE a.status WHEN 'in_review' THEN a.submitted_by ELSE a.reviewed_by END
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL AND {inside}
           AND a.target_id NOT IN (SELECT e.target_id FROM release_entries e
               JOIN releases r ON r.id = e.release_id
               WHERE r.review IN ('in_review', 'changes_requested') AND r.state IN ('open', 'planned'))
           AND ((a.status = 'in_review' AND ?2 AND a.submitted_by IS NOT ?3 AND {me_asked})
             OR a.status = 'approved'
             OR (a.status = 'changes_requested' AND a.submitted_by = ?3))
         UNION ALL
         SELECT CASE a.review WHEN 'in_review' THEN 'release_review' WHEN 'approved' THEN 'release_ready' ELSE 'release_changes' END, a.id, NULL, NULL,
          NULL, NULL, NULL, a.name, coalesce(u.display_name, u.name), a.review_note, a.updated_at, 0,
          a.id, a.due_on
         FROM releases a LEFT JOIN users u
          ON u.id = iif(a.review = 'in_review', a.submitted_by, a.reviewed_by)
         WHERE a.site_id = ?1 AND a.state IN ('open', 'planned') AND {all}
           AND ((a.review = 'in_review' AND ?2 AND a.submitted_by IS NOT ?3 AND {release_asks_me})
             OR (a.review = 'approved' AND a.state = 'open' AND ?8)
             OR (a.review = 'changes_requested' AND a.submitted_by = ?3))
         UNION ALL
         SELECT 'unread', t.id, iif(t.kind = 'page', t.id, NULL), iif(t.kind = 'item', t.id, NULL),
          t.collection_id, NULL, NULL, t.title, d.agent, '', d.at, 0, NULL, NULL
         FROM unread_drafts d JOIN targets t ON t.id = d.target_id
         LEFT JOIN change_sets s ON s.id = d.unread_from
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL AND {inside} AND ?4 AND d.unread_from NOT IN ({suggested})
          AND (s.connection_id IS NOT NULL OR coalesce(s.user_id, ?3) = ?3)
         UNION ALL
         SELECT iif(s.by_person = 1, 'suggested', 'suggestion'), s.id, NULL, NULL, NULL, NULL, NULL, s.note, s.app, '', s.updated_at, 0, NULL, NULL
         FROM change_sets s WHERE ?4 AND s.id IN ({suggested}) AND {sets}
         UNION ALL
         SELECT n.kind, n.id, iif(t.kind = 'page', t.id, NULL), iif(t.kind = 'item', t.id, NULL),
          t.collection_id, n.thread_id, n.review_id, coalesce(t.title, r.title, e.name),
          coalesce(u.display_name, u.name),
          iif(?5 AND n.kind IN ('comment', 'reply', 'mention'), coalesce({said}, ''), n.detail),
          CAST(round(unixepoch(n.created_at, 'subsec') * 1000) AS INTEGER), n.made, n.release_id, NULL
         FROM news n LEFT JOIN targets t ON t.id = n.target_id
         LEFT JOIN review_requests r ON r.id = n.review_id
         LEFT JOIN releases e ON e.id = n.release_id
         LEFT JOIN users u ON u.id = n.actor_id
         LEFT JOIN comment_threads c ON c.id = n.thread_id
         WHERE coalesce(t.site_id, r.site_id, e.site_id) = ?1 AND t.deleted_at IS NULL
           AND ({inside} OR (t.id IS NULL AND r.id IS NOT NULL AND {asked})
                OR (t.id IS NULL AND e.id IS NOT NULL AND {all}))
           AND NOT (n.kind IN ('comment', 'reply', 'mention') AND c.resolved_at IS NOT NULL)
         ORDER BY at DESC, made DESC LIMIT {MOST}",
        me_asked = asked!("a.target_id"),
        release_asks_me = asked!("a.id"),
        inside = reach.targets("t.id"),
        sets = reach.change_sets("s"),
        asked = reach.requests("r"),
        all = i32::from(!reach.is_limited()),
        said = words!("n.thread_id", "w.author_id = n.actor_id"),
        suggested = suggested!()
    )))
    .bind(site)
    .bind(user.can(Permission::Approve))
    .bind(person)
    .bind(user.can(Permission::Edit))
    .bind(user.can(Permission::Comment))
    .bind(gesso_db::now_ms())
    .bind(json!(approve).to_string())
    .bind(user.can(Permission::Publish))
    .fetch_all(&mut *conn)
    .await?;
    for row in out
        .iter_mut()
        .filter(|row| row.kind == "suggestion" || row.kind == "suggested")
    {
        row.count = change_sets::size_in(conn, &row.id).await?;
    }
    out.extend(reviews::came_back(conn, site, user).await?);
    if user.can(Permission::Approve) {
        out.extend(reviews::to_decide(conn, site, user).await?);
    }
    out.sort_by_key(|row| std::cmp::Reverse(row.at));
    out.truncate(MOST);
    Ok(out)
}

/// What guests wrote and the apps of this person, beside what the team did: one
/// row for each draft, so that nobody with a link can bury the rest. Returns
/// how much of it is left out and how far it all goes.
async fn from_outside(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
    out: &mut Vec<Waiting>,
) -> Result<(i64, Seen), DbError> {
    #[derive(sqlx::FromRow)]
    struct Wrote {
        #[sqlx(flatten)]
        row: Waiting,
        total: i64,
    }
    let member = &user.0.user_id;
    let guests: Vec<Wrote> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({})
         SELECT kind, id, page_id, item_id, collection_id, thread_id, review_id,
          page_title AS title, actor_name AS by,
          iif(?3, coalesce({}, ''), '') AS note,
          CAST(round(unixepoch(created_at, 'subsec') * 1000) AS INTEGER) AS at,
          guest, count, count(*) OVER () AS total
         FROM ({}) e WHERE site_id = ?2 AND read_at IS NULL
          AND id NOT IN (SELECT id FROM targets WHERE deleted_at IS NOT NULL) AND {}
         ORDER BY created_at DESC LIMIT {}",
        targets(news::ABOUT),
        words!("e.thread_id", "w.guest_name IS NOT NULL"),
        news::ENTRIES,
        user.0.reach().targets("coalesce(e.page_id, e.item_id)"),
        news::MAX_ENTRIES
    )))
    .bind(member)
    .bind(site)
    .bind(user.can(Permission::Comment))
    .fetch_all(&mut *conn)
    .await?;
    let mut more = guests.first().map_or(0, |one| one.total);
    let apps = connections::notices(conn, member).await?;
    let seen = Seen::now(conn, member, &apps).await?;
    more += connections::unread(conn, member).await?;
    let before = out.len();
    out.extend(guests.into_iter().map(|one| one.row));
    let new = apps.into_iter().filter(|app| app.noticed_at.is_none());
    out.extend(new.map(|app| Waiting {
        kind: app_kind(&app).into(),
        id: app.id,
        title: app.name,
        note: app.host,
        at: app.made_at,
        ..Waiting::default()
    }));
    more -= i64::try_from(out.len() - before).unwrap_or(more);
    out.sort_by_key(|row| std::cmp::Reverse(row.at));
    Ok((more, seen))
}

async fn open_comments(
    conn: &mut SqliteConnection,
    site: &str,
    reach: &Reach,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(AssertSqlSafe(format!(
        "WITH targets AS ({})
         SELECT count(*) FROM comment_threads c JOIN targets t ON t.id = c.target_id
         WHERE c.resolved_at IS NULL AND t.site_id = ? AND t.deleted_at IS NULL AND {}",
        targets("SELECT target_id FROM comment_threads WHERE resolved_at IS NULL"),
        reach.targets("t.id")
    )))
    .bind(site)
    .fetch_one(conn)
    .await?)
}

/// Everybody hears that there are forms, and owners how many messages they have
/// not read: nobody else may read those.
async fn messages(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<Messages, DbError> {
    let forms = sqlx::query_scalar("SELECT count(*) FROM forms WHERE site_id = ?")
        .bind(site)
        .fetch_one(&mut *conn)
        .await?;
    let unread = crate::forms::messages::unread(conn, site, user).await?;
    Ok(Messages { forms, unread })
}

/// The page that visitors of the site meet first. `None` while none is online.
pub(crate) async fn front_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Option<String>, DbError> {
    let front = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ?1 AND slug = '' AND page_kind = 'page'
           AND deleted_at IS NULL AND published_at IS NOT NULL
         UNION ALL
         SELECT id FROM (SELECT id FROM pages INDEXED BY pages_published_slug_idx
             WHERE site_id = ?1 AND page_kind = 'page' AND deleted_at IS NULL
               AND published_at IS NOT NULL ORDER BY published_at, id LIMIT 1)
         LIMIT 1",
    );
    Ok(front.bind(site).fetch_optional(conn).await?)
}

/// Whether the site has a home page that nobody has published.
pub(crate) async fn home_waits_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<bool, DbError> {
    let waits = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ? AND slug = '' AND page_kind = 'page'
           AND deleted_at IS NULL AND published_at IS NULL)",
    );
    Ok(waits.bind(site).fetch_one(conn).await?)
}

/// Whether visitors can open a page of the site other than `page`. It stops at
/// the first one, so it costs the same on every site.
pub(crate) async fn other_page_in(
    conn: &mut SqliteConnection,
    site: &str,
    page: &str,
) -> Result<bool, DbError> {
    let other = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages INDEXED BY pages_published_slug_idx
             WHERE site_id = ? AND page_kind = 'page' AND deleted_at IS NULL
               AND published_at IS NOT NULL AND id <> ?)",
    );
    Ok(other.bind(site).bind(page).fetch_one(conn).await?)
}

/// Whether visitors can open anything of the site: a page, or an item that has
/// a page of its own. Both have the look and the menu around them.
pub(crate) async fn is_public(conn: &mut SqliteConnection, site: &str) -> Result<bool, DbError> {
    Ok(other_page_in(conn, site, "").await?
        || sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM collections c JOIN items i ON i.collection_id = c.id
             WHERE c.site_id = ? AND c.route IS NOT NULL
               AND i.published_at IS NOT NULL AND i.deleted_at IS NULL)",
        )
        .bind(site)
        .fetch_one(conn)
        .await?)
}

async fn desk(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Desk>> {
    validate_id(&site).map_err(|_| ApiError::not_found())?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let mut waiting = waiting(&mut tx, &site, &user).await?;
    waiting.extend(crate::locations::questions_in(&mut tx, &site, &user).await?);
    let (more, seen) = from_outside(&mut tx, &site, &user, &mut waiting).await?;
    let ids = waiting.iter().filter_map(Waiting::about);
    let languages = translations::names_of(&mut tx, &site, ids).await?;
    for row in &mut waiting {
        row.language = row.about().and_then(|id| languages.get(id).cloned());
    }
    let comments = match user.can(Permission::Comment) {
        true => open_comments(&mut tx, &site, &user.0.reach()).await?,
        false => 0,
    };
    let messages = messages(&mut tx, &site, &user).await?;
    let front = front_in(&mut tx, &site).await?;
    let languages = translations::languages_in(&mut tx, &site).await?.several();
    let home_waits = match front {
        Some(_) => home_waits_in(&mut tx, &site).await?,
        None => is_public(&mut tx, &site).await?,
    };
    let brand = crate::brand::side_in(&mut tx, &site).await?;
    let installations = crate::installations::shown_in(&mut tx, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    if brand.is_some() {
        crate::brand::opened(&state, &site).await?;
    }
    let url = match front {
        Some(id) => crate::publish::live_link(&state, &Target::page(&id)).await?,
        None => None,
    };
    let only_here = url.is_some() && crate::publish::only_here(&state, &site).await?;
    Ok(Json(Desk {
        waiting,
        more,
        seen,
        comments,
        messages,
        url,
        home_waits,
        only_here,
        languages,
        brand,
        installations,
    }))
}

#[cfg(test)]
mod tests;
