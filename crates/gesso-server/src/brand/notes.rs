//! What somebody should know before a change goes to all locations: whose
//! unpublished words go along, which facts are still those of the example, which
//! links call another number than the one that stands there, and when it begins.

use super::thing::{What, Written};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::policy::Bypass;
use crate::publish::draft::others_in;
use crate::publish::seen::{self, Shown};
use crate::publish::whole::Trade;
use crate::samples;
use crate::subject::Facts;
use crate::suggest::unsaid::trade_in;
use gesso_core::changes::Node;
use gesso_core::content::Target;
use gesso_core::values::keys_in;
use gesso_db::brand::office::Network;
use gesso_db::{approvals, pages, DbError};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// The most of one kind that is listed.
const MOST: usize = 50;

// ---- Words of others -----------------------------------------------------

/// A draft that goes to the locations as it is.
pub(super) struct Draft {
    pub target: Target,
    /// Whose words nobody has published or sent yet.
    pub by: Vec<String>,
    /// It has to be reviewed before anybody sees it.
    pub review: bool,
    pub token: String,
}

/// `sent`: when it went out last. What is older than that is there already.
pub(super) async fn draft_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    written: &Written,
    sent: Option<i64>,
) -> Result<Option<Draft>, DbError> {
    let target = match &written.what {
        What::Page { .. } | What::Part { .. } | What::Layout { .. } => Target::page(&written.id),
        What::Entry { .. } => Target::item(&written.id),
        _ => return Ok(None),
    };
    let token = seen::token(conn, &target).await?;
    let me = user.0.user_id.as_str();
    let others = others_in(conn, me, &target).await?.into_iter();
    let others = others.filter(|one| sent.is_none_or(|sent| one.at > sent));
    let by = others.map(|one| one.name.unwrap_or_else(|| "somebody else".to_owned()));
    let by = by.collect();
    let review = match approvals::check(conn, &target).await {
        Ok(()) => false,
        Err(DbError::ApprovalRequired) => true,
        Err(error) => return Err(error),
    };
    Ok(Some(Draft {
        target,
        by,
        review,
        token,
    }))
}

