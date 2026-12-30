//! Editor routes for sites and lists of pages.

use crate::auth::{AuthUser, Part};
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish;
use axum::extract::{Path, Query, State};
use axum::response::Redirect;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::address::{self, Source};
use gesso_core::content::{validate_id, validate_path, Collection, Site, MAX_NAME_LEN};
use gesso_core::languages::{self, is_rtl, Languages};
use gesso_core::roles::Permission;
use gesso_core::zone::Zone;
use gesso_db::{addresses, audit, collections, own_roles, pages, sites, translations, DbError};
use serde::{Deserialize, Serialize};

const PAGE_DEFAULT: i64 = 50;
const PAGE_MAX: i64 = 200;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/open", get(open))
        .route("/sites", get(list_sites))
        .route("/sites/{site_id}", axum::routing::patch(patch_site))
        .route("/sites/{site_id}/pages", get(list_pages))
        .route("/sites/{site_id}/pages/trashed", get(list_trashed_pages))
}

pub(super) fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

fn page_limit(raw: Option<i64>) -> i64 {
    match raw {
        Some(n) if n > 0 => n.min(PAGE_MAX),
        _ => PAGE_DEFAULT,
    }
}

fn next_after(last: Option<&str>, got: usize, limit: i64) -> Option<String> {
    if got as i64 >= limit {
        last.map(str::to_owned)
    } else {
        None
    }
}

pub(super) async fn require_site(pool: &sqlx::SqlitePool, site_id: &str) -> Res<()> {
    check_id(site_id)?;
    match sites::get(pool, site_id).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found().into()),
    }
}

pub(super) async fn require_collection(pool: &sqlx::SqlitePool, id: &str) -> Res<Collection> {
    check_id(id)?;
    collections::get(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found().into())
}

#[derive(Serialize)]
struct SiteOut {
    id: String,
    name: String,
    domain: String,
    created_at: i64,
    /// What the owner entered.
    #[serde(rename = "publicUrl")]
    public_url: Option<String>,
    /// The address in use: the setting, the server default, or a real domain.
    #[serde(rename = "effectiveUrl")]
    effective_url: Option<String>,
    /// What opens the site: that address once it leads here, else `/`.
    #[serde(rename = "openUrl")]
    open_url: String,
    lang: String,
    /// Every language, the main one first. Absent with only one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    languages: Vec<Tongue>,
    /// Zone of the days and times visitors see. `null` while nobody has chosen
    /// one: it is UTC then.
    #[serde(rename = "timeZone")]
    time_zone: Option<String>,
    /// The site has a `search.json` for a search box.
    search: bool,
}

/// One language of a site.
#[derive(Serialize)]
struct Tongue {
    lang: String,
    /// What it calls itself.
    name: String,
    /// In front of its addresses. Empty for the main one.
    folder: String,
    rtl: bool,
}

impl Tongue {
    fn all(all: &Languages) -> Vec<Self> {
        if !all.several() {
            return Vec::new();
        }
        let each = all.all().map(|lang| Self {
            lang: lang.to_owned(),
            name: all.name(lang),
            folder: all.folder(lang).unwrap_or_default(),
            rtl: is_rtl(lang),
        });
        each.collect()
    }
}

impl SiteOut {
    async fn new(state: &AppState, site: Site) -> Res<Self> {
        let effective = publish::public_url(&site, None, state.config.site_url.as_deref());
        let answers = !effective.is_empty() && publish::answers(state, &effective).await?;
        let open_url = if answers { &effective } else { "/" }.to_owned();
        Ok(Self {
            open_url,
            public_url: publish::configured(&site),
            effective_url: Some(effective).filter(|url| !url.is_empty()),
            lang: publish::language(&site),
            languages: Tongue::all(&Languages::of(&site.settings)),
            time_zone: site.chosen_zone().map(str::to_owned),
            search: publish::searchable(&site),
            id: site.id,
            name: site.name,
            domain: site.domain,
            created_at: site.created_at,
        })
    }
}

#[derive(Serialize)]
struct SitesBody {
    sites: Vec<SiteOut>,
}

#[derive(Serialize)]
struct PagesBody {
    pages: Vec<gesso_core::content::PageSummary>,
    next_after: Option<String>,
    /// More pages than these have the words of a search.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    more: bool,
}

