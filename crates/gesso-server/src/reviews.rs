//! Changes that have no draft of their own, waiting for somebody's approval.
//!
//! Pages and items have a draft to review. The site appearance, a form, an
//! unpublish or a deletion takes effect at once, and so does an item that an API
//! client writes as a whole, so the change is stored as a request instead and
//! carried out when another person approves it. What
//! they approve is exactly what they saw: the approval names the digest of the
//! request, and the request is void once its target has changed.

use crate::appearance::{self, Appearance};
use crate::auth::AuthUser;
use crate::content::live::{self, Actor};
use crate::content::trash::move_to_trash;
use crate::content::{CreateItem, PatchItem};
use crate::forms::{self, Draft};
use crate::home::Waiting;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::media::handlers as media;
use crate::notify::{self, About, Notice, To};
use crate::publish::approval::Ask;
use crate::publish::{Instead, Others};
use crate::webhooks::Event;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::{new_id, validate_id, Collection, Item, ItemStatus, Target};
use gesso_core::reach::Reach;
use gesso_core::roles::{Access, Permission};
use gesso_db::approvals::Reviewer;
use gesso_db::own_roles::{self, Within};
use gesso_db::published::Approval;
use gesso_db::targets::Doc;
use gesso_db::usage;
use gesso_db::{approvals, audit, collections, effect, items, schedules, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{Connection, SqliteConnection};
use std::collections::BTreeSet;
use std::net::IpAddr;

#[cfg(test)]
mod all_kinds_tests;
mod at_once;
#[cfg(test)]
mod at_once_tests;

use at_once::of_kind;
pub(crate) use at_once::{frame, frame_of, line, AtOnce, By, Face, On};

/// Most requests that may wait for one site.
const MAX_PENDING: i64 = 500;
const PAGE: i64 = 100;
/// Longest title of a request, in characters.
const MAX_TITLE: usize = 300;
/// Most single differences listed for one request.
const MAX_DIFF: usize = 500;

/// Reviewers decide requests but cannot edit, so these sit outside the editor
/// guard and check their own permissions.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/reviews", get(list).post(create))
        .route("/sites/{site}/reviews/reviewers", get(reviewers))
        .route("/reviews/{id}", get(read).post(decide))
        .route("/reviews/{id}/look/{target}", get(look))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Kind {
    #[serde(rename = "item.create")]
    ItemCreate,
    #[serde(rename = "item.update")]
    ItemUpdate,
    #[serde(rename = "item.unpublish")]
    ItemUnpublish,
    /// Moves the item to the trash.
    #[serde(rename = "item.delete")]
    ItemDelete,
    #[serde(rename = "appearance.update")]
    AppearanceUpdate,
    #[serde(rename = "page.unpublish")]
    PageUnpublish,
    #[serde(rename = "page.home")]
    PageHome,
    #[serde(rename = "page.trash")]
    PageTrash,
    #[serde(rename = "collection.delete")]
    CollectionDelete,
    #[serde(rename = "field.delete")]
    FieldDelete,
    #[serde(rename = "form.create")]
    FormCreate,
    #[serde(rename = "form.open")]
    FormOpen,
    #[serde(rename = "form.close")]
    FormClose,
    #[serde(rename = "media.delete")]
    MediaDelete,
    // Each of these is an `AtOnce`, and the direct route has more about it.
    #[serde(rename = "item.end")]
    ItemEnd,
    #[serde(rename = "page.end")]
    PageEnd,
    #[serde(rename = "item.order")]
    ItemOrder,
    #[serde(rename = "menu.words")]
    MenuWords,
    #[serde(rename = "form.words")]
    FormWords,
    #[serde(rename = "site.details")]
    SiteDetails,
    #[serde(rename = "site.details.undo")]
    SiteDetailsUndo,
    #[serde(rename = "pages.publish")]
    PagesPublish,
    #[serde(rename = "import.undo")]
    ImportUndo,
    #[serde(rename = "location.change")]
    LocationChange,
    #[serde(rename = "location.change.back")]
    LocationChangeBack,
    #[serde(rename = "location.trial")]
    LocationTrial,
    #[serde(rename = "location.trial.end")]
    LocationTrialEnd,
    #[serde(rename = "location.offers")]
    LocationOffers,
    #[serde(rename = "location.where")]
    LocationWhere,
    #[serde(rename = "location.answer")]
    LocationAnswer,
    #[serde(rename = "media.describe")]
    MediaDescribe,
    #[serde(rename = "collection.update")]
    CollectionUpdate,
    #[serde(rename = "field.update")]
    FieldUpdate,
    #[serde(rename = "field.order")]
    FieldOrder,
    #[serde(rename = "appearance.restore")]
    AppearanceRestore,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::ItemCreate => "item.create",
            Self::ItemUpdate => "item.update",
            Self::ItemUnpublish => "item.unpublish",
            Self::ItemDelete => "item.delete",
            Self::AppearanceUpdate => "appearance.update",
            Self::PageUnpublish => "page.unpublish",
            Self::PageHome => "page.home",
            Self::PageTrash => "page.trash",
            Self::CollectionDelete => "collection.delete",
            Self::FieldDelete => "field.delete",
            Self::FormCreate => "form.create",
            Self::FormOpen => "form.open",
            Self::FormClose => "form.close",
            Self::MediaDelete => "media.delete",
            Self::ItemEnd => "item.end",
            Self::PageEnd => "page.end",
            Self::ItemOrder => "item.order",
            Self::MenuWords => "menu.words",
            Self::FormWords => "form.words",
            Self::SiteDetails => "site.details",
            Self::SiteDetailsUndo => "site.details.undo",
            Self::PagesPublish => "pages.publish",
            Self::ImportUndo => "import.undo",
            Self::LocationChange => "location.change",
            Self::LocationChangeBack => "location.change.back",
            Self::LocationTrial => "location.trial",
            Self::LocationTrialEnd => "location.trial.end",
            Self::LocationOffers => "location.offers",
            Self::LocationWhere => "location.where",
            Self::LocationAnswer => "location.answer",
            Self::MediaDescribe => "media.describe",
            Self::CollectionUpdate => "collection.update",
            Self::FieldUpdate => "field.update",
            Self::FieldOrder => "field.order",
            Self::AppearanceRestore => "appearance.restore",
        }
    }

    fn parse(name: &str) -> Result<Self, DbError> {
        Ok(serde_json::from_value(json!(name))?)
    }

    /// What someone needs to make this change without asking. See also
    /// [`Proposal::permission`].
    fn permission(self) -> Permission {
        of_kind!(self, Body => Body::NEEDS, else self.needs())
    }

    /// Whether it takes something out of content that the request does not show:
    /// the values of a field, or what points at an item. That can change while
    /// the request waits, so it is compared before it is carried out.
    fn reaches_further(self) -> bool {
        matches!(self, Self::FieldDelete | Self::ItemDelete)
    }

    fn needs(self) -> Permission {
        match self {
            Self::ItemCreate
            | Self::ItemUpdate
            | Self::ItemUnpublish
            | Self::PageUnpublish
            | Self::PageHome
            | Self::FormCreate
            | Self::FormOpen
            | Self::FormClose => Permission::Publish,
            Self::ItemDelete | Self::PageTrash | Self::MediaDelete => Permission::Delete,
            Self::AppearanceUpdate => Permission::ManageAppearance,
            Self::CollectionDelete | Self::FieldDelete => Permission::ManageSchema,
            // Theirs is in `AtOnce::NEEDS`.
            _ => Permission::Publish,
        }
    }
}

/// Which requests a list shows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    #[default]
    Pending,
    Decided,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    id: String,
    site_id: String,
    kind: String,
    target_id: String,
    title: String,
    status: String,
    message: String,
    note: String,
    requested_by: Option<String>,
    requested_at: i64,
    reviewed_by: Option<String>,
    reviewed_at: Option<i64>,
    /// The day it is needed by.
    due_on: Option<String>,
    /// Whoever asked for it still has to say what becomes of it.
    came_back: bool,
}

const SUMMARY: &str = "SELECT r.id, r.site_id, r.kind, r.target_id, r.title, r.status, r.message,
      r.note, coalesce(q.display_name, q.name) AS requested_by, r.requested_at,
      coalesce(v.display_name, v.name) AS reviewed_by, r.reviewed_at, r.due_on, r.came_back
     FROM review_requests r
     LEFT JOIN users q ON q.id = r.requested_by LEFT JOIN users v ON v.id = r.reviewed_by";

/// Newest first.
pub(crate) async fn list_in(
    conn: &mut SqliteConnection,
    site: &str,
    status: Status,
    before: Option<&str>,
    reach: &Reach,
) -> Result<Vec<Summary>, DbError> {
    let compare = match status {
        Status::Pending => "=",
        Status::Decided => "<>",
    };
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SUMMARY} WHERE r.site_id = ?1 AND r.status {compare} 'pending'
           AND (?2 IS NULL OR r.id < ?2) AND {} ORDER BY r.id DESC LIMIT ?3",
        reach.requests("r")
    )))
    .bind(site)
    .bind(before)
    .bind(PAGE)
    .fetch_all(conn)
    .await?)
}

