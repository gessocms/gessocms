//! The audit log for owners: filter it, page through it, export it.

use crate::auth::AuthUser;
use crate::forms::csv::{escape_cell, timestamp};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::audit::{self, AuditEntry, Filter};
use gesso_db::sessions::Asked;
use gesso_db::users::Audit;
use serde::Deserialize;
use serde_json::{json, Value};

const PAGE: i64 = 50;
/// Most rows in one CSV file.
const MAX_EXPORT: usize = 50_000;

/// Categories of the screen, as `GLOB` patterns over event names. Every event
/// belongs to at least one; a test holds the list to that.
const CATEGORIES: &[(&str, &[&str])] = &[
    (
        "access",
        &[
            "login*",
            "logout*",
            "password_*",
            "passkey_*",
            "session_*",
            "recovery_*",
            "reset_*",
            "two_factor_*",
            "bootstrap*",
            "setup",
            "connection.*",
            "api_key.*",
            "sso_*",
        ],
    ),
    (
        "people",
        &[
            "invite_*",
            "role_*",
            "user_*",
            "profile_*",
            "owner_*",
            "support.*",
        ],
    ),
    (
        "content",
        &[
            "page.create",
            "page.update",
            "page.seo",
            "page.trash",
            "page.restore",
            "page.delete",
            "redirect.*",
            "part.create",
            "change_*",
            "change.*",
            "back_to_live",
            "version_*",
            "item.create",
            "item.update",
            "item.duplicate",
            "item.trash",
            "item.restore",
            "item.delete",
            "item.order",
            "template.*",
            "collection.*",
            "field.*",
            "view.*",
            "media.*",
            "site.import",
            "site.facts*",
            "import.*",
            "brand.used",
            "brand.values",
        ],
    ),
    (
        "publishing",
        &[
            "page.publish",
            "page.unpublish",
            "page.home",
            "page.put_back",
            "page.schedule*",
            "page.end*",
            "item.publish",
            "item.unpublish",
            "item.put_back",
            "item.schedule*",
            "item.end*",
            "release.*",
            "deploy.*",
            "preview_link.*",
            "approval.bypass",
            "location.change*",
            "location.trial*",
            "location.offers",
            "location.where",
            "brand.sent",
            "brand.widened",
            "brand.taken_*",
            "brand.switched",
        ],
    ),
    (
        "reviews",
        &[
            "page.approval.*",
            "item.approval.*",
            "review.*",
            "approval.*",
            "comment.*",
            "location.ask",
            "location.approve",
            "location.decline",
            "brand.asked",
            "brand.agreed",
            "brand.refused",
        ],
    ),
    (
        "settings",
        &[
            "site.rename",
            "site.settings",
            "site.switch",
            "site.moved",
            "site.restored",
            "site.policy",
            "site.mail",
            "site.metrics",
            "updates.check",
            "appearance.*",
            "code.*",
            "extension.*",
            "webhook.*",
            "form.*",
            "form_*",
            "deploy.configure",
            "deploy.delete",
            "ai_*",
            "location.setup",
            "location.rules",
            "brand.opened",
            "brand.changed",
            "brand.locations",
            "brand.invited",
            "brand.joined",
            "brand.left",
            "brand.removed",
            "brand.shared",
            "brand.home_*",
        ],
    ),
    (
        "data",
        &[
            "site.export",
            "content.export",
            "form.export",
            "item.export",
            "form.submissions.*",
            "backup.*",
            "audit.export",
            "audit.keep",
        ],
    ),
];

/// Single steps of a page draft. The edits of one sitting are one row, which stays.
const STEPS: &[&str] = &["change_record", "change_undo"];

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/audit", get(list))
        .route("/audit.csv", get(export))
        .route("/audit/keep", get(kept).put(keep))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wanted {
    category: String,
    actor: String,
    text: String,
    /// Unix milliseconds, inclusive.
    from: Option<i64>,
    /// Unix milliseconds, exclusive.
    until: Option<i64>,
    before: Option<i64>,
    /// `false` leaves out suggested changes and undone edits of page drafts.
    steps: Option<bool>,
}

impl Wanted {
    fn filter(&self) -> Res<Filter<'_>> {
        let events: &[&str] = match self.category.as_str() {
            "" => &[],
            name => {
                CATEGORIES
                    .iter()
                    .find(|(known, _)| *known == name)
                    .ok_or_else(|| ApiError::bad_request("unknown category"))?
                    .1
            }
        };
        if self.text.chars().count() > 200 {
            return Err(ApiError::bad_request("search text is too long").into());
        }
        Ok(Filter {
            events,
            without: if self.steps == Some(false) {
                STEPS
            } else {
                &[]
            },
            actor: Some(self.actor.as_str()).filter(|id| !id.is_empty()),
            subject: None,
            text: self.text.trim(),
            from: self.from,
            until: self.until,
        })
    }
}

