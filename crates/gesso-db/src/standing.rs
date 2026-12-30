//! Where a page or an item stands: what visitors see of it, and what waits.
//!
//! This is the only place that decides it. The bar of an editor, the lists,
//! Home and the calendar all get the same answer, in the same form.

use crate::DbError;
use gesso_core::content::{Target, TargetKind};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

/// SQL that is true when the draft of the page `p` says something else than
/// what visitors see. Every write to a draft sets `updated_at`, so most rows
/// are settled without reading their content.
macro_rules! page_changed {
    () => {
        "(p.published_at IS NOT NULL AND p.updated_at >= p.published_at
          AND (p.slug, p.title, p.seo_json, p.tree_json) IS NOT
              (p.published_slug, p.published_title, p.published_seo_json, p.published_tree_json))"
    };
}
/// [`page_changed`] for the item `i`.
macro_rules! item_changed {
    () => {
        "(i.published_at IS NOT NULL AND i.updated_at >= i.published_at
          AND (i.slug, i.seo_json, i.data_json) IS NOT
              (i.published_slug, i.published_seo_json, i.published_data_json))"
    };
}
/// SQL for the ids of all pages outside the trash whose draft says something
/// else. The index has exactly them, so this reads no content.
macro_rules! changed_pages {
    () => {
        concat!(
            "SELECT p.id FROM pages p INDEXED BY pages_changed WHERE p.deleted_at IS NULL AND ",
            crate::standing::page_changed!()
        )
    };
}
/// [`changed_pages`] for items. A condition on `i.collection_id` can follow.
macro_rules! changed_items {
    () => {
        concat!(
            "SELECT i.id FROM items i INDEXED BY items_changed WHERE i.deleted_at IS NULL AND ",
            crate::standing::item_changed!()
        )
    };
}

/// The ids of everything that says something else than what visitors see.
pub(crate) const WAITING: &str = concat!(
    "SELECT id FROM pages WHERE deleted_at IS NULL AND published_at IS NULL
     UNION ALL SELECT id FROM items WHERE deleted_at IS NULL AND published_at IS NULL
     UNION ALL ",
    changed_pages!(),
    " UNION ALL ",
    changed_items!()
);

/// Everything of the site `?1` that waits in that way, as `id`, and as `draft`
/// whether visitors see nothing of it. Each part finds its rows in an index, so
/// this costs by what waits there.
pub const WAITING_HERE: &str = concat!(
    "SELECT p.id, 1 AS draft FROM pages p INDEXED BY pages_not_online
     WHERE p.site_id = ?1 AND p.deleted_at IS NULL AND p.published_at IS NULL
     UNION ALL SELECT i.id, 1 FROM collections c CROSS JOIN items i INDEXED BY items_state_idx
         ON i.collection_id = c.id
     WHERE c.site_id = ?1 AND i.deleted_at IS NULL AND i.published_at IS NULL
     UNION ALL SELECT p.id, 0 FROM pages p INDEXED BY pages_changed
     WHERE p.site_id = ?1 AND p.deleted_at IS NULL AND ",
    page_changed!(),
    " UNION ALL SELECT i.id, 0 FROM collections c CROSS JOIN items i INDEXED BY items_changed
         ON i.collection_id = c.id
     WHERE c.site_id = ?1 AND i.deleted_at IS NULL AND ",
    item_changed!()
);

