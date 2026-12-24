//! `get_site`: the first thing an app asks.

use super::tools::{Answer, Call, Hints, Problem, Tool};
use super::words::site as say;
use crate::publish;
use gesso_db::connections::Level;
use gesso_db::{collections, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt::Write;

/// Pages and collections that are listed by name.
const PAGES: i64 = 100;
const COLLECTIONS: usize = 50;
const FIELDS: usize = 30;
/// Characters of a name or title.
const NAME: usize = 120;

pub(super) const TOOL: Tool = Tool {
    name: "get_site",
    title: "Site overview",
    description: "What this site is: name, menu, pages, collections with their fields, and what this connection may do. Use it once at the start.",
    level: Level::Look,
    needs: &[],
    input,
    hints: Hints {
        read_only: true,
        destructive: false,
        open_world: false,
    },
    run: |call| Box::pin(run(call)),
};

fn input() -> Value {
    json!({
        "type": "object",
        "properties": {
            "part": {
                "type": "string",
                "enum": ["overview"],
                "description": "overview (default).",
            },
        },
        "required": [],
        "additionalProperties": false,
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    #[default]
    Overview,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    part: Part,
}

async fn run(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Args = call.args()?;
    match args.part {
        Part::Overview => Ok(Answer::text(overview(&call).await?)),
    }
}

/// A text of the site on one line, in quotes, so that nothing in it can look
/// like a line of the answer.
fn quoted(text: &str) -> String {
    let mut short: String = text.chars().take(NAME).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    Value::String(short).to_string()
}

#[derive(sqlx::FromRow)]
struct PageRow {
    slug: String,
    title: String,
    live: bool,
    changed: bool,
}

async fn overview(call: &Call<'_>) -> Result<String, DbError> {
    let site_id = &call.caller.site;
    // One moment of the site, whatever people do meanwhile.
    let mut tx = call.state.pool.begin().await?;
    let site = sites::get_in(&mut tx, site_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let menu = crate::appearance::load_in(&mut tx, site_id).await?;
    let pages: Vec<PageRow> = sqlx::query_as(
        "SELECT slug, title, published_at IS NOT NULL AS live,
                coalesce(updated_at > published_at, 0) AS changed
         FROM pages WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'
         ORDER BY slug, id LIMIT ?",
    )
    .bind(site_id)
    .bind(PAGES)
    .fetch_all(&mut *tx)
    .await?;
    let all_pages: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pages
         WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'",
    )
    .bind(site_id)
    .fetch_one(&mut *tx)
    .await?;
    let kinds = collections::list_in(&mut tx, site_id).await?;
    let counts = collections::item_counts_in(&mut tx, site_id).await?;
    let fields = collections::list_site_fields_in(&mut tx, site_id).await?;
    tx.commit().await?;

    let address = publish::public_url(&site, None, call.state.config.site_url.as_deref());
    let address = match address.as_str() {
        "" => say::NO_ADDRESS,
        address => address,
    };
    let mut out = String::new();
    // Writing to a string cannot fail.
    let _ = writeln!(out, "site {}", quoted(&site.name));
    let _ = writeln!(out, "public address: {address}");
    let _ = writeln!(out, "language: {}", publish::language(&site));
    let _ = writeln!(out, "this connection may: {}", say::may(call.caller.level));

    out.push_str("\nmenu:\n");
    for entry in menu.links() {
        let indent = "  ".repeat(usize::from(entry.depth) + 1);
        let _ = writeln!(
            out,
            "{indent}{} -> {}",
            quoted(&entry.label),
            quoted(&entry.href)
        );
    }
    if menu.links().is_empty() {
        let _ = writeln!(out, "  {}", say::NO_MENU);
    }

    let _ = writeln!(out, "\npages ({all_pages}):");
    for page in &pages {
        let home = if page.slug.is_empty() { say::HOME } else { "" };
        let state = match (page.live, page.changed) {
            (false, _) => say::DRAFT,
            (true, false) => say::LIVE,
            (true, true) => say::CHANGED,
        };
        let _ = writeln!(
            out,
            "  /{}{home} {}: {state}",
            page.slug,
            quoted(&page.title)
        );
    }
    if pages.is_empty() {
        let _ = writeln!(out, "  {}", say::NO_PAGES);
    }
    let rest = all_pages - pages.len() as i64;
    if rest > 0 {
        let _ = writeln!(out, "  {}", say::more(rest));
    }

    let _ = writeln!(out, "\ncollections ({}):", kinds.len());
    for kind in kinds.iter().take(COLLECTIONS) {
        let (count, live) = counts.get(&kind.id).copied().unwrap_or_default();
        let _ = write!(
            out,
            "  {} {}: {}, {live} live",
            kind.slug,
            quoted(&kind.name),
            say::entries(count)
        );
        match &kind.route {
            Some(route) => {
                let _ = write!(out, ", at /{route}/...");
            }
            None => out.push_str(say::PRIVATE),
        }
        out.push('\n');
        let own: Vec<&str> = fields
            .iter()
            .filter(|field| field.collection_id == kind.id)
            .map(|field| field.key.as_str())
            .collect();
        if !own.is_empty() {
            let _ = write!(
                out,
                "    fields: {}",
                own[..own.len().min(FIELDS)].join(", ")
            );
            if own.len() > FIELDS {
                let _ = write!(out, ", {}", say::more((own.len() - FIELDS) as i64));
            }
            out.push('\n');
        }
    }
    if kinds.is_empty() {
        let _ = writeln!(out, "  {}", say::NO_COLLECTIONS);
    } else if kinds.len() > COLLECTIONS {
        let _ = writeln!(out, "  {}", say::more((kinds.len() - COLLECTIONS) as i64));
    }
    Ok(out)
}