fn row(entry: &AuditEntry) -> Value {
    json!({
        "id": entry.id,
        "at": entry.at,
        "since": entry.since,
        "edits": entry.edits,
        "event": entry.event,
        "actorId": entry.actor,
        "actorName": entry.actor_name,
        "subject": entry.subject,
        "label": entry.label,
        "ip": entry.ip,
        "detail": entry.detail,
        "via": entry.via,
    })
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(wanted): Query<Wanted>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let before = wanted.before.unwrap_or(i64::MAX);
    let mut entries = audit::list(&state.pool, &wanted.filter()?, before, PAGE + 1).await?;
    let more = entries.len() as i64 > PAGE;
    entries.truncate(PAGE as usize);
    let next = more.then(|| entries.last().map(|last| last.id)).flatten();
    Ok(Json(json!({
        "entries": entries.iter().map(row).collect::<Vec<_>>(),
        "nextBefore": next,
        "categories": CATEGORIES.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
    })))
}

async fn kept(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    Ok(Json(
        json!({ "days": audit::keep_days(&state.pool).await? }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keep {
    /// `null` is forever.
    days: Option<u32>,
}

impl WireBody for Keep {
    const MAX_BYTES: usize = 64;

    fn validate(&self) -> Res<()> {
        let possible = audit::LEAST_KEEP_DAYS..=audit::MOST_KEEP_DAYS;
        match self.days.is_none_or(|days| possible.contains(&days)) {
            true => Ok(()),
            false => Err(Fail::field("days", "Choose between 30 and 3650 days.")),
        }
    }
}

async fn keep(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(wanted): Wire<Keep>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&user.0.user_id),
        ip: Some(&ip),
    };
    audit::set_keep_days(&state.pool, Asked::By(&user.0), wanted.days, by).await?;
    Ok(Json(json!({ "days": wanted.days })))
}

async fn export(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Query(wanted): Query<Wanted>,
) -> Res<Response> {
    user.require(Permission::ManageSettings)?;
    let filter = wanted.filter()?;
    let mut csv = String::from("Time,Event,Person,Subject,Detail,Address,Since,Edits,Through\n");
    let mut before = i64::MAX;
    let mut rows = 0;
    while rows < MAX_EXPORT {
        let page = audit::list(&state.pool, &filter, before, audit::MAX_PAGE).await?;
        let Some(last) = page.last() else { break };
        before = last.id;
        rows += page.len();
        for entry in &page {
            let person = entry.actor_name.as_deref().or(entry.actor.as_deref());
            let subject = entry.label.as_deref().or(entry.subject.as_deref());
            let cells = [
                timestamp(entry.at),
                entry.event.clone(),
                person.unwrap_or_default().to_owned(),
                subject.unwrap_or_default().to_owned(),
                entry.detail.clone().unwrap_or_default(),
                entry.ip.clone().unwrap_or_default(),
                entry.since.map(timestamp).unwrap_or_default(),
                entry.edits.to_string(),
                entry.via.clone().unwrap_or_default(),
            ];
            csv.push_str(&cells.map(|cell| escape_cell(&cell)).join(","));
            csv.push('\n');
        }
    }
    audit::record(
        &mut *gesso_db::turn(&state.pool).await?,
        "audit.export",
        Some(&user.0.user_id),
        None,
        Some(&ip.to_string()),
        Some(&format!("{rows} rows")),
    )
    .await?;
    let headers = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        ),
        (
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"audit-log.csv\""),
        ),
    ];
    Ok((headers, csv).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::App;

    #[test]
    fn times_are_written_for_spreadsheets() {
        for (ms, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_399_999, "2000-02-28T23:59:59Z"),
            (951_782_400_000, "2000-02-29T00:00:00Z"),
            (951_868_800_000, "2000-03-01T00:00:00Z"),
            (1_893_456_000_000, "2030-01-01T00:00:00Z"),
            (-1, "1969-12-31T23:59:59Z"),
        ] {
            assert_eq!(timestamp(ms), text);
        }
    }

    /// Read the sources, so that a new event cannot be left out of the filters or
    /// of the sentences of the editor.
    #[test]
    fn every_recorded_event_has_a_category() {
        fn sources(dir: &std::path::Path, out: &mut String) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() && !path.ends_with("tests") {
                    sources(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && !path.ends_with("audit.rs")
                    && !path.ends_with("tests.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    out.push_str(text.split("#[cfg(test)]\nmod tests {").next().unwrap());
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut text = String::new();
        sources(&root.join("src"), &mut text);
        sources(&root.join("../gesso-db/src"), &mut text);
        // The event is the first literal after the call that records it.
        let sentences = include_str!("../../../editor/src/pages/auditLogic.ts");
        let check = |event: &str| {
            assert!(
                CATEGORIES
                    .iter()
                    .any(|(_, patterns)| patterns.iter().any(|pattern| pattern
                        .strip_suffix('*')
                        .map_or(*pattern == event, |start| event.starts_with(start)))),
                "{event} is in no category"
            );
            assert!(
                sentences.contains(&format!("  {event}: t("))
                    || sentences.contains(&format!("  '{event}': t(")),
                "{event} has no sentence in auditLogic.ts"
            );
        };
        // Those of the locations have a name before they are recorded.
        for start in ["\"location.", "\"brand."] {
            for (at, _) in text.match_indices(start) {
                let event = text[at + 1..].split('"').next().unwrap_or_default();
                // A kind of request. What is recorded is that it was approved or declined.
                if event == "location.answer" {
                    continue;
                }
                if event
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b"._".contains(&b))
                {
                    check(event);
                }
            }
        }
        let mut seen = 0;
        for call in [
            "audit::record(",
            "audit_event(",
            "audit(&",
            "record(&state, ",
        ] {
            for (at, _) in text.match_indices(call) {
                let rest = &text[at + call.len()..];
                let mut depth = 1;
                let end = rest.find(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    depth == 0
                });
                let mut parts = rest[..end.unwrap_or(0)].split('"');
                let before = parts.next().unwrap_or_default();
                let Some(event) = parts.next() else {
                    continue;
                };
                // `target.event("publish")` is recorded for pages and items.
                let events = match before.ends_with(".event(") {
                    true => ["page", "item"]
                        .map(|kind| format!("{kind}.{event}"))
                        .to_vec(),
                    false if event.contains(' ') => continue,
                    false if !event.contains(['.', '_']) && event != "setup" => continue,
                    false => vec![event.to_owned()],
                };
                for event in events {
                    seen += 1;
                    check(&event);
                }
            }
        }
        assert!(seen > 40, "only {seen} events were found");
    }

    #[tokio::test]
    async fn only_owners_read_filter_and_export_the_log() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        for role in ["editor", "contributor", "reviewer", "viewer"] {
            let person = app.person(role, role).await;
            person.get("/audit").await.expect(403);
            person.get("/audit.csv").await.expect(403);
        }
        let page = app.page("about").await;
        for n in 0..60 {
            let detail = format!("=cmd {n}");
            let actor = Some(owner.id.as_str());
            audit::record(
                &app.pool,
                "page.update",
                actor,
                Some(&page),
                None,
                Some(&detail),
            )
            .await
            .unwrap();
        }
        audit::record(
            &app.pool,
            "login_failed",
            None,
            None,
            Some("10.0.0.9"),
            None,
        )
        .await
        .unwrap();

        let first = owner
            .get("/audit?category=content")
            .await
            .expect(200)
            .json();
        assert_eq!(first["entries"].as_array().unwrap().len(), 50);
        assert_eq!(first["entries"][0]["label"], "about");
        assert_eq!(first["entries"][0]["actorName"], "olga");
        let next = first["nextBefore"].as_i64().unwrap();
        let rest = owner
            .get(&format!("/audit?category=content&before={next}"))
            .await
            .expect(200)
            .json();
        assert_eq!(rest["entries"].as_array().unwrap().len(), 10);
        assert!(rest["nextBefore"].is_null());

        for event in ["change_keep", "change_record", "change_undo"] {
            audit::record(&app.pool, event, None, Some(&page), None, Some("x"))
                .await
                .unwrap();
        }
        let top = |reply: crate::testkit::Reply| reply.expect(200).json()["entries"][0].clone();
        assert_eq!(top(owner.get("/audit").await)["event"], "change_undo");
        for path in ["/audit?steps=false", "/audit?steps=false&category=content"] {
            assert_eq!(top(owner.get(path).await)["event"], "change_keep");
        }

        let found = owner.get("/audit?text=10.0.0.9").await.expect(200).json();
        assert_eq!(found["entries"][0]["event"], "login_failed");
        owner.get("/audit?category=nope").await.expect(400);

        let csv = owner
            .get("/audit.csv?category=content&steps=false")
            .await
            .expect(200);
        assert_eq!(csv.headers["content-type"], "text/csv; charset=utf-8");
        assert_eq!(csv.text.lines().count(), 62);
        assert!(csv.text.contains(",'=cmd 59,"), "formulas are defused");
        assert_eq!(
            app.audit("audit.export").await,
            [(
                "audit.export".into(),
                Some("olga".into()),
                Some("61 rows".into())
            )]
        );
    }
}