/// Columns of a [`Standing`] for the row `$t`, with the joins of
/// [`standing_joins`].
macro_rules! standing_columns {
    ($t:literal, $changed:expr) => {
        concat!(
            $t,
            ".published_at IS NOT NULL AS public,
             CASE WHEN s.publish_at IS NOT NULL THEN 'planned' WHEN ",
            $changed,
            " THEN 'changes' ELSE 'none' END AS pending,
             s.publish_at AS goes_live_at,
             s.snapshot_json IS NOT NULL AND s.revision IS NOT ",
            $t,
            ".revision AS older_plan,
             CASE WHEN a.status = 'approved' AND s.publish_at IS NULL AND ",
            $t,
            ".published_at IS NOT NULL AND NOT ",
            $changed,
            " THEN NULL ELSE a.status END AS review,
             n.agent AS unread_by,
             (SELECT e.end_at FROM end_dates e WHERE e.target_id = ",
            $t,
            ".id AND e.status = 'pending') AS ends_at,
             s.release_id AS release_id"
        )
    };
}
macro_rules! standing_joins {
    ($t:literal) => {
        concat!(
            " LEFT JOIN schedules s ON s.target_id = ",
            $t,
            ".id AND s.status = 'pending'
              LEFT JOIN approvals a ON a.target_id = ",
            $t,
            ".id AND a.status <> 'draft'
              LEFT JOIN unread_drafts n ON n.target_id = ",
            $t,
            ".id "
        )
    };
}
/// SQL for the ids of all drafts that somebody approved, that say something
/// else than what visitors see and that nobody has planned: they wait for
/// whoever may publish.
macro_rules! ready {
    () => {
        concat!(
            "SELECT o.target_id FROM approvals o WHERE o.ready = 1
               AND o.target_id NOT IN (SELECT target_id FROM schedules WHERE status = 'pending')
               AND (EXISTS (SELECT 1 FROM pages p WHERE p.id = o.target_id AND p.deleted_at IS NULL
                      AND (p.published_at IS NULL OR ",
            crate::standing::page_changed!(),
            ")) OR EXISTS (SELECT 1 FROM items i WHERE i.id = o.target_id AND i.deleted_at IS NULL
                      AND (i.published_at IS NULL OR ",
            crate::standing::item_changed!(),
            ")))"
        )
    };
}
pub const READY: &str = ready!();
pub(crate) use ready;
pub(crate) use {
    changed_items, changed_pages, item_changed, page_changed, standing_columns, standing_joins,
};

/// What the next publish would bring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Pending {
    /// Nothing: visitors see the draft, or it is only a draft.
    #[default]
    None,
    /// The draft and what visitors see differ.
    Changes,
    /// It goes live at a time that somebody chose.
    Planned,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    /// Visitors see it, in whatever version.
    pub public: bool,
    pub pending: Pending,
    pub goes_live_at: Option<String>,
    /// What goes live then is the text that was planned, and the draft says
    /// something else by now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub older_plan: bool,
    /// `in_review`, `changes_requested` or `approved`. Never instead of the
    /// others: a page that waits for a review can be live.
    pub review: Option<String>,
    /// The agent that made this draft, while no person has read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread_by: Option<String>,
    /// The day it goes offline by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    /// The release that its plan belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
}

/// The first pages of a site by address, with their title and where they stand.
pub async fn pages_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    limit: i64,
) -> Result<Vec<(String, String, Standing)>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        slug: String,
        title: String,
        #[sqlx(flatten)]
        standing: Standing,
    }
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT p.slug, p.title, ",
        standing_columns!("p", page_changed!()),
        " FROM pages p",
        standing_joins!("p"),
        "WHERE p.site_id = ? AND p.deleted_at IS NULL AND p.page_kind = 'page'
         ORDER BY p.slug, p.id LIMIT ?"
    ))
    .bind(site_id)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    let rows = rows.into_iter();
    Ok(rows.map(|r| (r.slug, r.title, r.standing)).collect())
}

/// `None` when it does not exist.
pub async fn of(conn: &mut SqliteConnection, target: &Target) -> Result<Option<Standing>, DbError> {
    let sql = match target.kind {
        TargetKind::Page => concat!(
            "SELECT ",
            standing_columns!("p", page_changed!()),
            " FROM pages p",
            standing_joins!("p"),
            "WHERE p.id = ?"
        ),
        TargetKind::Item => concat!(
            "SELECT ",
            standing_columns!("i", item_changed!()),
            " FROM items i",
            standing_joins!("i"),
            "WHERE i.id = ?"
        ),
    };
    Ok(sqlx::query_as(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?)
}

/// Whether visitors see exactly what the draft says.
pub async fn settled_in(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM pages p WHERE p.id = ?1 AND p.published_at IS NOT NULL AND NOT ",
        page_changed!(),
        " UNION ALL SELECT 1 FROM items i WHERE i.id = ?1 AND i.published_at IS NOT NULL AND NOT ",
        item_changed!(),
        ")"
    ))
    .bind(&target.id)
    .fetch_one(conn)
    .await?)
}