/// The requests of others that this person may decide and was asked for, by name
/// or because nobody was who may still approve. One of the two has to be allowed
/// to make the change itself.
pub(crate) async fn to_decide(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<Vec<Waiting>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Asked {
        #[sqlx(flatten)]
        request: Waiting,
        asks: String,
        asker: Option<String>,
    }
    let reach = user.0.reach();
    let holding = own_roles::holding_in(conn, Some(Permission::Approve), own_roles::About::Any);
    let approve = json!(holding.await?).to_string();
    let sql = format!(
        "SELECT 'request' AS kind, r.id, NULL AS page_id, NULL AS item_id, NULL AS collection_id,
          NULL AS thread_id, r.id AS review_id, r.title, r.message AS note, r.requested_at AS at,
          coalesce(u.display_name, u.name) AS by, r.kind AS asks, r.requested_by AS asker, r.due_on
         FROM review_requests r LEFT JOIN users u ON u.id = r.requested_by
         WHERE r.site_id = ?1 AND r.status = 'pending' AND r.requested_by IS NOT ?2 AND {}
           AND (NOT EXISTS (SELECT 1 FROM asked_reviewers w WHERE w.about = r.id
                    AND w.user_id IN (SELECT value FROM json_each(?4)))
                OR EXISTS (SELECT 1 FROM asked_reviewers w WHERE w.about = r.id AND w.user_id = ?2))
         ORDER BY r.id DESC LIMIT ?3",
        reach.requests("r")
    );
    let all: Vec<Asked> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .bind(&user.0.user_id)
        .bind(PAGE)
        .bind(approve)
        .fetch_all(&mut *conn)
        .await?;
    let mut out = Vec::new();
    for Asked {
        request,
        asks,
        asker,
    } in all
    {
        let kind = Kind::parse(&asks)?;
        let asker = access_in(conn, asker.as_deref(), &request.id).await?;
        let one_can =
            |needed| user.can(needed) || asker.is_some_and(|asker: Access| asker.can(needed));
        // The look is only read when it matters what is in it.
        if one_can(kind.permission())
            || kind == Kind::AppearanceUpdate
                && one_can(stored_in(conn, &request.id).await?.proposal.permission())
        {
            out.push(request);
        }
    }
    Ok(out)
}