/// Whether all of this can go out: it is what somebody was shown, and it has
/// the approval that it needs.
pub(super) async fn admit_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    (drafts, seen): (&[Draft], &BTreeMap<String, String>),
) -> Res<()> {
    let mut unseen = Vec::new();
    for draft in drafts {
        let about = Facts::of(conn, &draft.target).await?;
        let seen = seen.get(&draft.target.id).map(String::as_str);
        let shown = Shown {
            user,
            about: &about,
            seen,
        };
        shown.not_moved(conn).await?;
        if draft.review {
            let action = draft.target.event("publish");
            bypass.admit(conn, user, &draft.target.id, &action).await?;
        }
        if seen.is_none() && !draft.by.is_empty() {
            unseen.push(json!({ "id": about.target.id, "title": about.title, "by": draft.by }));
        }
    }
    let Some(first) = unseen.first() else {
        return Ok(());
    };
    let names: BTreeSet<&str> = unseen
        .iter()
        .flat_map(|one| one["by"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let names: Vec<&str> = names.into_iter().collect();
    let titles: Vec<String> = unseen
        .iter()
        .take(5)
        .map(|one| format!("“{}”", one["title"].as_str().unwrap_or_default()))
        .collect();
    let message = format!(
        "Changes by {} that nobody has published would go to the locations too: {}. Look at them first.",
        names.join(", "),
        titles.join(", ")
    );
    Err(Fail::Body(
        axum::http::StatusCode::CONFLICT,
        Box::new(json!({
            "error": "look_first", "id": first["id"], "title": first["title"], "by": names,
            "drafts": unseen, "message": message,
        })),
    ))
}

// ---- What is still made up, and links that lead elsewhere ----------------

/// A text of the example that is still there.
#[derive(Debug, Serialize)]
pub(super) struct Left {
    id: String,
    title: String,
    text: String,
}

/// A link that shows a value of the location and leads to a fixed address.
#[derive(Debug, Serialize)]
pub(super) struct FixedLink {
    id: String,
    title: String,
    text: String,
    href: String,
}

pub(super) struct Notes {
    trade: Trade,
    pub samples: Vec<Left>,
    pub links: Vec<FixedLink>,
}

impl Notes {
    pub async fn of(conn: &mut SqliteConnection, site: &str) -> Result<Self, DbError> {
        Ok(Self {
            trade: trade_in(conn, site).await?,
            samples: Vec::new(),
            links: Vec::new(),
        })
    }

    pub async fn read_in(
        &mut self,
        conn: &mut SqliteConnection,
        written: &Written,
    ) -> Result<(), DbError> {
        let (id, title) = (&written.id, &written.title);
        let left = match &written.what {
            What::Page { tree, .. } | What::Part { tree } | What::Layout { tree, .. } => {
                let mut links = Vec::new();
                fixed_links(tree, &mut links);
                self.links
                    .extend(links.into_iter().map(|(text, href)| FixedLink {
                        id: id.clone(),
                        title: title.clone(),
                        text,
                        href,
                    }));
                let page = pages::get_in(conn, id).await?;
                page.map_or_else(Vec::new, |page| samples::in_page(&page, self.trade))
            }
            What::Entry { data, .. } => samples::in_values(data, self.trade),
            What::Look { .. } => {
                let mut all = samples::on_every_page(conn, id, self.trade).await?;
                // Those of the shared parts are said of the parts.
                all.retain(|left| left.page_id.is_none());
                all
            }
            What::Type { .. } | What::Form { .. } => Vec::new(),
        };
        let texts: BTreeSet<String> = left.into_iter().map(|left| left.sample.text).collect();
        self.samples.extend(texts.into_iter().map(|text| Left {
            id: id.clone(),
            title: title.clone(),
            text,
        }));
        self.samples.truncate(MOST);
        self.links.truncate(MOST);
        Ok(())
    }
}

/// Whether a text shows a value where the address calls or writes to somebody
/// fixed.
fn differs(text: &str, href: &str) -> bool {
    let calls = href.starts_with("tel:") || href.starts_with("mailto:");
    calls && keys_in(href).next().is_none() && keys_in(text).next().is_some()
}

fn fixed_links(node: &Node, out: &mut Vec<(String, String)>) {
    let text = |key: &str| node.props.get(key).and_then(Value::as_str);
    let says = text("text").or_else(|| text("label")).unwrap_or_default();
    let href = text("href").or_else(|| text("url")).unwrap_or_default();
    if differs(says, href) {
        out.push((says.to_owned(), href.to_owned()));
    }
    // Links within formatted text.
    for value in node.props.values().filter_map(Value::as_str) {
        for link in value.split("<a ").skip(1) {
            let href = link
                .split("href=\"")
                .nth(1)
                .and_then(|rest| rest.split('"').next());
            let body = link.split_once('>').map(|(_, rest)| rest);
            let says = body
                .and_then(|rest| rest.split("</a>").next())
                .unwrap_or_default();
            let href = href.unwrap_or_default();
            if differs(says, href) {
                out.push((
                    gesso_core::content::value::plain_text(says),
                    href.to_owned(),
                ));
            }
        }
    }
    node.children
        .iter()
        .for_each(|child| fixed_links(child, out));
}

// ---- When it begins ------------------------------------------------------

/// The clocks of the locations that a change with a time reaches: when it
/// begins there, and who is on UTC, which is what a website has until somebody
/// says where it is.
pub(super) fn clocks(
    network: &Network,
    reached: &BTreeSet<String>,
    starts: Option<&str>,
) -> Vec<Value> {
    let mut all: BTreeMap<(Option<i64>, String), Vec<&str>> = BTreeMap::new();
    for one in network
        .locations
        .iter()
        .filter(|one| reached.contains(&one.id))
    {
        let zone = one.zone();
        let at = starts.and_then(|at| zone.moment(at));
        let names = all.entry((at, zone.name().to_owned())).or_default();
        names.push(&one.name);
    }
    let mut all: Vec<Value> = all
        .into_iter()
        .map(|((at, zone), names)| {
            json!({ "zone": zone, "at": at, "count": names.len(), "names": names.iter().take(5).collect::<Vec<_>>() })
        })
        .collect();
    all.truncate(MOST);
    all
}