#[derive(Deserialize)]
struct ListQuery {
    after: Option<String>,
    limit: Option<i64>,
    /// Words of the title or address: the pages that fit best, not all.
    q: Option<String>,
    /// Only the page at this address, and one more if that has the same title.
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchSite {
    name: Option<String>,
    /// Empty removes the setting.
    #[serde(rename = "publicUrl")]
    public_url: Option<String>,
    lang: Option<String>,
    /// The other languages, in the order in which visitors choose from them.
    languages: Option<Vec<String>>,
    /// Pages in the folder of a language that comes or goes may change theirs.
    #[serde(rename = "pagesChangeLanguage", default)]
    pages_change_language: bool,
    /// A name like `Europe/Lisbon`, or `UTC`.
    #[serde(rename = "timeZone")]
    time_zone: Option<String>,
    /// What dates of older imports at midnight UTC are, asked for once.
    #[serde(rename = "midnightDates")]
    midnight_dates: Option<MidnightDates>,
    search: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum MidnightDates {
    /// The source named only a day. It stays that day.
    Days,
    /// The source meant this moment.
    Moments,
}

impl WireBody for PatchSite {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        let settings = self.public_url.is_none()
            && self.lang.is_none()
            && self.languages.is_none()
            && self.search.is_none()
            && self.time_zone.is_none();
        if self.name.is_none() && settings {
            return Err(parse_fail());
        }
        if self.name.as_ref().is_some_and(|name| {
            name.trim().is_empty()
                || name.len() > MAX_NAME_LEN
                || name.chars().any(char::is_control)
        }) {
            return Err(Fail::field("name", "invalid site name"));
        }
        if let Some(url) = self.public_url.as_deref().filter(|u| !u.trim().is_empty()) {
            publish::parse_public_url(url).map_err(|e| Fail::field("publicUrl", e))?;
        }
        if self
            .lang
            .as_deref()
            .is_some_and(|l| publish::parse_language(l).is_none())
        {
            return Err(Fail::field(
                "lang",
                "Enter a language code such as en or pt-BR.",
            ));
        }
        let others = self.languages.as_deref().unwrap_or_default();
        if others.len() > languages::MAX_MORE {
            return Err(Fail::field(
                "languages",
                "A site can have at most 30 other languages.",
            ));
        }
        if others.iter().any(|l| languages::parse(l).is_none()) {
            return Err(Fail::field(
                "languages",
                "Enter a language code such as en or pt-BR.",
            ));
        }
        if self
            .time_zone
            .as_deref()
            .is_some_and(|z| Zone::named(z).is_none())
        {
            return Err(Fail::field("timeZone", "Choose a time zone from the list."));
        }
        Ok(())
    }
}

async fn patch_site(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<PatchSite>,
) -> Res<Json<SiteOut>> {
    user.require(Permission::ManageSettings)?;
    check_id(&id)?;
    let mut tx = user.begin(&state.pool).await?;
    let before = sites::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut site = before.clone();
    if let Some(name) = body.name {
        site.name = name.trim().to_owned();
    }
    if let Some(raw) = body.public_url {
        match publish::parse_public_url(&raw) {
            Ok(url) => site.settings.insert(publish::URL_KEY.into(), url.into()),
            Err(_) => site.settings.remove(publish::URL_KEY),
        };
    }
    if let Some(lang) = body.lang.as_deref().and_then(publish::parse_language) {
        site.settings.insert(publish::LANG_KEY.into(), lang.into());
    }
    if let Some(more) = &body.languages {
        let more = more.iter().filter_map(|lang| languages::parse(lang));
        let more: Vec<String> = more.collect();
        match more.is_empty() {
            true => site.settings.remove(languages::MORE_KEY),
            false => site
                .settings
                .insert(languages::MORE_KEY.into(), more.into()),
        };
    }
    speak(&mut tx, &before, &mut site, body.pages_change_language).await?;
    if let Some(zone) = body.time_zone.as_deref().and_then(Zone::named) {
        if zone != before.time_zone() {
            move_days(&mut tx, &id, &zone, body.midnight_dates).await?;
        }
        let name = zone.name().to_owned();
        site.settings
            .insert(gesso_core::content::ZONE_KEY.into(), name.into());
    }
    match body.search {
        Some(true) => site
            .settings
            .insert(publish::SEARCH_KEY.into(), true.into()),
        Some(false) => site.settings.remove(publish::SEARCH_KEY),
        None => None,
    };
    let address = |site: &Site| publish::configured(site).unwrap_or_default();
    let others = |site: &Site| Languages::of(&site.settings).more().join(", ");
    let search = |site: &Site| {
        if publish::searchable(site) {
            "on"
        } else {
            "off"
        }
    };
    let changes = [
        (
            "site.rename",
            audit::changes(&[("name", &before.name, &site.name)]),
        ),
        (
            "site.settings",
            audit::changes(&[
                (
                    "language",
                    &publish::language(&before),
                    &publish::language(&site),
                ),
                ("other languages", &others(&before), &others(&site)),
                (
                    "time zone",
                    before.time_zone().name(),
                    site.time_zone().name(),
                ),
                ("public address", &address(&before), &address(&site)),
                ("search file", search(&before), search(&site)),
            ]),
        ),
    ];
    if changes.iter().all(|(_, detail)| detail.is_empty()) {
        // Somebody settled on UTC: nothing looks different, and nobody is asked
        // again.
        if before.settings != site.settings {
            sites::save_in(&mut tx, &site).await?;
            tx.commit().await.map_err(DbError::from)?;
            return Ok(Json(SiteOut::new(&state, site).await?));
        }
        // What follows asks the database on a connection of its own.
        drop(tx);
        return Ok(Json(SiteOut::new(&state, before).await?));
    }
    bypass
        .live(&mut tx, &user, &id, &id, "site.settings")
        .await?;
    sites::save_in(&mut tx, &site).await?;
    let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    for (event, detail) in &changes {
        if !detail.is_empty() {
            let detail = Some(detail.as_str());
            audit::record(&mut *tx, event, actor, Some(&id), Some(&ip), detail).await?;
        }
    }
    // The name, address and language are part of every page.
    let owed = publish::owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(SiteOut::new(&state, site).await?))
}

/// Bring what is written along when the languages of a site change. A language
/// goes only when nothing is left in it, and a new one needs its folder.
async fn speak(tx: &mut gesso_db::Tx, before: &Site, site: &mut Site, moves: bool) -> Res<()> {
    let was = Languages::of(&before.settings);
    let mut now = Languages::of(&site.settings);
    if was.main() != now.main() {
        // The main one may have been one of the others until now.
        if let Some(own) = was.find(now.main()).map(str::to_owned) {
            if own != was.main() {
                empty(tx, &site.id, &was, &own).await?;
            }
        }
        translations::rename_in(tx, &site.id, was.main(), now.main()).await?;
    }
    for lang in was.more().iter().filter(|lang| now.find(lang).is_none()) {
        empty(tx, &site.id, &was, lang).await?;
        let main = now.name(now.main());
        housed(tx, &site.id, (lang, false), &main, moves).await?;
    }
    for lang in now.more().iter().filter(|lang| was.find(lang).is_none()) {
        let folder = languages::folder(lang);
        let taken = address::served_name(&folder).is_some();
        let route = collections::list_in(tx, &site.id).await?;
        let route = route.iter().find(|c| {
            let route = c.route.as_deref().unwrap_or_default();
            route.split('/').next() == Some(&folder)
        });
        if taken || route.is_some() {
            let name = route.map_or("This site", |c| c.name.as_str());
            return Err(Fail::field(
                "languages",
                format!("{name} already uses the address /{folder}/, which this language needs."),
            ));
        }
        housed(tx, &site.id, (lang, true), &now.name(lang), moves).await?;
    }
    // As they are read: without doubles, and without the main one.
    let more = std::mem::take(&mut now).more().to_vec();
    if !more.is_empty() {
        site.settings
            .insert(languages::MORE_KEY.into(), more.into());
    } else {
        site.settings.remove(languages::MORE_KEY);
    }
    Ok(())
}

/// Refuse to give up a language that something is written in.
async fn empty(tx: &mut gesso_db::Tx, site: &str, all: &Languages, lang: &str) -> Res<()> {
    let count = translations::count_in(tx, site, &languages::folder(lang)).await?;
    if count > 0 {
        return Err(Fail::field(
            "languages",
            format!(
                "There is content in {} ({count}). Move it to the trash before you remove the language.",
                all.name(lang)
            ),
        ));
    }
    Ok(translations::forget_in(tx, site, lang).await?)
}