/// What this person asked for and did not get. It waits for them until they ask
/// again or leave it.
pub(crate) async fn came_back(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<Vec<Waiting>, DbError> {
    Ok(sqlx::query_as(
        "SELECT 'request_back' AS kind, r.id, NULL AS page_id, NULL AS item_id,
          NULL AS collection_id, NULL AS thread_id, r.id AS review_id, r.title,
          iif(r.status = 'stale', '', r.note) AS note,
          r.reviewed_at AS at, coalesce(u.display_name, u.name) AS by
         FROM review_requests r LEFT JOIN users u ON u.id = r.reviewed_by
         WHERE r.site_id = ? AND r.requested_by = ? AND r.came_back = 1
         ORDER BY r.reviewed_at DESC LIMIT ?",
    )
    .bind(site)
    .bind(&user.0.user_id)
    .bind(PAGE)
    .fetch_all(conn)
    .await?)
}

/// What whoever asked for this may do about it today, if they are still there.
async fn access_in(
    conn: &mut SqliteConnection,
    person: Option<&str>,
    request: &str,
) -> Result<Option<Access>, DbError> {
    let Some(person) = person else {
        return Ok(None);
    };
    let Some(rights) = own_roles::rights_in(conn, person).await? else {
        return Ok(None);
    };
    let inside = own_roles::has_request_in(conn, &rights.reach(), request).await?;
    Ok(inside.then(|| rights.access()))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    status: Status,
    before: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(query): Query<ListQuery>,
) -> Res<Json<Value>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let requests = list_in(
        &mut conn,
        &site,
        query.status,
        query.before.as_deref(),
        &user.0.reach(),
    )
    .await?;
    let next = (requests.len() as i64 == PAGE)
        .then(|| requests.last().map(|last| last.id.clone()))
        .flatten();
    Ok(Json(json!({ "requests": requests, "nextBefore": next })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewRequest {
    kind: Kind,
    /// What the change is about. For a new item, its collection.
    target_id: Option<String>,
    /// The body that the direct route takes.
    #[serde(default)]
    change: Value,
    #[serde(default)]
    message: String,
    /// Whom somebody asks, and by when, as for a draft.
    #[serde(default)]
    reviewers: Vec<String>,
    #[serde(default, rename = "due_on")]
    due_on: Option<String>,
    /// An earlier request of the same person that this one stands for now.
    #[serde(default)]
    corrects: Option<String>,
}

impl NewRequest {
    fn ask(&self) -> Ask {
        Ask {
            reviewers: self.reviewers.clone(),
            due_on: self.due_on.clone(),
        }
    }

    /// Whether it is about a page or an entry in this part of the site.
    async fn is_inside(&self, conn: &mut SqliteConnection, site: &str, reach: &Reach) -> Res<bool> {
        if !reach.is_limited() {
            return Ok(true);
        }
        let id = self.target_id.as_deref();
        of_kind!(self.kind, Body => {
            let body: Body = parsed(self.change.clone())?;
            let target = body.target(site, id).unwrap_or_default();
            let on = On { site, target: &target };
            return Ok(body.is_inside(conn, on, reach).await?);
        }, else {});
        let id = id.unwrap_or_default();
        let target = match self.kind {
            Kind::ItemCreate => return Ok(reach.has_collection(id)),
            Kind::ItemUpdate | Kind::ItemUnpublish | Kind::ItemDelete => Target::item(id),
            Kind::PageUnpublish | Kind::PageTrash => Target::page(id),
            _ => return Ok(false),
        };
        Ok(own_roles::has_in(conn, reach, &target).await?)
    }
}

impl WireBody for NewRequest {
    /// The largest change, with room for the message around it.
    const MAX_BYTES: usize = <PatchItem as WireBody>::MAX_BYTES + 16 * 1024;

    fn validate(&self) -> Res<()> {
        check_note("message", &self.message)?;
        self.ask().validate()
    }
}

fn check_note(field: &'static str, note: &str) -> Res<()> {
    if note.chars().count() > 1000 || note.contains('\0') {
        return Err(Fail::field(field, "Use at most 1000 characters."));
    }
    Ok(())
}

/// A change with everything needed to show it, check it and carry it out.
struct Proposal {
    kind: Kind,
    site: String,
    target: String,
    title: String,
    before: Value,
    /// What the target must still be when this is carried out.
    base: String,
    after: Value,
    /// Of an [`AtOnce`]: its body, and the digest of all that comes of it.
    made: Option<(Value, String)>,
    /// Of a deletion that reaches into other content: the digest of all that it
    /// takes away there. See [`Kind::reaches_further`].
    takes: Option<String>,
}

impl Proposal {
    fn on(&self) -> On<'_> {
        On {
            site: &self.site,
            target: &self.target,
        }
    }

    /// The body of an [`AtOnce`], for `of_kind!`.
    fn body<T: WireBody>(&self) -> Res<T> {
        parsed(self.change().cloned().unwrap_or_default())
    }

    fn change(&self) -> Option<&Value> {
        self.made.as_ref().map(|(change, _)| change)
    }

    /// Drafts that go online with it.
    fn drafts(&self) -> Res<Vec<String>> {
        Ok(of_kind!(self.kind, Body => {
            let body: Body = self.body()?;
            body.drafts(self.on()).into_iter().map(str::to_owned).collect()
        }, else match self.kind {
            Kind::ItemUpdate => vec![self.target.clone()],
            _ => Vec::new(),
        }))
    }

    /// Whoever may change the menu directly may do so with a request too, though
    /// it is sent as a change of the whole look.
    fn permission(&self) -> Permission {
        match self.kind {
            Kind::AppearanceUpdate if appearance::is_menu(&self.before, &self.after) => {
                appearance::MENU
            }
            kind => kind.permission(),
        }
    }
}

/// What a request says beside the content: the plan that ends with it.
const PLANNED: &str = "planned";

/// A target as visitors have it now.
struct Now {
    /// Title for a request about it.
    title: String,
    shown: Value,
    /// Digest of everything a request about it is based on.
    base: String,
}

impl Now {
    fn new(title: String, shown: Value) -> Self {
        Self {
            base: approvals::digest(&shown),
            title,
            shown,
        }
    }
}

fn parsed<T: WireBody>(change: Value) -> Res<T> {
    // Some say all there is to say with their kind.
    let change = match change {
        Value::Null => json!({}),
        change => change,
    };
    // Each kind keeps the limit of its direct route.
    if change.to_string().len() > T::MAX_BYTES {
        return Err(ApiError::payload_too_large().into());
    }
    let body: T = serde_json::from_value(change)
        .map_err(|_| Fail::field("change", "This change is not valid."))?;
    body.validate()?;
    Ok(body)
}

fn name_of(item: &Item, collection: &Collection) -> String {
    item.title(collection).chars().take(120).collect()
}

async fn proposal(conn: &mut SqliteConnection, site: &str, input: NewRequest) -> Res<Proposal> {
    let target = match input.kind {
        Kind::AppearanceUpdate | Kind::FormCreate => site.to_owned(),
        _ => input.target_id.unwrap_or_default(),
    };
    // A file is named by its hash.
    if input.kind != Kind::MediaDelete {
        validate_id(&target).map_err(|_| ApiError::not_found())?;
    }
    if input.kind == Kind::FormCreate {
        let (name, form) = parsed::<Draft>(input.change)?.proposed()?;
        return Ok(Proposal {
            kind: input.kind,
            site: target,
            target: new_id(),
            title: format!("Open the new form \"{name}\""),
            before: Value::Null,
            base: approvals::digest(&Value::Null),
            after: form,
            made: None,
            takes: None,
        });
    }
    if input.kind == Kind::ItemCreate {
        let collection = collections::get_in(conn, &target)
            .await?
            .filter(|collection| collection.site_id == site)
            .ok_or_else(ApiError::not_found)?;
        let mut item = parsed::<CreateItem>(input.change)?
            .into_item(conn, &target)
            .await?;
        item.status = ItemStatus::Published;
        return Ok(Proposal {
            kind: input.kind,
            site: site.to_owned(),
            title: format!(
                "Publish \"{}\" in {}",
                name_of(&item, &collection),
                collection.name
            ),
            before: Value::Null,
            base: approvals::digest(&Value::Null),
            after: live::snapshot(&item),
            target: item.id,
            made: None,
            takes: None,
        });
    }
    let mut now = current(conn, input.kind, site, &target)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let before = now.shown;
    let after = match input.kind {
        Kind::ItemUpdate => {
            let mut item = items::get_in(conn, &target)
                .await?
                .ok_or_else(ApiError::not_found)?;
            let was_live = item.status == ItemStatus::Published;
            // What the request does not name is not its business, also when
            // somebody has yet to publish it.
            let change = parsed::<PatchItem>(input.change)?.beside(&item);
            change.apply(&mut item)?;
            if !was_live && item.status != ItemStatus::Published {
                return Err(ApiError::unprocessable(
                    "This item is a draft. Save it without a review.",
                )
                .into());
            }
            live::snapshot(&item)
        }
        Kind::AppearanceUpdate => {
            // `create` has checked it; see there.
            if appearance::is_menu(&before, &input.change) {
                now.title = "Change the menu".into();
            }
            input.change
        }
        Kind::ItemUnpublish => {
            let mut after = before.clone();
            after["status"] = json!(ItemStatus::Draft.as_str());
            if let Some(after) = after.as_object_mut() {
                after.remove(PLANNED);
            }
            after
        }
        Kind::ItemDelete => {
            let detach: Detach = match input.change {
                Value::Null => Detach::default(),
                change => serde_json::from_value(change)
                    .map_err(|_| Fail::field("change", "This change is not valid."))?,
            };
            match detach.detach {
                true => json!(detach),
                false => Value::Null,
            }
        }
        Kind::PageUnpublish => json!({ "live": false }),
        Kind::PageHome if before["slug"] == "" => before.clone(),
        Kind::PageHome => json!({ "slug": "", "homePage": before["title"] }),
        Kind::PageTrash => json!({ "live": false, "trashed": true }),
        Kind::FormOpen | Kind::FormClose => {
            let mut form = before.clone();
            form["open"] = json!(input.kind == Kind::FormOpen);
            form
        }
        _ => Value::Null,
    };
    let mut content = before.clone();
    if let Some(content) = content.as_object_mut() {
        content.remove(PLANNED);
    }
    if content == after {
        return Err(ApiError::unprocessable("This change does not change anything.").into());
    }
    Ok(Proposal {
        kind: input.kind,
        site: site.to_owned(),
        target,
        title: now.title,
        before,
        base: now.base,
        after,
        made: None,
        takes: None,
    })
}

/// Make a change that has no draft, look at what comes of it, and take it back.
async fn tried<T: AtOnce>(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    actor: Actor<'_>,
    site: &str,
    input: NewRequest,
) -> Res<Proposal> {
    let body: T = parsed(input.change.clone())?;
    let target = body.target(site, input.target_id.as_deref());
    let target = target.ok_or_else(ApiError::not_found)?;
    // A file is named by its hash.
    if input.kind != Kind::MediaDescribe {
        validate_id(&target).map_err(|_| ApiError::not_found())?;
    }
    let on = On {
        site,
        target: &target,
    };
    body.check(conn, on, user).await?;
    let before = body.face(conn, on).await?;
    let before = before.ok_or_else(ApiError::not_found)?;
    let base = at_once::base_in(conn, &body, on, &before).await?;
    let again: T = parsed(input.change.clone())?;
    let (after, outcome) = at_once::try_in(conn, state, on, actor, (&body, again)).await?;
    let after = after.ok_or_else(ApiError::internal)?;
    if before.shown == after.shown && before.rests_on == after.rests_on {
        return Err(ApiError::unprocessable("This change does not change anything.").into());
    }
    Ok(Proposal {
        kind: input.kind,
        site: site.to_owned(),
        title: before.title.chars().take(MAX_TITLE).collect(),
        before: before.shown,
        base,
        after: after.shown,
        made: Some((input.change, outcome)),
        takes: None,
        target,
    })
}

/// How an item is deleted that others point at.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Detach {
    #[serde(default)]
    detach: bool,
}

/// The target as it is now, with the date it is planned for when carrying this
/// out ends that plan. `None` when it is gone.
async fn current(
    conn: &mut SqliteConnection,
    kind: Kind,
    site: &str,
    target: &str,
) -> Result<Option<Now>, DbError> {
    let mut now = found(conn, kind, site, target).await?;
    let about = match kind {
        Kind::ItemUpdate | Kind::ItemUnpublish | Kind::ItemDelete => Target::item(target),
        Kind::PageUnpublish | Kind::PageTrash => Target::page(target),
        _ => return Ok(now),
    };
    if let (Some(now), Some(plan)) = (&mut now, schedules::plan_in(conn, &about).await?) {
        now.base = approvals::digest(&json!([now.base, plan.publish_at]));
        now.shown[PLANNED] = json!(plan.publish_at);
    }
    Ok(now)
}

async fn found(
    conn: &mut SqliteConnection,
    kind: Kind,
    site: &str,
    target: &str,
) -> Result<Option<Now>, DbError> {
    match kind {
        // Something new has nothing before it.
        Kind::ItemCreate | Kind::FormCreate => Ok(Some(Now::new(String::new(), Value::Null))),
        Kind::ItemUpdate | Kind::ItemUnpublish | Kind::ItemDelete => {
            let Some(item) = items::get_in(conn, target).await? else {
                return Ok(None);
            };
            if kind == Kind::ItemUnpublish && item.live.is_none() {
                return Ok(None);
            }
            let collection = collections::get_in(conn, &item.collection_id)
                .await?
                .filter(|collection| collection.site_id == site);
            Ok(collection.map(|collection| {
                let (name, list) = (name_of(&item, &collection), &collection.name);
                let title = match kind {
                    Kind::ItemDelete => format!("Delete \"{name}\" from {list}"),
                    Kind::ItemUnpublish => format!("Unpublish \"{name}\" in {list}"),
                    _ => format!("Change \"{name}\" in {list}"),
                };
                let shown = live::live_snapshot(&item);
                let mut now = Now::new(title, shown);
                if item.has_unpublished_edits() {
                    // An edit of the draft would go live with the request.
                    now.base = approvals::digest(&json!([now.shown, live::snapshot(&item)]));
                }
                now
            }))
        }
        Kind::AppearanceUpdate => {
            let doc = appearance::load_in(conn, target).await?;
            Ok(Some(Now::new(
                "Change the site appearance".into(),
                json!(doc),
            )))
        }
        Kind::PageHome => {
            let row: Option<(String, String, Option<String>)> = sqlx::query_as(
                "SELECT p.published_title, p.published_slug,
                    (SELECT h.published_title FROM pages h WHERE h.site_id = p.site_id
                     AND h.published_slug = '' AND h.published_at IS NOT NULL
                     AND h.deleted_at IS NULL)
                 FROM pages p
                 WHERE p.id = ? AND p.site_id = ? AND p.published_at IS NOT NULL
                   AND p.deleted_at IS NULL",
            )
            .bind(target)
            .bind(site)
            .fetch_optional(conn)
            .await?;
            Ok(row.map(|(name, slug, home)| {
                let title = format!("Make \"{name}\" the home page");
                Now::new(
                    title,
                    json!({ "title": name, "slug": slug, "homePage": home }),
                )
            }))
        }
        Kind::PageUnpublish | Kind::PageTrash => {
            let row: Option<(String, String, Option<String>, Option<i64>)> = sqlx::query_as(
                "SELECT title, slug, published_slug, published_at FROM pages
                 WHERE id = ? AND site_id = ? AND deleted_at IS NULL",
            )
            .bind(target)
            .bind(site)
            .fetch_optional(conn)
            .await?;
            let row = row.filter(|row| kind == Kind::PageTrash || row.3.is_some());
            Ok(row.map(|(name, slug, live_slug, published_at)| {
                let title = if kind == Kind::PageTrash {
                    format!("Move \"{name}\" to the trash")
                } else {
                    format!("Unpublish \"{name}\"")
                };
                let page = json!({
                    "title": name, "slug": live_slug.unwrap_or(slug),
                    "live": published_at.is_some(), "publishedAt": published_at,
                });
                Now::new(title, page)
            }))
        }
        Kind::CollectionDelete => {
            let Some(collection) = collections::get_in(conn, target)
                .await?
                .filter(|collection| collection.site_id == site)
            else {
                return Ok(None);
            };
            let (items, live, changed): (i64, i64, Option<i64>) = sqlx::query_as(
                "SELECT count(*), coalesce(sum(status = 'published'), 0), max(updated_at)
                 FROM items WHERE collection_id = ?",
            )
            .bind(target)
            .fetch_one(conn)
            .await?;
            let before = json!({
                "name": collection.name, "slug": collection.slug,
                "items": items, "publishedItems": live, "lastChange": changed,
            });
            let title = format!("Delete the content type \"{}\"", collection.name);
            Ok(Some(Now::new(title, before)))
        }
        Kind::FieldDelete => {
            let Some(field) = collections::get_field_in(conn, target).await? else {
                return Ok(None);
            };
            let collection = collections::get_in(conn, &field.collection_id)
                .await?
                .filter(|collection| collection.site_id == site);
            Ok(collection.map(|collection| {
                let title = format!(
                    "Delete the field \"{}\" from {}",
                    field.name, collection.name
                );
                let before = json!({
                    "collection": collection.name, "name": field.name, "key": field.key,
                    "type": field.field_type,
                });
                Now::new(title, before)
            }))
        }
        Kind::FormOpen | Kind::FormClose => {
            let form = forms::shown(conn, site, target).await?;
            Ok(form.map(|form| {
                let verb = if kind == Kind::FormOpen {
                    "Open"
                } else {
                    "Close"
                };
                let name = form["title"].as_str().unwrap_or_default();
                Now::new(format!("{verb} the form \"{name}\""), form)
            }))
        }
        Kind::MediaDelete => {
            let Some(file) = gesso_db::media::get_in(conn, target).await? else {
                return Ok(None);
            };
            let used = usage::find(conn, usage::Target::Media(target)).await?;
            let places: Vec<String> = used.places.iter().map(usage::Place::name).collect();
            let name = file.original_name;
            Ok(Some(Now::new(
                format!("Delete the file \"{name}\""),
                json!({ "name": name, "usedIn": places }),
            )))
        }
        // Each has its own `AtOnce::face`.
        _ => Ok(None),
    }
}

/// Carry the change out. The caller has checked that the target still is what
/// it was. `writer` wrote what it says.
async fn apply(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    writer: Option<&str>,
    proposal: &Proposal,
) -> Res<()> {
    let target = proposal.target.as_str();
    let writer = writer.unwrap_or(actor.user);
    match proposal.kind {
        // `agreed` makes them.
        _ if proposal.made.is_some() => return Err(ApiError::internal().into()),
        Kind::ItemCreate => {
            let mut item = restored(&proposal.after, target)?;
            item.created_by = Some(writer.to_owned());
            live::create_item(conn, state, actor, item).await?;
        }
        Kind::ItemUpdate => {
            let item = restored(&proposal.after, target)?;
            let approval = Approval::Bypassed;
            live::put_item(conn, state, actor, writer, &item, approval, None).await?;
        }
        Kind::ItemUnpublish => {
            crate::publish::take_down(conn, state, actor, &Target::item(target)).await?;
        }
        Kind::ItemDelete => {
            let detach = proposal.after["detach"] == true;
            move_to_trash(conn, state, actor, &Target::item(target), detach).await?;
        }
        Kind::AppearanceUpdate => {
            let next: Appearance =
                serde_json::from_value(proposal.after.clone()).map_err(DbError::from)?;
            appearance::write_in(conn, actor, target, next).await?;
        }
        Kind::PageUnpublish => {
            crate::publish::take_down(conn, state, actor, &Target::page(target)).await?;
        }
        Kind::PageHome => {
            crate::publish::set_home(conn, actor, target).await?;
        }
        Kind::PageTrash => {
            move_to_trash(conn, state, actor, &Target::page(target), false).await?;
        }
        Kind::CollectionDelete => {
            let collection = collections::get_in(conn, target)
                .await?
                .ok_or(DbError::NotFound)?;
            live::check_unused(conn, &collection).await?;
            live::delete_collection(conn, actor, target).await?;
        }
        Kind::FieldDelete => live::delete_field(conn, actor, target).await?,
        Kind::FormCreate => {
            forms::create_proposed(conn, actor, &proposal.site, target, &proposal.after).await?;
        }
        Kind::FormOpen => forms::set_open(conn, actor, target, true).await?,
        Kind::FormClose => forms::set_open(conn, actor, target, false).await?,
        Kind::MediaDelete => {
            let file = gesso_db::media::get_in(conn, target)
                .await?
                .ok_or(DbError::NotFound)?;
            media::delete_row(conn, actor, &file).await?;
        }
        _ => return Err(ApiError::internal().into()),
    }
    Ok(())
}

/// Whether an [`AtOnce`] would do today exactly what it did when somebody asked
/// for it: the same lines, and the same everywhere else. It is made on trial, by
/// whoever asked.
async fn agreed(
    conn: &mut SqliteConnection,
    state: &AppState,
    writer: Actor<'_>,
    proposal: &Proposal,
) -> Res<bool> {
    let Some((_, outcome)) = &proposal.made else {
        return Err(ApiError::internal().into());
    };
    let on = proposal.on();
    let (before, after, now) = of_kind!(proposal.kind, Body => {
        let body: Body = proposal.body()?;
        let before = body.face(&mut *conn, on).await?;
        let bodies = (&body, proposal.body::<Body>()?);
        let (after, now) = at_once::try_in(conn, state, on, writer, bodies).await?;
        (before, after, now)
    }, else return Err(ApiError::internal().into()));
    let (Some(before), Some(after)) = (before, after) else {
        return Ok(false);
    };
    let lines = |before: &Value, after: &Value| {
        let mut lines = Vec::new();
        diff("", before, after, &mut lines);
        lines
    };
    let same = lines(&before.shown, &after.shown) == lines(&proposal.before, &proposal.after);
    Ok(same && now == *outcome)
}

fn restored(snapshot: &Value, id: &str) -> Res<Item> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Stored {
        collection_id: String,
        slug: String,
        status: ItemStatus,
        data: Map<String, Value>,
        #[serde(default)]
        seo: Map<String, Value>,
    }
    let stored: Stored = serde_json::from_value(snapshot.clone()).map_err(DbError::from)?;
    Ok(Item {
        id: id.to_owned(),
        collection_id: stored.collection_id,
        slug: stored.slug,
        data: stored.data,
        seo: stored.seo,
        status: stored.status,
        ..Item::default()
    })
}

fn digest_of(proposal: &Proposal) -> String {
    approvals::digest(&json!([
        proposal.kind.as_str(),
        proposal.site,
        proposal.target,
        proposal.base,
        proposal.after,
        proposal.made,
        proposal.takes,
    ]))
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(mut input): Wire<NewRequest>,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::Edit)?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    if input.kind == Kind::AppearanceUpdate {
        // Not in the transaction: this may fetch a web font.
        let mut next: Appearance = parsed(input.change.take())?;
        appearance::prepare(&state, &user, &site, &mut next).await?;
        input.change = json!(next);
    }
    let mut tx = user.begin(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !input.is_inside(&mut tx, &site, &user.0.reach()).await? {
        return Err(ApiError::outside().into());
    }
    let id = file_in(&mut tx, &state, Some(&user), actor, &site, input).await?;
    let view = view(&mut tx, &id, &user).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok((StatusCode::CREATED, Json(view)))
}

/// Store a request that waits for somebody who may approve, and tell them.
/// Without a `user` it can only be about the look.
async fn file_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: Option<&AuthUser>,
    actor: Actor<'_>,
    site: &str,
    mut input: NewRequest,
) -> Res<String> {
    let message = input.message.trim().to_owned();
    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM review_requests WHERE site_id = ? AND status = 'pending'",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await
    .map_err(DbError::from)?;
    if waiting >= MAX_PENDING {
        return Err(ApiError::conflict(
            "Too many requests are waiting. Decide some of them first.",
        )
        .into());
    }
    let ask = input.ask();
    let corrects = input.corrects.take();
    let kind = input.kind;
    let proposal = of_kind!(kind, Body => {
        let user = user.ok_or_else(ApiError::internal)?;
        tried::<Body>(conn, state, user, actor, site, input).await?
    }, else checked(conn, state, actor, site, input).await?);
    let corrects = match corrects {
        Some(id) => corrected_in(conn, &id, actor.user).await?,
        None => None,
    };
    replace_in(conn, &proposal, actor.user).await?;
    let id = new_id();
    let mut payload = json!({ "before": proposal.before, "after": proposal.after });
    if let Some((change, outcome)) = &proposal.made {
        payload["change"] = change.clone();
        payload["outcome"] = json!(outcome);
    }
    if let Some(takes) = &proposal.takes {
        payload["takes"] = json!(takes);
    }
    sqlx::query(
        "INSERT INTO review_requests
            (id, site_id, kind, target_id, title, payload, base, digest, message,
             requested_by, requested_at, due_on, corrects)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(site)
    .bind(proposal.kind.as_str())
    .bind(&proposal.target)
    .bind(&proposal.title)
    .bind(payload.to_string())
    .bind(&proposal.base)
    .bind(digest_of(&proposal))
    .bind(&message)
    .bind(actor.user)
    .bind(gesso_db::now_ms())
    .bind(&ask.due_on)
    .bind(corrects)
    .execute(&mut *conn)
    .await
    .map_err(DbError::from)?;
    if !ask.reviewers.is_empty() {
        let asker = access_in(conn, Some(actor.user), &id).await?;
        let needed = proposal.permission();
        let drafts = proposal.drafts()?;
        let could = could_in(conn, actor.user, asker, needed, &drafts).await?;
        ask.keep_in(conn, &id, &could).await?;
    }
    let detail = ask.detail();
    let step = Step {
        detail: &detail,
        event: "review.submit",
        hook: "review.submitted",
        kind: notify::Kind::RequestSubmitted,
        note: &message,
    };
    announce(conn, state, actor, &id, &proposal, &step, ask.to()).await?;
    Ok(id)
}

/// A change with a way of its own. It is tried and taken back, so that one which
/// cannot work is refused now and not when somebody approves it.
async fn checked(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    site: &str,
    input: NewRequest,
) -> Res<Proposal> {
    let mut proposal = proposal(conn, site, input).await?;
    if proposal.kind.reaches_further() {
        proposal.takes = Some(taken(conn, state, actor, &proposal).await?);
        return Ok(proposal);
    }
    let mut trial = conn.begin().await.map_err(DbError::from)?;
    apply(&mut trial, state, actor, None, &proposal).await?;
    if matches!(proposal.kind, Kind::ItemCreate | Kind::ItemUpdate) {
        // Rich text is cleaned on the way in. The reviewer sees what is saved.
        let item = items::get_in(&mut trial, &proposal.target).await?;
        proposal.after = live::snapshot(&item.ok_or(DbError::NotFound)?);
    }
    trial.rollback().await.map_err(DbError::from)?;
    Ok(proposal)
}

/// Names all that a deletion takes away, wherever that is. It is made on trial,
/// by whoever asks for it, and taken back.
async fn taken(
    conn: &mut SqliteConnection,
    state: &AppState,
    asks: Actor<'_>,
    proposal: &Proposal,
) -> Res<String> {
    let mut trial = conn.begin().await.map_err(DbError::from)?;
    let seen = effect::begin_in(&mut trial).await?;
    apply(&mut trial, state, asks, None, proposal).await?;
    let takes = seen.digest_in(&mut trial, asks.user).await?;
    trial.rollback().await.map_err(DbError::from)?;
    Ok(takes)
}

/// A second request by the same person for the same thing replaces the first
/// when it says all that the first one said. A part more is a request beside it:
/// what somebody asked for does not go away unless they say so. The same goes for
/// one that came back.
async fn replace_in(conn: &mut SqliteConnection, new: &Proposal, by: &str) -> Res<()> {
    let waiting: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT id, payload, status = 'pending' FROM review_requests
         WHERE target_id = ? AND kind = ? AND requested_by = ? AND site_id = ?
           AND (status = 'pending' OR came_back = 1)",
    )
    .bind(&new.target)
    .bind(new.kind.as_str())
    .bind(by)
    .bind(&new.site)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let says = parts(&new.before, &new.after);
    for (id, payload, waits) in waiting {
        let mut old: Value = serde_json::from_str(&payload).map_err(DbError::from)?;
        let covers = parts(&old["before"], &old["after"]).is_subset(&says);
        let same = of_kind!(new.kind, Body => {
            // One of an earlier version may not be readable any more.
            let old = parsed::<Body>(old["change"].take());
            covers && old.is_ok_and(|old| new.body::<Body>().is_ok_and(|new| new.replaces(&old)))
        }, else match new.kind {
            Kind::ItemUpdate | Kind::AppearanceUpdate => covers,
            // There is only one way to do these.
            _ => true,
        });
        match (same, waits) {
            (true, true) => settle(conn, &id, "withdrawn", None, REPLACED).await?,
            (true, false) => leave_in(conn, &id).await?,
            (false, _) => {}
        }
    }
    Ok(())
}