/// Ask first when pages in the folder of `lang` would count as `becomes` from
/// now on: a page about IT services may be at `/it`, and visitors see at once
/// what language a page says it is in.
async fn housed(
    tx: &mut gesso_db::Tx,
    site: &str,
    (lang, comes): (&str, bool),
    becomes: &str,
    moves: bool,
) -> Res<()> {
    const NAMED: i64 = 5;
    let folder = languages::folder(lang);
    let (pages, count) = translations::housed_in(tx, site, &folder, NAMED).await?;
    let Some(first) = pages.first() else {
        return Ok(());
    };
    if comes && first.tied {
        return Err(Fail::field(
            "languages",
            format!(
                "“{}” is at {} and has translations, so it cannot become {becomes}. Give it another address first.",
                first.title,
                address::url_path(&first.slug)
            ),
        ));
    }
    if moves {
        return Ok(());
    }
    let message = format!(
        "Pages at the address /{folder} would count as {becomes} ({count}), such as “{}”. \
         Say with pagesChangeLanguage that this is right.",
        first.title
    );
    let pages: Vec<_> = pages
        .iter()
        .map(|page| serde_json::json!({ "title": page.title, "path": address::url_path(&page.slug) }))
        .collect();
    Err(Fail::Body(
        axum::http::StatusCode::CONFLICT,
        Box::new(serde_json::json!({
            "error": "pages_change_language",
            "language": becomes,
            "count": count,
            "pages": pages,
            "message": message,
        })),
    ))
}

/// Dates that an import read as a day stay that day. Of older imports nobody
/// knows which ones do, so that is asked instead of guessed.
async fn move_days(
    tx: &mut gesso_db::Tx,
    site: &str,
    zone: &Zone,
    answer: Option<MidnightDates>,
) -> Res<()> {
    let unclear = gesso_db::days::unclear_in(tx, site, zone).await?;
    if let Some(unclear) = unclear {
        let Some(answer) = answer else {
            let at = gesso_core::content::value::utc_from_ms(unclear.at);
            let (title, count) = (unclear.title, unclear.count);
            let message = format!(
                "Dates of {count} imported entries are stored as midnight UTC, such as “{title}” on {}. \
                 There it would be {}. Say with midnightDates whether they are days or moments.",
                &at[..10],
                &zone.local_ms(unclear.at)[..10],
            );
            return Err(Fail::Body(
                axum::http::StatusCode::CONFLICT,
                Box::new(serde_json::json!({
                    "error": "dates_unclear",
                    "count": count,
                    "title": title,
                    "at": at,
                    "message": message,
                })),
            ));
        };
        gesso_db::days::settle_in(tx, site, answer == MidnightDates::Days).await?;
    }
    Ok(gesso_db::days::move_in(tx, site, zone).await?)
}

/// Record a change that is already committed.
pub(super) async fn record(
    state: &AppState,
    event: &str,
    user: &AuthUser,
    ip: std::net::IpAddr,
    subject: &str,
    detail: &str,
) {
    let ip = ip.to_string();
    let detail = (!detail.is_empty()).then_some(detail);
    let actor = Some(user.0.user_id.as_str());
    let done = async {
        let mut turn = gesso_db::turn(&state.pool).await?;
        audit::record(&mut *turn, event, actor, Some(subject), Some(&ip), detail).await
    };
    if let Err(error) = done.await {
        tracing::error!(%error, "audit write failed");
    }
}

#[derive(Deserialize)]
struct OpenQuery {
    /// An address of the published site.
    path: String,
}

/// Lead to the page or item that answers at an address, in the editor. This is
/// where `?edit` behind an address ends, once somebody is signed in.
async fn open(
    State(state): State<AppState>,
    Part(reach): Part,
    Query(q): Query<OpenQuery>,
) -> Res<Redirect> {
    let asked = Source::of(&q.path, None);
    let path = asked.as_ref().and_then(Source::hides).unwrap_or("");
    let sites = sites::list(&state.pool).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    for site in sites {
        if let Some(target) = addresses::at(&mut conn, &site.id, path).await? {
            if !own_roles::has_in(&mut conn, &reach, &target).await? {
                break;
            }
            let (kind, id) = (target.kind.as_str(), &target.id);
            return Ok(Redirect::to(&format!("/editor/?{kind}={id}")));
        }
    }
    Ok(Redirect::to("/editor/?tab=Pages"))
}

async fn list_sites(State(state): State<AppState>) -> Res<Json<SitesBody>> {
    let mut sites = Vec::new();
    for site in sites::list(&state.pool).await? {
        sites.push(SiteOut::new(&state, site).await?);
    }
    Ok(Json(SitesBody { sites }))
}

async fn list_pages(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site_id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Res<Json<PagesBody>> {
    require_site(&state.pool, &site_id).await?;
    if let Some(after) = &q.after {
        validate_path(after, true).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))?;
    }
    let limit = page_limit(q.limit);
    if q.at.is_some() || q.q.is_some() {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let (pages, more) = match &q.at {
            Some(at) => (pages::at_in(&mut conn, &site_id, at, &reach).await?, false),
            None => {
                let text = q.q.as_deref().unwrap_or_default();
                let limit = usize::try_from(limit).unwrap_or(1);
                pages::find_in(&mut conn, &site_id, text, limit, &reach).await?
            }
        };
        return Ok(Json(PagesBody {
            pages,
            next_after: None,
            more,
        }));
    }
    let after = q.after.as_deref();
    let pages = match reach.is_limited() {
        // Nothing sorts behind this id.
        true => {
            let after = after.map_or(("", ""), |slug| (slug, "\u{10ffff}"));
            let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
            pages::list_seen(&mut conn, &site_id, after, limit, &reach, false).await?
        }
        false => pages::list_summaries(&state.pool, &site_id, after, limit).await?,
    };
    let next_after = next_after(pages.last().map(|p| p.slug.as_str()), pages.len(), limit);
    Ok(Json(PagesBody {
        pages,
        next_after,
        more: false,
    }))
}