/// The parts of something that a change is about. A list is one part.
fn parts(before: &Value, after: &Value) -> BTreeSet<Vec<String>> {
    fn add(at: &[String], before: &Value, after: &Value, out: &mut BTreeSet<Vec<String>>) {
        let empty = Map::new();
        let (old, new) = match (before, after) {
            _ if before == after => return,
            (Value::Object(old), Value::Object(new)) => (old, new),
            (Value::Object(old), Value::Null) => (old, &empty),
            (Value::Null, Value::Object(new)) => (&empty, new),
            _ => {
                out.insert(at.to_vec());
                return;
            }
        };
        for key in old.keys().chain(new.keys()) {
            let side = |all: &Map<String, Value>| all.get(key).cloned().unwrap_or_default();
            let at = [at, std::slice::from_ref(key)].concat();
            add(&at, &side(old), &side(new), out);
        }
    }
    let mut out = BTreeSet::new();
    add(&[], before, after, &mut out);
    out
}

/// Whether one of the values that go from `before` to `after` is something else
/// `now`. What is beside them is no part of the change.
fn is_touched(before: &Value, after: &Value, now: &Value) -> bool {
    match (before, after, now) {
        _ if before == after => false,
        (Value::Object(old), Value::Object(new), Value::Object(now)) => {
            let at =
                |all: &Map<String, Value>, key: &String| all.get(key).cloned().unwrap_or_default();
            (old.keys().chain(new.keys()))
                .any(|key| is_touched(&at(old, key), &at(new, key), &at(now, key)))
        }
        (Value::Array(old), Value::Array(new), Value::Array(now)) => (0..old.len().max(new.len()))
            .any(|n| {
                let at = |all: &Vec<Value>| all.get(n).cloned().unwrap_or_default();
                is_touched(&at(old), &at(new), &at(now))
            }),
        _ => before != now,
    }
}

const REPLACED: &str = "Replaced by a newer request.";

/// The earlier request that a new one stands for: it is settled now.
async fn corrected_in(conn: &mut SqliteConnection, id: &str, by: &str) -> Res<Option<String>> {
    let mine: Option<String> =
        sqlx::query_scalar("SELECT status FROM review_requests WHERE id = ? AND requested_by = ?")
            .bind(id)
            .bind(by)
            .fetch_optional(&mut *conn)
            .await
            .map_err(DbError::from)?;
    match mine.as_deref() {
        None => return Ok(None),
        Some("pending") => settle(conn, id, "withdrawn", None, REPLACED).await?,
        Some(_) => leave_in(conn, id).await?,
    }
    Ok(Some(id.to_owned()))
}

/// Whoever asked for it knows what becomes of it, so it is no news any more.
async fn leave_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE review_requests SET came_back = 0 WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE editorial_notifications SET read_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE review_id = ? AND read_at IS NULL
           AND kind IN ('request_declined', 'request_stale')",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The others who can approve such a change that this person asks for.
async fn could_in(
    conn: &mut SqliteConnection,
    me: &str,
    asker: Option<Access>,
    needed: Permission,
    drafts: &[String],
) -> Result<Vec<Reviewer>, DbError> {
    let mut out = Vec::new();
    for person in approvals::reviewers_in(conn).await? {
        if person.id == me {
            continue;
        }
        if !asker.is_some_and(|asker| asker.can(needed)) {
            let rights = own_roles::rights_in(conn, &person.id).await?;
            if !rights.is_some_and(|rights| rights.access().can(needed)) {
                continue;
            }
        }
        if !wrote_in(conn, &person.id, drafts).await? {
            out.push(person);
        }
    }
    Ok(out)
}

/// Whether somebody worked on one of these drafts.
async fn wrote_in(
    conn: &mut SqliteConnection,
    person: &str,
    drafts: &[String],
) -> Result<bool, DbError> {
    for id in drafts {
        // It looks for the id alone.
        if approvals::edited_by(conn, &Target::page(id), person).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Deserialize)]