async fn list_trashed_pages(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site_id): Path<String>,
) -> Res<Json<PagesBody>> {
    require_site(&state.pool, &site_id).await?;
    let mut pages = pages::list_trashed(&state.pool, &site_id).await?;
    let ids: Vec<String> = pages.iter().map(|page| page.id.clone()).collect();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let own = own_roles::within_in(&mut conn, &reach, &ids).await?;
    drop(conn);
    pages.retain(|page| own.contains(&page.id));
    Ok(Json(PagesBody {
        pages,
        next_after: None,
        more: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::items::copy_slug;
    use crate::config::test_config;
    use crate::http::app;
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use gesso_core::content::{
        new_id, Collection, Field, FieldType, Item, ItemStatus, Node, Page, Site, MAX_SLUG_LEN,
    };
    use gesso_core::roles::Role;
    use gesso_db::users::role_str;
    use gesso_db::{collections, items, pages, sites};
    use serde_json::{json, Map, Value};
    use sha2::{Digest, Sha256};
    use sqlx::SqlitePool;
    use tower::ServiceExt;

    struct Env {
        app: axum::Router,
        pool: SqlitePool,
        site_id: String,
        collection_id: String,
        csrf: String,
        csrf_cookie: String,
    }

    struct Reply {
        status: StatusCode,
        body: Value,
    }

    fn hash_token(token: &str) -> [u8; 32] {
        Sha256::digest(token.as_bytes()).into()
    }

    fn session_token() -> String {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).unwrap();
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
    }

    async fn insert_user(pool: &SqlitePool, role: Role) -> String {
        let id = new_id();
        let name = format!("{}-{id}", role_str(role));
        let role = role_str(role);
        sqlx::query("INSERT INTO users (id, name, role, may_design, created_at) VALUES (?1, ?2, ?3, ?3 = 'editor', 1)")
            .bind(&id)
            .bind(&name)
            .bind(role)
            .execute(pool)
            .await
            .unwrap();
        id
    }

    async fn session_cookie(pool: &SqlitePool, user_id: &str) -> String {
        let token = session_token();
        let hash = hash_token(&token);
        let now = gesso_db::now_ms();
        gesso_db::sessions::create(pool, &hash, user_id, now, now + 60_000)
            .await
            .unwrap();
        format!("__Host-gesso_session={token}")
    }

    fn tree() -> Node {
        Node {
            id: new_id(),
            kind: "root".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: vec![],
        }
    }

    async fn seed_site(pool: &SqlitePool) -> (String, String) {
        let site = sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        pages::create(
            pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: String::new(),
                title: "Home".into(),
                tree: tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let collection = collections::create(
            pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Posts".into(),
                slug: "posts".into(),
                ..Collection::default()
            },
        )
        .await
        .unwrap();
        collections::create_field(
            pool,
            Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Title".into(),
                key: "title".into(),
                field_type: FieldType::Text,
                required: true,
                position: 0,
                ..Field::default()
            },
        )
        .await
        .unwrap();
        (site.id, collection.id)
    }

    async fn csrf_from(app: &axum::Router) -> (String, String) {
        let res = app
            .clone()
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let header = res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("gesso_csrf="))
            .unwrap();
        let pair = header.split(';').next().unwrap();
        let token = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
        (token, pair.to_owned())
    }

    async fn env() -> Env {
        let pool = crate::http::test_pool().await;
        let (site_id, collection_id) = seed_site(&pool).await;
        let app = app(&test_config(), pool.clone());
        let (csrf, csrf_cookie) = csrf_from(&app).await;
        Env {
            app,
            pool,
            site_id,
            collection_id,
            csrf,
            csrf_cookie,
        }
    }

    impl Env {
        async fn authed(&self, role: Role) -> Client {
            let user = insert_user(&self.pool, role).await;
            let session = session_cookie(&self.pool, &user).await;
            Client {
                app: self.app.clone(),
                cookie: format!("{}; {session}", self.csrf_cookie),
                csrf: self.csrf.clone(),
            }
        }
    }

    struct Client {
        app: axum::Router,
        cookie: String,
        csrf: String,
    }

    impl Client {
        async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
            self.call_ct(method, uri, body, Some("application/json"))
                .await
        }

        async fn call_ct(
            &self,
            method: Method,
            uri: &str,
            body: Option<Value>,
            content_type: Option<&str>,
        ) -> Reply {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::COOKIE, &self.cookie)
                .header("x-csrf-token", &self.csrf);
            let body = match body {
                Some(b) => {
                    if let Some(ct) = content_type {
                        req = req.header(header::CONTENT_TYPE, ct);
                    }
                    Body::from(b.to_string())
                }
                None => Body::empty(),
            };
            let res = self
                .app
                .clone()
                .oneshot(req.body(body).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            };
            Reply { status, body }
        }

        async fn get(&self, uri: &str) -> Reply {
            self.call(Method::GET, uri, None).await
        }

        async fn post(&self, uri: &str, body: Value) -> Reply {
            self.call(Method::POST, uri, Some(body)).await
        }

        async fn patch(&self, uri: &str, body: Value) -> Reply {
            self.call(Method::PATCH, uri, Some(body)).await
        }

        async fn delete(&self, uri: &str) -> Reply {
            self.call(Method::DELETE, uri, None).await
        }
    }

    #[tokio::test]
    async fn link_targets_use_current_draft_but_other_live_snapshots() {
        let env = env().await;
        let editor = env.authed(Role::Editor).await;
        let home: String = sqlx::query_scalar("SELECT id FROM pages WHERE site_id=? AND slug=''")
            .bind(&env.site_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        let other = pages::create(
            &env.pool,
            Page {
                id: new_id(),
                site_id: env.site_id.clone(),
                slug: "live".into(),
                title: "Other".into(),
                tree: tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        sqlx::query("UPDATE pages SET seo_json=json_object('gesso_redirects',json_array('former')) WHERE id=?")
            .bind(&other.id).execute(&env.pool).await.unwrap();
        gesso_db::published::publish_page(&env.pool, &other.id)
            .await
            .unwrap();
        sqlx::query("UPDATE pages SET slug='new',seo_json='{}' WHERE id=?")
            .bind(&other.id)
            .execute(&env.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE pages SET seo_json=json_object('gesso_redirects',json_array('welcome')) WHERE id=?")
            .bind(&home).execute(&env.pool).await.unwrap();
        let result = editor
            .get(&format!("/api/editor/pages/{home}/link-targets"))
            .await;
        assert_eq!(
            result.body,
            json!({"current":"","published":["live"],"drafts":["new"],"redirects":["former","welcome"],"unsupported":[],"missingImages":0})
        );
        let result = editor
            .get(&format!("/api/editor/pages/{}/link-targets", other.id))
            .await;
        assert_eq!(
            result.body,
            json!({"current":"new","published":[],"drafts":[""],"redirects":[],"unsupported":[],"missingImages":0})
        );

        let both = editor
            .get(&format!("/api/editor/pages/{}/comparison", other.id))
            .await
            .body;
        let slugs = [&both["live"]["slug"], &both["draft"]["slug"]];
        assert_eq!(slugs, ["live", "new"]);
        let redirects = |side: &str| both[side]["metadata"]["redirects"].clone();
        assert_eq!(redirects("live"), json!(["former"]));
        assert_eq!(redirects("draft"), json!([]));
        assert_eq!(both["live"]["root"], both["draft"]["root"]);
        assert_eq!(both["live"]["root"]["id"], other.id.as_str());
        let approval = editor
            .get(&format!("/api/editor/pages/{}/approval", other.id))
            .await
            .body;
        assert_eq!(both["revision"], approval["revision"]);
        let draft = editor
            .get(&format!("/api/editor/pages/{home}/comparison"))
            .await;
        assert_eq!(draft.status, StatusCode::OK);
        assert_eq!(draft.body["live"], Value::Null);
        let nothing = editor.get("/api/editor/pages/nope/comparison").await;
        assert_eq!(nothing.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn seo_preserves_import_data_and_rejects_stale_or_unsafe_edits() {
        let env = env().await;
        let editor = env.authed(Role::Editor).await;
        let viewer = env.authed(Role::Viewer).await;
        let id: String = sqlx::query_scalar("SELECT id FROM pages WHERE site_id=? AND slug=''")
            .bind(&env.site_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE pages SET seo_json=json_object('import',json_object('preserve',1)) WHERE id=?",
        )
        .bind(&id)
        .execute(&env.pool)
        .await
        .unwrap();
        let path = format!("/api/editor/pages/{id}/seo");
        let doc = editor.get(&path).await.body;
        assert_eq!(doc["url"], "https://acme.test/");
        let mut edit = json!({"revision":doc["revision"],"metadata":doc["metadata"]});
        edit["metadata"]["title"] = json!("Search title");
        assert_eq!(
            viewer
                .call(Method::PUT, &path, Some(edit.clone()))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        for (field, value) in [
            ("canonical", json!("javascript:bad")),
            ("social_image", json!("https://user@host.test/image")),
            ("redirects", json!(["../escape"])),
            ("redirects", json!(["media"])),
            ("redirects", json!(["old", "old"])),
        ] {
            let mut bad = edit.clone();
            bad["metadata"][field] = value;
            let refused = editor.call(Method::PUT, &path, Some(bad)).await;
            assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(refused.body["field"], field);
        }
        edit["metadata"]["redirects"] = json!(["old"]);
        let saved = editor.call(Method::PUT, &path, Some(edit.clone())).await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(saved.body["metadata"]["title"], "Search title");
        assert_eq!(
            editor.call(Method::PUT, &path, Some(edit)).await.status,
            StatusCode::CONFLICT
        );
        let page = pages::get(&env.pool, &id).await.unwrap().unwrap();
        assert_eq!(page.seo["import"]["preserve"], 1);
        assert_eq!(page.title, "Home");
        let titles = editor
            .get(&format!("/api/editor/sites/{}/seo", env.site_id))
            .await
            .body;
        assert_eq!(titles["pages"][0]["title"], "Search title");
        let checks = editor
            .get(&format!(
                "/api/editor/sites/{}/seo?review=true&page={id}",
                env.site_id
            ))
            .await
            .body;
        assert_eq!(checks["count"], 1);
        assert_eq!(checks["page"]["title"], "Search title");
        assert_eq!(checks["mend_count"], 0);
    }

    #[tokio::test]
    async fn appearance_guards_and_revisions() {
        let env = env().await;
        let path = format!("/api/editor/sites/{}/appearance", env.site_id);
        let viewer = env.authed(Role::Viewer).await;
        let editor = env.authed(Role::Editor).await;
        let mut doc = editor.get(&path).await.body;
        assert_eq!(doc["revision"], 0);
        assert_eq!(
            viewer
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        doc["links"] = json!([{"label":"Home","href":"//example.com","depth":0}]);
        assert_eq!(
            editor
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .status,
            StatusCode::BAD_REQUEST
        );
        doc["links"][0]["href"] = json!("/");
        assert_eq!(
            editor
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .body["revision"],
            1
        );
        assert_eq!(
            editor.call(Method::PUT, &path, Some(doc)).await.status,
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn unsigned_get_is_401() {
        let env = env().await;
        let res = env
            .app
            .clone()
            .oneshot(
                Request::get("/api/editor/sites")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn viewer_can_read_but_not_write() {
        let env = env().await;
        let viewer = env.authed(Role::Viewer).await;
        let list = viewer
            .get(&format!("/api/editor/sites/{}/collections", env.site_id))
            .await;
        assert_eq!(list.status, StatusCode::OK);
        assert_eq!(list.body["collections"].as_array().unwrap().len(), 1);

        let write = viewer
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hi" } }),
            )
            .await;
        assert_eq!(write.status, StatusCode::FORBIDDEN);
        assert_eq!(write.body["error"], "forbidden");
    }

    #[tokio::test]
    async fn editor_item_crud_duplicate_and_pages() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;

        let pages = ed
            .get(&format!("/api/editor/sites/{}/pages", env.site_id))
            .await;
        assert_eq!(pages.status, StatusCode::OK);
        assert_eq!(pages.body["pages"][0]["title"], "Home");

        let created = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello" } }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["status"], "draft");
        let id = created.body["id"].as_str().unwrap().to_owned();

        let listed = ed
            .get(&format!(
                "/api/editor/collections/{}/items",
                env.collection_id
            ))
            .await;
        assert_eq!(listed.body["items"].as_array().unwrap().len(), 1);

        let patched = ed
            .patch(
                &format!("/api/editor/items/{id}"),
                json!({
                    "status": "published",
                    "patch": [{ "op": "set", "id": id, "prop": "title", "value": "Hello world" }]
                }),
            )
            .await;
        assert_eq!(patched.status, StatusCode::OK);
        assert_eq!(patched.body["status"], "published");
        assert_eq!(patched.body["data"]["title"], "Hello world");

        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "hello-copy");
        assert_eq!(dup.body["status"], "draft");
        assert_eq!(dup.body["data"]["title"], "Hello world");

        let gone = ed.delete(&format!("/api/editor/items/{id}")).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        assert_eq!(
            ed.get(&format!("/api/editor/items/{id}")).await.status,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn creating_a_published_item_rebuilds_the_public_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let public = tmp.path().join("public");
        let pool = crate::http::test_pool().await;
        let (site_id, collection_id) = seed_site(&pool).await;
        let mut cfg = test_config();
        cfg.public_dir = Some(public.clone());
        cfg.data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        let app = app(&cfg, pool.clone());
        let (csrf, csrf_cookie) = csrf_from(&app).await;
        let env = Env {
            app,
            pool,
            site_id,
            collection_id,
            csrf,
            csrf_cookie,
        };
        let ed = env.authed(Role::Editor).await;

        let draft = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello" } }),
            )
            .await;
        assert_eq!(draft.status, StatusCode::CREATED);
        assert_eq!(draft.body["status"], "draft");
        assert!(
            !public.join("404.html").is_file(),
            "draft create must not rebuild the public dir"
        );

        let published = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({
                    "slug": "world",
                    "data": { "title": "World" },
                    "status": "published"
                }),
            )
            .await;
        assert_eq!(published.status, StatusCode::CREATED);
        assert_eq!(published.body["status"], "published");
        assert!(
            public.join("404.html").is_file(),
            "creating a published item should export the managed site"
        );
    }

    #[tokio::test]
    async fn item_patch_body_html_field_is_ok() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        gesso_db::collections::create_field(
            &env.pool,
            Field {
                id: new_id(),
                collection_id: env.collection_id.clone(),
                name: "Body".into(),
                key: "body_html".into(),
                field_type: FieldType::RichText,
                required: false,
                position: 1,
                ..Field::default()
            },
        )
        .await
        .unwrap();
        let created = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello", "body_html": "" } }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        let id = created.body["id"].as_str().unwrap().to_owned();
        let patched = ed
            .patch(
                &format!("/api/editor/items/{id}"),
                json!({
                    "patch": [{ "op": "set", "id": id, "prop": "body_html", "value": "<p>Hi</p>" }]
                }),
            )
            .await;
        assert_eq!(patched.status, StatusCode::OK);
        assert_eq!(patched.body["data"]["body_html"], "<p>Hi</p>");

        // A long article fits, and its title can still be edited on its own.
        let url = format!("/api/editor/items/{id}");
        let article = "<p>Words</p>".repeat(20_000);
        let data = json!({ "title": "Hello", "body_html": article });
        let saved = ed.patch(&url, json!({ "data": data })).await;
        assert_eq!(saved.status, StatusCode::OK);
        let op = json!({ "op": "set", "id": id, "prop": "title", "value": "Renamed" });
        let saved = ed.patch(&url, json!({ "patch": [op] })).await;
        assert_eq!(saved.body["data"]["title"], "Renamed");
        assert_eq!(saved.body["data"]["body_html"], article.as_str());
        let data = json!({ "title": "Hello", "body_html": "x".repeat(gesso_core::content::value::MAX_TEXT + 1) });
        let refused = ed.patch(&url, json!({ "data": data })).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["field"], "body_html");
    }

    #[tokio::test]
    async fn validation_unknown_fields_and_json_rules() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);

        let bad_slug = ed
            .post(&url, json!({ "slug": "Hello", "data": { "title": "x" } }))
            .await;
        assert_eq!(bad_slug.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad_slug.body["field"], "slug");

        // A draft can wait for its title, something live cannot.
        let missing = json!({ "slug": "hello", "data": {}, "status": "published" });
        let missing = ed.post(&url, missing).await;
        assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(missing.body["field"], "title");
        assert_eq!(missing.body["problems"][0]["code"], "required");

        let extra = ed
            .post(
                &url,
                json!({ "slug": "hello", "data": { "title": "x" }, "nope": 1 }),
            )
            .await;
        assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);

        let not_json = ed
            .call_ct(
                Method::POST,
                &url,
                Some(json!({ "slug": "hello" })),
                Some("text/plain"),
            )
            .await;
        assert_eq!(not_json.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

        let huge = "x".repeat(crate::content::items::ITEM_LIMIT + 8);
        let too_big = ed
            .post(&url, json!({ "slug": "hello", "data": { "title": huge } }))
            .await;
        assert_eq!(too_big.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn workspace_settings_and_kits_respect_roles() {
        let env = env().await;
        let site = format!("/api/editor/sites/{}", env.site_id);
        let url = format!("{site}/collections");
        let ed = env.authed(Role::Editor).await;
        let owner = env.authed(Role::Owner).await;
        let viewer = env.authed(Role::Viewer).await;
        let name = json!({"name":"Studio"});
        assert_eq!(
            ed.patch(&site, name.clone()).await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(owner.patch(&site, name).await.body["name"], "Studio");
        let kit = json!({"name":"Projects","kit":"portfolio"});
        assert_eq!(
            viewer.post(&url, kit.clone()).await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            ed.post(&url, json!({"name":"Projects","kit":"missing"}))
                .await
                .status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let installed = ed.post(&url, kit.clone()).await;
        assert_eq!(installed.status, StatusCode::CREATED);
        assert_eq!(installed.body["fields"][2]["key"], "year");
        assert_eq!(ed.post(&url, kit).await.status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn create_collection_and_conflict_on_slug() {
        let env = env().await;
        let ed = env.authed(Role::Owner).await;
        let url = format!("/api/editor/sites/{}/collections", env.site_id);
        let created = ed.post(&url, json!({ "name": "News" })).await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["slug"], "news");
        assert_eq!(created.body["fields"][0]["key"], "title");

        let clash = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "same", "data": { "title": "A" } }),
            )
            .await;
        assert_eq!(clash.status, StatusCode::CREATED);
        let clash2 = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "same", "data": { "title": "B" } }),
            )
            .await;
        assert_eq!(clash2.status, StatusCode::CONFLICT);
        assert_eq!(
            clash2.body["message"],
            "Something else has this address already."
        );

        let dup_col = ed.post(&url, json!({ "name": "News" })).await;
        assert_eq!(dup_col.status, StatusCode::CONFLICT);
        assert_eq!(
            dup_col.body["message"],
            "A content type with this address already exists."
        );
    }

    #[tokio::test]
    async fn write_without_csrf_is_403() {
        let env = env().await;
        let user = insert_user(&env.pool, Role::Editor).await;
        let session = session_cookie(&env.pool, &user).await;
        let res = env
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/editor/collections/{}/items",
                        env.collection_id
                    ))
                    .header(header::HOST, "localhost:4848")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::COOKIE, session)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "slug": "hello", "data": { "title": "Hi" } }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn item_list_cursor_returns_the_boundary_row() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        for slug in ["a", "b", "c"] {
            let res = ed
                .post(&url, json!({ "slug": slug, "data": { "title": slug } }))
                .await;
            assert_eq!(res.status, StatusCode::CREATED);
        }
        let first = ed.get(&format!("{url}?limit=2")).await;
        assert_eq!(first.status, StatusCode::OK);
        assert_eq!(first.body["items"].as_array().unwrap().len(), 2);
        assert_eq!(first.body["next_after"], "b");
        let rest = ed.get(&format!("{url}?limit=2&after=b")).await;
        assert_eq!(rest.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(rest.body["items"][0]["slug"], "c");
        assert!(rest.body["next_after"].is_null());
    }

    #[tokio::test]
    async fn page_list_cursor_returns_the_boundary_row() {
        let env = env().await;
        for slug in ["about", "blog"] {
            pages::create(
                &env.pool,
                Page {
                    id: new_id(),
                    site_id: env.site_id.clone(),
                    slug: slug.into(),
                    title: slug.into(),
                    tree: tree(),
                    seo: Map::new(),
                    updated_at: 0,
                },
            )
            .await
            .unwrap();
        }
        let ed = env.authed(Role::Editor).await;
        let first = ed
            .get(&format!("/api/editor/sites/{}/pages?limit=2", env.site_id))
            .await;
        assert_eq!(first.status, StatusCode::OK);
        assert_eq!(first.body["pages"].as_array().unwrap().len(), 2);
        assert_eq!(first.body["next_after"], "about");
        let rest = ed
            .get(&format!(
                "/api/editor/sites/{}/pages?limit=2&after=about",
                env.site_id
            ))
            .await;
        assert_eq!(rest.body["pages"].as_array().unwrap().len(), 1);
        assert_eq!(rest.body["pages"][0]["slug"], "blog");
        assert!(rest.body["next_after"].is_null());
        for (query, wanted, more) in [
            ("q=BLO&limit=1", vec!["blog"], false),
            ("q=o&limit=2", vec!["", "blog"], true),
            ("q=nothing", vec![], false),
            ("at=about", vec!["about"], false),
            ("at=", vec![""], false),
            ("at=%2Fabout%2F", vec![], false),
        ] {
            let url = format!("/api/editor/sites/{}/pages?{query}", env.site_id);
            let found = ed.get(&url).await;
            assert_eq!(found.status, StatusCode::OK, "{query}");
            let pages = found.body["pages"].as_array().unwrap();
            let slugs: Vec<_> = pages.iter().map(|p| p["slug"].as_str().unwrap()).collect();
            assert_eq!(slugs, wanted, "{query}");
            assert!(found.body["next_after"].is_null());
            assert_eq!(found.body["more"] == true, more, "{query}");
        }
    }

    #[tokio::test]
    async fn duplicate_retries_when_copy_slug_exists() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let zz = ed
            .post(&url, json!({ "slug": "zz", "data": { "title": "Z" } }))
            .await;
        assert_eq!(zz.status, StatusCode::CREATED);
        let copy = ed
            .post(
                &url,
                json!({ "slug": "zz-copy", "data": { "title": "Zc" } }),
            )
            .await;
        assert_eq!(copy.status, StatusCode::CREATED);
        let id = zz.body["id"].as_str().unwrap();
        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "zz-copy-2");
        assert_eq!(dup.body["status"], "draft");
    }

    #[tokio::test]
    async fn duplicate_picks_next_free_after_a_block_of_copies() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let zz = ed
            .post(&url, json!({ "slug": "zz", "data": { "title": "Z" } }))
            .await;
        assert_eq!(zz.status, StatusCode::CREATED);
        let id = zz.body["id"].as_str().unwrap().to_owned();
        let mut data = Map::new();
        data.insert("title".into(), json!("Z"));
        for n in 1..=80 {
            items::create(
                &env.pool,
                Item {
                    id: new_id(),
                    collection_id: env.collection_id.clone(),
                    slug: copy_slug("zz", n),
                    data: data.clone(),
                    status: ItemStatus::Draft,
                    updated_at: 0,
                    ..Item::default()
                },
            )
            .await
            .unwrap();
        }
        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "zz-copy-81");
        assert_eq!(dup.body["status"], "draft");
    }

    #[tokio::test]
    async fn duplicate_max_length_slug_more_than_twenty_times() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let slug = "a".repeat(MAX_SLUG_LEN);
        let src = ed
            .post(&url, json!({ "slug": slug, "data": { "title": "A" } }))
            .await;
        assert_eq!(src.status, StatusCode::CREATED);
        let id = src.body["id"].as_str().unwrap();
        let mut last = String::new();
        for n in 1..=30 {
            let dup = ed
                .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
                .await;
            assert_eq!(dup.status, StatusCode::CREATED, "duplicate {n}");
            last = dup.body["slug"].as_str().unwrap().to_owned();
            assert_eq!(last, copy_slug(&slug, n));
        }
        assert_eq!(last, copy_slug(&slug, 30));
    }

    #[tokio::test]
    async fn collection_create_is_capped_per_site() {
        let env = env().await;
        for i in 1..collections::MAX_PER_SITE {
            let collection = Collection {
                id: new_id(),
                site_id: env.site_id.clone(),
                name: format!("C{i}"),
                slug: format!("c{i}"),
                ..Collection::default()
            };
            let title = Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Title".into(),
                key: "title".into(),
                field_type: FieldType::Text,
                required: true,
                position: 0,
                ..Field::default()
            };
            collections::create_with_title(&env.pool, collection, title)
                .await
                .unwrap();
        }
        let ed = env.authed(Role::Owner).await;
        let denied = ed
            .post(
                &format!("/api/editor/sites/{}/collections", env.site_id),
                json!({ "name": "Overflow" }),
            )
            .await;
        assert_eq!(denied.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(denied.body["field"], "name");
        assert_eq!(denied.body["message"], "too many");
    }

    #[tokio::test]
    async fn editor_field_crud_schema_rules_and_auth() {
        let env = env().await;
        let viewer = env.authed(Role::Viewer).await;
        let url = format!("/api/editor/collections/{}/fields", env.collection_id);
        let denied = viewer
            .post(&url, json!({ "name": "Summary", "type": "text" }))
            .await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN);

        let ed = env.authed(Role::Editor).await;
        let created = ed
            .post(
                &url,
                json!({ "name": "Summary", "type": "richtext", "required": false }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["key"], "summary");
        assert_eq!(created.body["type"], "richtext");
        assert_eq!(created.body["required"], false);
        let field_id = created.body["id"].as_str().unwrap().to_owned();

        let renamed = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "name": "Excerpt" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Excerpt");
        assert_eq!(renamed.body["key"], "summary");

        let bad_type = ed
            .post(&url, json!({ "name": "Nope", "type": "widget" }))
            .await;
        assert_eq!(bad_type.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad_type.body["field"], "type");

        let clash = ed
            .post(&url, json!({ "name": "Other", "key": "summary" }))
            .await;
        assert_eq!(clash.status, StatusCode::CONFLICT);

        let item = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hi", "summary": "x" } }),
            )
            .await;
        assert_eq!(item.status, StatusCode::CREATED);
        let item_id = item.body["id"].as_str().unwrap().to_owned();

        let type_change = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "type": "number" }),
            )
            .await;
        assert_eq!(type_change.status, StatusCode::CONFLICT);
        assert_eq!(
            type_change.body["message"],
            "The values of this field cannot be converted to that type."
        );

        let key_change = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "key": "excerpt" }),
            )
            .await;
        // The stored values and the bindings move with the key.
        assert_eq!(key_change.status, StatusCode::OK);
        assert_eq!(key_change.body["key"], "excerpt");
        let moved = ed.get(&format!("/api/editor/items/{item_id}")).await;
        assert_eq!(moved.body["data"], json!({ "title": "Hi", "excerpt": "x" }));

        let required = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "required": true }),
            )
            .await;
        assert_eq!(required.status, StatusCode::OK);
        assert_eq!(required.body["required"], true);

        let title_id = collections::list_fields(&env.pool, &env.collection_id)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.key == "title")
            .unwrap()
            .id;
        let title_del = ed.delete(&format!("/api/editor/fields/{title_id}")).await;
        assert_eq!(title_del.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(title_del.body["field"], "key");
        assert_eq!(
            title_del.body["message"],
            "This field names the items. It cannot be deleted and has to stay a required text."
        );
        let title_key = ed
            .patch(
                &format!("/api/editor/fields/{title_id}"),
                json!({ "key": "headline" }),
            )
            .await;
        // A new key is fine: the items keep their name.
        assert_eq!(title_key.status, StatusCode::OK);
        let named = ed.get(&format!("/api/editor/items/{item_id}")).await;
        assert_eq!(named.body["title"], "Hi");

        let required_new = ed
            .post(
                &url,
                json!({ "name": "Subtitle", "type": "text", "required": true }),
            )
            .await;
        assert_eq!(required_new.status, StatusCode::CREATED);
        // The items that exist have it to fill in before they go live again.
        let got = ed.get(&format!("/api/editor/items/{item_id}")).await;
        assert_eq!(got.body["problems"][0]["field"], "subtitle");

        let gone = ed.delete(&format!("/api/editor/fields/{field_id}")).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let got = ed.get(&format!("/api/editor/items/{item_id}")).await;
        assert_eq!(got.status, StatusCode::OK);
        assert_eq!(got.body["data"], json!({ "headline": "Hi" }));

        let user = insert_user(&env.pool, Role::Editor).await;
        let session = session_cookie(&env.pool, &user).await;
        let csrf = env
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(&url)
                    .header(header::HOST, "localhost:4848")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::COOKIE, session)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "name": "Body" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(csrf.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn title_required_cannot_be_turned_off() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let title_id = collections::list_fields(&env.pool, &env.collection_id)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.key == "title")
            .unwrap()
            .id;
        let off = ed
            .patch(
                &format!("/api/editor/fields/{title_id}"),
                json!({ "required": false }),
            )
            .await;
        assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(off.body["field"], "key");
        assert_eq!(
            off.body["message"],
            "This field names the items. It cannot be deleted and has to stay a required text."
        );
        let still = collections::get_field(&env.pool, &title_id)
            .await
            .unwrap()
            .unwrap();
        assert!(still.required);
    }

    #[tokio::test]
    async fn collection_can_be_renamed_and_deleted() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let renamed = ed
            .patch(
                &format!("/api/editor/collections/{}", env.collection_id),
                json!({ "name": "Articles" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Articles");
        assert_eq!(renamed.body["slug"], "posts");
        let slug = ed
            .patch(
                &format!("/api/editor/collections/{}", env.collection_id),
                json!({ "slug": "articles" }),
            )
            .await;
        assert_eq!(slug.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(slug.body["field"], "slug");
        assert_eq!(slug.body["message"], "cannot be changed");
        let still = ed
            .get(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(still.status, StatusCode::OK);
        assert_eq!(still.body["slug"], "posts");
        assert_eq!(still.body["name"], "Articles");
        let gone = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let missing = ed
            .get(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        let viewer = env.authed(Role::Viewer).await;
        let denied = viewer
            .post(
                &format!("/api/editor/sites/{}/collections", env.site_id),
                json!({ "name": "News" }),
            )
            .await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn delete_collection_refuses_while_pages_bind_slug() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let page = pages::create(
            &env.pool,
            Page {
                id: new_id(),
                site_id: env.site_id.clone(),
                slug: "blog".into(),
                title: "Blog".into(),
                tree: Node {
                    id: new_id(),
                    kind: "collection-list".into(),
                    style: Map::new(),
                    text: None,
                    binding: Some(gesso_core::content::Binding {
                        collection: "posts".into(),
                        field: Some("title".into()),
                        ..Default::default()
                    }),
                    children: vec![],
                },
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let blocked = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(blocked.status, StatusCode::CONFLICT, "{:?}", blocked.body);
        assert_eq!(blocked.body["error"], "in_use");
        assert_eq!(blocked.body["pages"][0]["id"], page.id);
        assert_eq!(blocked.body["pages"][0]["slug"], "blog");

        let trashed = ed.delete(&format!("/api/editor/pages/{}", page.id)).await;
        assert_eq!(trashed.status, StatusCode::NO_CONTENT);
        let still = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(still.status, StatusCode::CONFLICT);
        assert_eq!(still.body["pages"][0]["id"], page.id);

        let owner = env.authed(Role::Owner).await;
        let purge = owner
            .delete(&format!("/api/editor/pages/{}/permanent", page.id))
            .await;
        assert_eq!(purge.status, StatusCode::NO_CONTENT);
        let gone = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn page_rename_reslug_trash_restore_and_purge() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let listed = ed
            .get(&format!("/api/editor/sites/{}/pages", env.site_id))
            .await;
        let home_id = listed.body["pages"][0]["id"].as_str().unwrap().to_owned();
        let created = ed
            .post(
                "/api/editor/pages",
                json!({ "title": "About", "slug": "about", "site_id": env.site_id }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
        let id = created.body["id"].as_str().unwrap().to_owned();
        assert_eq!(created.body["slug"], "about");

        let renamed = ed
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "title": "Our team" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Our team");
        assert_eq!(renamed.body["slug"], "about");

        let reslug = ed
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "slug": "team" }),
            )
            .await;
        assert_eq!(reslug.status, StatusCode::OK);
        assert_eq!(reslug.body["slug"], "team");

        let clash = ed
            .patch(&format!("/api/editor/pages/{id}"), json!({ "slug": "" }))
            .await;
        assert_eq!(clash.status, StatusCode::CONFLICT);

        let viewer = env.authed(Role::Viewer).await;
        let forbidden = viewer
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "title": "Nope" }),
            )
            .await;
        assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

        let trashed = ed.delete(&format!("/api/editor/pages/{id}")).await;
        assert_eq!(trashed.status, StatusCode::NO_CONTENT);
        let live = ed.get(&format!("/api/editor/pages/{id}")).await;
        assert_eq!(live.status, StatusCode::NOT_FOUND);
        let bin = ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await;
        assert_eq!(bin.status, StatusCode::OK);
        assert_eq!(bin.body["pages"].as_array().unwrap().len(), 1);
        assert_eq!(bin.body["pages"][0]["id"], id);

        let restored = ed
            .post(&format!("/api/editor/pages/{id}/restore"), json!({}))
            .await;
        assert_eq!(restored.status, StatusCode::OK);
        assert_eq!(restored.body["slug"], "team");
        assert!(ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await
            .body["pages"]
            .as_array()
            .unwrap()
            .is_empty());

        ed.delete(&format!("/api/editor/pages/{id}")).await;
        let refused = ed
            .delete(&format!("/api/editor/pages/{id}/permanent"))
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "owners only");
        let owner = env.authed(Role::Owner).await;
        let purge = owner
            .delete(&format!("/api/editor/pages/{id}/permanent"))
            .await;
        assert_eq!(purge.status, StatusCode::NO_CONTENT);
        let gone = ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await;
        assert!(gone.body["pages"].as_array().unwrap().is_empty());
        let live_home = ed.get(&format!("/api/editor/pages/{home_id}")).await;
        assert_eq!(live_home.status, StatusCode::OK);
        let purge_live = owner
            .delete(&format!("/api/editor/pages/{home_id}/permanent"))
            .await;
        assert_eq!(purge_live.status, StatusCode::NOT_FOUND);
    }
}