struct ForWhat {
    kind: Kind,
    /// Drafts that go online with it, with commas between them.
    #[serde(default)]
    drafts: String,
}

/// Whom somebody can ask for the approval of a change of this kind.
async fn reviewers(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(query): Query<ForWhat>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let needed = match query.kind {
        // Nothing but the menu is left to them.
        Kind::AppearanceUpdate if !user.can(Permission::ManageAppearance) => appearance::MENU,
        kind => kind.permission(),
    };
    let drafts = query.drafts.split(',').filter(|id| !id.is_empty());
    let drafts: Vec<String> = drafts
        .take(crate::publish::MAX_WITH)
        .map(str::to_owned)
        .collect();
    // Who worked on what is outside their part of the site is not said.
    let own = own_roles::within_in(&mut conn, &user.0.reach(), &drafts).await?;
    let drafts: Vec<String> = drafts.into_iter().filter(|id| own.contains(id)).collect();
    let (me, asker) = (&user.0.user_id, Some(user.0.access()));
    let all = could_in(&mut conn, me, asker, needed, &drafts).await?;
    Ok(Json(json!({ "reviewers": all })))
}

/// A page that is online, as it will be with this change.
async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path((id, target)): Path<(String, String)>,
) -> Res<impl axum::response::IntoResponse> {
    user.require(Permission::Comment)?;
    let mut tx = user.begin(&state.pool).await?;
    let request = stored(&mut tx, &id).await?;
    let proposal = &request.proposal;
    let target = gesso_db::targets::find_in(&mut tx, &target).await?;
    let target = target.ok_or_else(ApiError::not_found)?;
    let site = gesso_db::targets::info_in(&mut tx, &target).await?;
    if request.status != "pending" || site.is_none_or(|about| about.site_id != proposal.site) {
        return Err(ApiError::not_found().into());
    }
    let ip = String::new();
    let actor = Actor::of(&user, &ip);
    let mut instead = Instead::default();
    of_kind!(proposal.kind, Body => {
        let by = By { actor, writer: actor.user, backer: actor.user };
        let on = proposal.on();
        proposal.body::<Body>()?.make(&mut tx, &state, on, by).await?;
        instead.look = Some(appearance::load_in(&mut tx, &proposal.site).await?);
        instead.setup = gesso_db::locations::setup_in(&mut tx, &proposal.site).await?;
        proposal.body::<Body>()?.seen(on, &mut instead);
    }, else match proposal.kind {
        Kind::AppearanceUpdate => {
            let look = serde_json::from_value(proposal.after.clone());
            instead.look = Some(look.map_err(DbError::from)?);
        }
        _ => return Err(ApiError::not_found().into()),
    });
    tx.rollback().await.map_err(DbError::from)?;
    crate::publish::with_change(&state, &target, instead).await
}

/// Ask for an approval of another menu or look, which has been checked. For
/// somebody who may make the change on a site that asks for none.
pub(crate) async fn ask_for_look(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    site: &str,
    look: &Appearance,
    message: &str,
) -> Res<()> {
    let input = NewRequest {
        kind: Kind::AppearanceUpdate,
        target_id: None,
        change: json!(look),
        message: message.to_owned(),
        reviewers: Vec::new(),
        due_on: None,
        corrects: None,
    };
    file_in(conn, state, None, actor, site, input)
        .await
        .map(drop)
}

/// The request that waits with this message and with a look that `says` what
/// somebody asks about.
pub(crate) async fn look_waiting_in(
    conn: &mut SqliteConnection,
    site: &str,
    message: &str,
    says: impl Fn(&Appearance) -> bool,
) -> Result<Option<String>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, payload FROM review_requests
         WHERE site_id = ? AND kind = ? AND status = 'pending' AND message = ?",
    )
    .bind(site)
    .bind(Kind::AppearanceUpdate.as_str())
    .bind(message.trim())
    .fetch_all(conn)
    .await?;
    for (id, payload) in rows {
        let mut payload: Value = serde_json::from_str(&payload)?;
        if says(&serde_json::from_value(payload["after"].take())?) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Whether another menu or look that this person asked for waits.
pub(crate) async fn asks_for_look_in(
    conn: &mut SqliteConnection,
    site: &str,
    user: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM review_requests
                        WHERE site_id = ? AND kind = ? AND requested_by = ?
                          AND status = 'pending')",
    )
    .bind(site)
    .bind(Kind::AppearanceUpdate.as_str())
    .bind(user)
    .fetch_one(conn)
    .await?)
}

/// Take a request back with the suggestion that it came from.
pub(crate) async fn withdraw_look_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
    note: &str,
) -> Result<(), DbError> {
    let me = Some(actor.user);
    settle(conn, id, "withdrawn", me, note).await?;
    let kind = Some(Kind::AppearanceUpdate.as_str());
    audit::record(conn, "review.withdraw", me, Some(id), actor.ip, kind).await
}

struct Step<'a> {
    event: &'static str,
    hook: &'static str,
    kind: notify::Kind,
    note: &'a str,
    /// What a message says besides.
    detail: &'a str,
}

/// Record a step, pass it to the webhooks, and tell `to`.
async fn announce(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    id: &str,
    proposal: &Proposal,
    step: &Step<'_>,
    to: To<'_>,
) -> Res<()> {
    audit::record(
        &mut *conn,
        step.event,
        Some(actor.user),
        Some(id),
        actor.ip,
        Some(proposal.kind.as_str()),
    )
    .await?;
    let by = notify::name_of(conn, actor.user).await?;
    let event = Event::Named {
        name: step.hook,
        data: json!({
            "type": "request", "requestId": id, "kind": proposal.kind.as_str(),
            "targetId": proposal.target, "siteId": proposal.site, "title": proposal.title,
            "by": by, "note": step.note,
        }),
    };
    crate::webhooks::queue_in(conn, &event).await?;
    let notice = Notice {
        kind: step.kind,
        site: &proposal.site,
        title: &proposal.title,
        about: About::Request(id),
        actor: Some(actor.user),
        detail: step.detail,
        quote: step.note,
    };
    notify::send(conn, state, &notice, to).await?;
    Ok(())
}

struct Stored {
    proposal: Proposal,
    digest: String,
    status: String,
    requested_by: Option<String>,
    /// What the requester may do today.
    requester: Option<Access>,
}

async fn stored(conn: &mut SqliteConnection, id: &str) -> Res<Stored> {
    validate_id(id).map_err(|_| ApiError::not_found())?;
    Ok(stored_in(conn, id).await?)
}

async fn stored_in(conn: &mut SqliteConnection, id: &str) -> Result<Stored, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        site_id: String,
        kind: String,
        target_id: String,
        title: String,
        payload: String,
        base: String,
        digest: String,
        status: String,
        requested_by: Option<String>,
    }
    #[derive(Deserialize)]
    struct Payload {
        before: Value,
        after: Value,
        #[serde(default)]
        change: Value,
        outcome: Option<String>,
        takes: Option<String>,
    }
    let row: Row = sqlx::query_as(
        "SELECT r.site_id, r.kind, r.target_id, r.title, r.payload, r.base, r.digest, r.status,
                r.requested_by
         FROM review_requests r WHERE r.id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(DbError::NotFound)?;
    let payload: Payload = serde_json::from_str(&row.payload)?;
    Ok(Stored {
        proposal: Proposal {
            kind: Kind::parse(&row.kind)?,
            site: row.site_id,
            target: row.target_id,
            title: row.title,
            before: payload.before,
            base: row.base,
            after: payload.after,
            made: payload.outcome.map(|outcome| (payload.change, outcome)),
            takes: payload.takes,
        },
        digest: row.digest,
        status: row.status,
        requester: access_in(conn, row.requested_by.as_deref(), id).await?,
        requested_by: row.requested_by,
    })
}

impl Stored {
    /// Why this person cannot approve it. Nobody approves their own request, or
    /// a draft they worked on, and one of the two must be allowed to make the
    /// change.
    async fn conflict(
        &self,
        conn: &mut SqliteConnection,
        user: &AuthUser,
    ) -> Res<Option<&'static str>> {
        let needed = self.proposal.permission();
        let me = user.0.user_id.as_str();
        let drafts = self.proposal.drafts()?;
        Ok(if self.requested_by.as_deref() == Some(me) {
            Some("submitted")
        } else if wrote_in(conn, me, &drafts).await? {
            Some("edited")
        } else if !user.can(needed) && !self.requester.is_some_and(|who| who.can(needed)) {
            Some(match needed {
                Permission::ManageAppearance | Permission::ManageSchema => "design",
                _ => "permission",
            })
        } else {
            None
        })
    }

    /// Whether the target is no longer what it was when this was proposed.
    async fn outdated(&self, conn: &mut SqliteConnection) -> Res<bool> {
        let proposal = &self.proposal;
        of_kind!(proposal.kind, Body => {
            let (body, on) = (proposal.body::<Body>()?, proposal.on());
            let Some(now) = at_once::unless_gone(body.face(conn, on).await)?.flatten() else {
                return Ok(true);
            };
            if is_touched(&proposal.before, &proposal.after, &now.shown) {
                return Ok(true);
            }
            let base = at_once::unless_gone(at_once::base_in(conn, &body, on, &now).await)?;
            return Ok(base.is_none_or(|base| base != proposal.base));
        }, else {});
        let now = current(conn, proposal.kind, &proposal.site, &proposal.target).await?;
        Ok(now.is_none_or(|now| now.base != proposal.base))
    }
}

/// Text by others than whoever asks that goes online with an item: what waits
/// in its draft, and what a new one repeats of theirs.
async fn others_in(conn: &mut SqliteConnection, stored: &Stored) -> Res<Vec<Others>> {
    let proposal = &stored.proposal;
    let asks = stored.requested_by.as_deref().unwrap_or_default();
    if proposal.made.is_some() {
        let mut all: Vec<Others> = Vec::new();
        for id in proposal.drafts()? {
            let Some(draft) = gesso_db::targets::find_in(conn, &id).await? else {
                continue;
            };
            let wrote = gesso_db::pending::authors_in(conn, &draft).await?;
            for who in crate::publish::but_me_in(conn, asks, wrote).await? {
                if !all.contains(&who) {
                    all.push(who);
                }
            }
        }
        return Ok(all);
    }
    if !matches!(proposal.kind, Kind::ItemCreate | Kind::ItemUpdate) {
        return Ok(Vec::new());
    }
    let after = restored(&proposal.after, &proposal.target)?;
    let item = match items::get_in(conn, &proposal.target).await? {
        Some(now) => Item {
            slug: after.slug,
            data: after.data,
            seo: after.seo,
            ..now
        },
        None => after,
    };
    let after = Doc::Item {
        site_id: proposal.site.clone(),
        item: Box::new(item),
    };
    let target = Target::item(&proposal.target);
    let all = gesso_db::pending::authors_after_in(conn, &target, &after).await?;
    Ok(crate::publish::but_me_in(conn, asks, all).await?)
}

/// Text by others than whoever asks that waits in the draft, in a field that
/// the request fills with something else. It would never be published.
async fn replaced_in(conn: &mut SqliteConnection, stored: &Stored) -> Res<Vec<Value>> {
    let proposal = &stored.proposal;
    if proposal.kind != Kind::ItemUpdate {
        return Ok(Vec::new());
    }
    let Some(draft) = items::get_in(conn, &proposal.target).await? else {
        return Ok(Vec::new());
    };
    let live = draft.live.as_ref().map(|_| live::live_snapshot(&draft));
    let target = Target::item(&proposal.target);
    let asks = stored.requested_by.as_deref().unwrap_or_default();
    let mut out = Vec::new();
    // The name of a field here, and in the log of who wrote what.
    let node = draft.node();
    for (field, says) in &node.props {
        let path = match field.strip_prefix('$') {
            Some(beside) => beside.to_owned(),
            None => format!("data.{field}"),
        };
        let at = |all: &Value| {
            all.pointer(&format!("/{}", path.replace('.', "/")))
                .cloned()
        };
        let known = live.as_ref().and_then(&at);
        if known.as_ref() == Some(says) || at(&proposal.after).as_ref() == Some(says) {
            continue;
        }
        let theirs = gesso_db::pending::authors_of_in(conn, &target, &[field]).await?;
        let by = crate::publish::but_me_in(conn, asks, theirs).await?;
        if !by.is_empty() {
            out.push(json!({ "path": path, "text": says, "by": by }));
        }
    }
    Ok(out)
}

async fn view(conn: &mut SqliteConnection, id: &str, user: &AuthUser) -> Res<Value> {
    let stored = stored(conn, id).await?;
    let summary: Summary = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SUMMARY} WHERE r.id = ?")))
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .map_err(DbError::from)?;
    let pending = stored.status == "pending";
    let decides = pending && user.can(Permission::Approve);
    let conflict = match decides {
        true => stored.conflict(conn, user).await?,
        false => None,
    };
    let mine = stored.requested_by.as_deref() == Some(user.0.user_id.as_str());
    let mut changes = Vec::new();
    let proposal = &stored.proposal;
    let before = match proposal.kind {
        // Visitors get nothing of a closed form, so all of it is new to them.
        Kind::FormOpen => &Value::Null,
        _ => &proposal.before,
    };
    diff("", before, &proposal.after, &mut changes);
    let more = changes.len().saturating_sub(MAX_DIFF);
    changes.truncate(MAX_DIFF);
    let mut view = json!(summary);
    view["digest"] = json!(stored.digest);
    view["changes"] = json!(changes);
    view["moreChanges"] = json!(more);
    let outdated = pending && stored.outdated(conn).await?;
    view["outdated"] = json!(outdated);
    view["waiting"] = json!(match pending && !outdated {
        true => others_in(conn, &stored).await?,
        false => Vec::new(),
    });
    view["replaces"] = json!(match pending && !outdated {
        true => replaced_in(conn, &stored).await?,
        false => Vec::new(),
    });
    view["canApprove"] = json!(decides && conflict.is_none());
    view["conflict"] = json!(conflict);
    view["nobodyElse"] = json!(match (&stored.requested_by, conflict) {
        (Some(asker), Some(_)) => {
            let (needed, drafts) = (proposal.permission(), proposal.drafts()?);
            let could = could_in(conn, asker, stored.requester, needed, &drafts).await?;
            could.is_empty()
        }
        _ => false,
    });
    view["canDecline"] = json!(decides && !mine);
    view["canWithdraw"] = json!(pending && (mine || user.can(Permission::BypassApproval)));
    view["asked"] = json!(approvals::asked_in(conn, id).await?);
    view["look"] = match pending && !outdated {
        true => look_of(conn, &stored.proposal, id).await?,
        false => said_of(conn, &stored.proposal, id).await,
    };
    // For whoever asked for it, to correct it or to ask once more.
    if let Some(change) = stored.proposal.change().filter(|_| mine) {
        view["change"] = change.clone();
    }
    Ok(view)
}

/// What whoever asked for it was shown besides the differences.
async fn look_of(conn: &mut SqliteConnection, proposal: &Proposal, id: &str) -> Res<Value> {
    of_kind!(proposal.kind, Body => {
        let body: Body = proposal.body()?;
        body.look(conn, proposal.on(), id).await
    }, else match proposal.kind {
        Kind::AppearanceUpdate => {
            Ok(appearance::front_frame(conn, &proposal.site, "", id).await?)
        }
        _ => Ok(Value::Null),
    })
}

/// What was asked for, in the words of a change for many locations. How many it
/// would reach by now says nothing about one that is decided.
async fn said_of(conn: &mut SqliteConnection, proposal: &Proposal, id: &str) -> Value {
    if proposal.kind != Kind::LocationChange {
        return Value::Null;
    }
    // Something that it was about may be gone. Then the lines have to do.
    let look = look_of(conn, proposal, id).await.unwrap_or_default();
    match look.get("change") {
        Some(change) => json!({
            "change": change, "field": look["field"], "entry": look["entry"],
        }),
        None => Value::Null,
    }
}

/// List every value that differs, by path.
fn diff(path: &str, before: &Value, after: &Value, out: &mut Vec<Value>) {
    let join = |key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    if before == after {
        return;
    }
    let absent = Value::Null;
    match (before, after) {
        (Value::Object(old), Value::Object(new)) => {
            for (key, value) in old {
                diff(&join(key), value, new.get(key).unwrap_or(&absent), out);
            }
            for (key, value) in new.iter().filter(|(key, _)| !old.contains_key(*key)) {
                diff(&join(key), &absent, value, out);
            }
        }
        (Value::Array(old), Value::Array(new)) => {
            for index in 0..old.len().max(new.len()) {
                let (old, new) = (old.get(index), new.get(index));
                let path = join(&(index + 1).to_string());
                diff(&path, old.unwrap_or(&absent), new.unwrap_or(&absent), out);
            }
        }
        (Value::Object(old), _) if after.is_null() && !old.is_empty() => {
            for (key, value) in old {
                diff(&join(key), value, &absent, out);
            }
        }
        (_, Value::Object(new)) if before.is_null() && !new.is_empty() => {
            for (key, value) in new {
                diff(&join(key), &absent, value, out);
            }
        }
        _ => out.push(json!({ "path": path, "before": before, "after": after })),
    }
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    Ok(Json(view(&mut conn, &id, &user).await?))
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Approve,
    Decline,
    Withdraw,
    /// Of a request that came back: whoever sent it does not send it again.
    Leave,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    action: Action,
    /// The digest of the request as it was shown.
    digest: String,
    #[serde(default)]
    note: String,
}

impl WireBody for Decision {
    const MAX_BYTES: usize = 8 * 1024;

    fn validate(&self) -> Res<()> {
        check_note("note", &self.note)
    }
}

async fn decide(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(input): Wire<Decision>,
) -> Res<Json<Value>> {
    user.require(match input.action {
        Action::Withdraw | Action::Leave => Permission::Comment,
        Action::Approve | Action::Decline => Permission::Approve,
    })?;
    // In a task, so that a dropped request does not leave the change without
    // the files and the rebuild that belong to it.
    let task = tokio::spawn(async move { settle_as(&state, &user, ip, &id, &input).await });
    task.await.map_err(|_| ApiError::internal())?
}

async fn settle_as(
    state: &AppState,
    user: &AuthUser,
    ip: IpAddr,
    id: &str,
    input: &Decision,
) -> Res<Json<Value>> {
    // The lock on a file comes before the database, as in every upload.
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let asked = stored(&mut conn, id).await?.proposal;
    drop(conn);
    let deletes = input.action == Action::Approve && asked.kind == Kind::MediaDelete;
    let locks = &state.media.locks;
    let _lock = match deletes {
        true => Some(
            locks
                .lock_timeout(&asked.target, crate::media::HASH_LOCK_WAIT)
                .await
                .map_err(|_| ApiError::busy())?,
        ),
        false => None,
    };
    let mut tx = user.begin(&state.pool).await?;
    let request = stored(&mut tx, id).await?;
    if input.action == Action::Leave {
        if request.requested_by.as_deref() != Some(user.0.user_id.as_str()) {
            return Err(ApiError::forbidden("Somebody else asked for this.").into());
        }
        leave_in(&mut tx, id).await?;
        let result = view(&mut tx, id, user).await?;
        tx.commit().await.map_err(DbError::from)?;
        return Ok(Json(result));
    }
    if request.status != "pending" {
        return Err(ApiError::conflict("This request was already decided.").into());
    }
    if request.digest != input.digest {
        return Err(ApiError::conflict("Reload the request before deciding.").into());
    }
    let me = user.0.user_id.as_str();
    let mine = request.requested_by.as_deref() == Some(me);
    let ip = ip.to_string();
    let actor = Actor::of(user, &ip);
    let note = input.note.trim();
    let mut file = None;
    let (status, step) = match input.action {
        Action::Approve => {
            match request.conflict(&mut tx, user).await? {
                Some("submitted") => {
                    return Err(
                        ApiError::forbidden("Someone else must approve your request.").into(),
                    )
                }
                Some("edited") => {
                    return Err(ApiError::forbidden(
                        "You worked on this draft. Someone else must approve it.",
                    )
                    .into())
                }
                Some("design") => {
                    return Err(ApiError::forbidden(
                        "Neither of you may make this change. Somebody who may change the design must approve it.",
                    )
                    .into())
                }
                Some(_) => {
                    return Err(ApiError::forbidden(
                        "Neither of you may make this change. An editor must approve it.",
                    )
                    .into())
                }
                None => {}
            }
            if request.outdated(&mut tx).await? {
                return void(tx, state, id, &request).await;
            }
            if deletes {
                file = gesso_db::media::get_in(&mut tx, &asked.target).await?;
            }
            let writer = request.requested_by.as_deref();
            let asked = Actor {
                user: writer.unwrap_or(me),
                ip: actor.ip,
            };
            if request.proposal.made.is_some() {
                let needed = request.proposal.permission();
                let backs = request.requester.is_some_and(|who| who.can(needed));
                let writer = writer.unwrap_or(me);
                let by = By {
                    actor,
                    writer,
                    backer: if backs { writer } else { me },
                };
                if !agreed(&mut tx, state, asked, &request.proposal).await? {
                    return void(tx, state, id, &request).await;
                }
                let proposal = &request.proposal;
                of_kind!(proposal.kind, Body => {
                    let body: Body = proposal.body()?;
                    body.make(&mut tx, state, proposal.on(), by).await?;
                }, else return Err(ApiError::internal().into()));
            } else {
                let proposal = &request.proposal;
                // One of an earlier version does not say what it takes away.
                if proposal.kind.reaches_further()
                    && proposal.takes != Some(taken(&mut tx, state, asked, proposal).await?)
                {
                    return void(tx, state, id, &request).await;
                }
                apply(&mut tx, state, actor, writer, proposal).await?;
            }
            let step = Step {
                event: "review.approve",
                hook: "review.approved",
                kind: notify::Kind::RequestApproved,
                note,
                detail: "",
            };
            ("approved", Some(step))
        }
        Action::Decline => {
            if mine {
                return Err(ApiError::forbidden("Withdraw your own request instead.").into());
            }
            // Nothing is wrong with it but its age: that needs no words.
            if note.is_empty() && request.outdated(&mut tx).await? {
                void_in(&mut tx, state, id, &request).await?;
                let result = view(&mut tx, id, user).await?;
                tx.commit().await.map_err(DbError::from)?;
                return Ok(Json(result));
            }
            let step = Step {
                event: "review.decline",
                hook: "review.declined",
                kind: notify::Kind::RequestDeclined,
                note,
                detail: "",
            };
            ("declined", Some(step))
        }
        Action::Withdraw => {
            if !mine {
                user.require(Permission::BypassApproval)?;
            }
            ("withdrawn", None)
        }
        Action::Leave => return Err(ApiError::internal().into()),
    };
    settle(&mut tx, id, status, Some(me), note).await?;
    match &step {
        Some(step) => {
            let to: Vec<String> = request.requested_by.iter().cloned().collect();
            let to = To::People(&to);
            announce(&mut tx, state, actor, id, &request.proposal, step, to).await?;
        }
        None => {
            let kind = Some(request.proposal.kind.as_str());
            let (who, address) = (Some(me), actor.ip);
            audit::record(&mut *tx, "review.withdraw", who, Some(id), address, kind).await?;
            // Somebody else took it away from whoever asked for it.
            if let Some(asker) = request.requested_by.as_ref().filter(|_| !mine) {
                let notice = Notice {
                    kind: notify::Kind::RequestDeclined,
                    site: &request.proposal.site,
                    title: &request.proposal.title,
                    about: About::Request(id),
                    actor: Some(me),
                    detail: "",
                    quote: note,
                };
                let to = To::People(std::slice::from_ref(asker));
                notify::send(&mut tx, state, &notice, to).await?;
            }
        }
    }
    let result = view(&mut tx, id, user).await?;
    let owed = crate::publish::owe_if(state, status == "approved");
    if let Some(file) = &file {
        media::going(state, &file.id).await;
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(state);
    if let Some(file) = &file {
        media::remove_files(state, file).await;
    }
    owed.pay().await;
    Ok(Json(result))
}

async fn settle(
    conn: &mut SqliteConnection,
    id: &str,
    status: &str,
    by: Option<&str>,
    note: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE review_requests SET status = ?1, reviewed_by = ?2, reviewed_at = ?3, note = ?4,
            came_back = ?1 IN ('declined', 'stale') AND requested_by IS NOT NULL
         WHERE id = ?5 AND status = 'pending'",
    )
    .bind(status)
    .bind(by)
    .bind(gesso_db::now_ms())
    .bind(note)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // Nobody is asked any more.
    approvals::ask_in(conn, id, &[]).await
}

/// [`void_in`], and report the conflict.
async fn void(
    mut tx: gesso_db::Tx,
    state: &AppState,
    id: &str,
    request: &Stored,
) -> Res<Json<Value>> {
    void_in(&mut tx, state, id, request).await?;
    tx.commit().await.map_err(DbError::from)?;
    Err(ApiError::conflict(
        "The site changed after this was requested. It has to be requested again.",
    )
    .into())
}

/// The target changed after this was proposed. Close it and tell the requester.
async fn void_in(
    tx: &mut SqliteConnection,
    state: &AppState,
    id: &str,
    request: &Stored,
) -> Res<()> {
    const WHY: &str = "It changed on the site after this was requested.";
    settle(tx, id, "stale", None, WHY).await?;
    if let Some(requester) = &request.requested_by {
        let notice = Notice {
            kind: notify::Kind::RequestStale,
            site: &request.proposal.site,
            title: &request.proposal.title,
            about: About::Request(id),
            actor: None,
            detail: WHY,
            quote: "",
        };
        let to = To::People(std::slice::from_ref(requester));
        notify::send(tx, state, &notice, to).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_lists_each_value_that_differs() {
        let mut out = Vec::new();
        let before = json!({ "a": 1, "b": { "c": "x", "d": [1, 2] }, "gone": true });
        let after = json!({ "a": 1, "b": { "c": "y", "d": [1, 3, 4] }, "new": { "e": 5 } });
        diff("", &before, &after, &mut out);
        let paths: Vec<&str> = out.iter().filter_map(|c| c["path"].as_str()).collect();
        assert_eq!(paths, ["b.c", "b.d.2", "b.d.3", "gone", "new.e"]);
        assert_eq!(out[1], json!({ "path": "b.d.2", "before": 2, "after": 3 }));
    }
}
