//! Edit only the SEO keys owned by this panel. Imported node properties share seo_json.
use crate::auth::{AuthUser, Part};
use crate::http::{
    wire::{Fail, Res, Wire, WireBody},
    ApiError, AppState, ClientIp, Turn,
};
use crate::publish::approval::signed;
use axum::{
    extract::{Path, Query, State},
    routing::get,
    Extension, Json, Router,
};
use gesso_core::content::address::{url_path, Source};
use gesso_core::content::{is_address, validate_id, Page, Site, Target};
use gesso_core::reach::Reach;
use gesso_db::approvals::{self, revision};
use gesso_db::rights::{Because, Right};
use gesso_db::targets::Doc;
use gesso_db::{addresses, pages, published, revisions::Author, sites, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/seo", get(read).put(save))
        .route("/sites/{site}/seo", get(summaries))
        .route("/pages/{id}/link-targets", get(link_targets))
        .route("/sites/{site}/addresses", get(lead_where))
        .route("/pages/{id}/comparison", get(comparison))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    title: String,
    description: String,
    canonical: String,
    noindex: bool,
    social_title: String,
    social_description: String,
    social_image: String,
    redirects: Vec<String>,
}

fn metadata(p: &Page) -> Metadata {
    let text = |key: &str| {
        p.seo
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Metadata {
        title: text("title"),
        description: text("description"),
        canonical: text("canonical"),
        noindex: p.seo.get("noindex") == Some(&Value::Bool(true)),
        social_title: text("social_title"),
        social_description: text("social_description"),
        social_image: text("social_image"),
        redirects: p
            .seo
            .get("gesso_redirects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    }
}

fn response(state: &AppState, p: &Page, site: &Site) -> Json<Value> {
    // Until the site has a public address, pages are only reachable here.
    let public = crate::publish::public_url(site, None, state.config.site_url.as_deref());
    let base = if public.is_empty() {
        state.origin.as_str()
    } else {
        public.as_str()
    };
    // A template is not a page of the site.
    let url = p
        .has_address()
        .then(|| format!("{base}{}", url_path(&p.slug)));
    Json(json!({
        "revision": revision(p),
        "title": p.title,
        "url": url,
        "public_url": !public.is_empty(),
        "metadata": metadata(p),
    }))
}

async fn read(State(state): State<AppState>, Path(id): Path<String>) -> Res<Json<Value>> {
    let page = pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let site = sites::get(&state.pool, &page.site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(response(&state, &page, &site))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    revision: String,
    metadata: Metadata,
}

fn valid_url(raw: &str) -> bool {
    raw.is_empty()
        || (raw.len() <= 2048
            && !raw
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
            && (raw.starts_with("https://") || raw.starts_with("http://"))
            && url::Url::parse(raw)
                .is_ok_and(|u| u.has_host() && u.username().is_empty() && u.password().is_none()))
}

impl WireBody for Edit {
    const MAX_BYTES: usize = 32 * 1024;
    fn validate(&self) -> Res<()> {
        let m = &self.metadata;
        for (field, v, max) in [
            ("title", &m.title, 160),
            ("social_title", &m.social_title, 160),
            ("description", &m.description, 500),
            ("social_description", &m.social_description, 500),
        ] {
            if v.chars().count() > max || v.contains('\0') {
                return Err(Fail::field(
                    field,
                    "This is too long or has characters that are not allowed.",
                ));
            }
        }
        if !valid_url(&m.canonical) || m.canonical.contains('#') {
            return Err(Fail::field(
                "canonical",
                "Use a complete address that starts with https:// or http://, without a # part.",
            ));
        }
        if !valid_url(&m.social_image) {
            return Err(Fail::field(
                "social_image",
                "Use a complete address that starts with https:// or http://.",
            ));
        }
        if m.redirects.len() > crate::publish::MAX_ALIASES {
            return Err(Fail::field("redirects", "Use up to 25 old addresses."));
        }
        sources(&m.redirects).map(drop)
    }
}

fn refused(message: String) -> Fail {
    Fail::field("redirects", message)
}

/// Old addresses as they are stored, however they were typed.
fn sources(typed: &[String]) -> Res<Vec<Source>> {
    let mut out: Vec<Source> = Vec::with_capacity(typed.len());
    for raw in typed {
        let source = Source::parse(raw)
            .map_err(|why| refused(format!("\"{raw}\" cannot be used: {why}.")))?;
        if out.contains(&source) {
            return Err(refused(format!("\"{raw}\" is there twice.")));
        }
        out.push(source);
    }
    Ok(out)
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(edit): Wire<Edit>,
) -> Res<Json<Value>> {
    let mut tx = user.begin(&state.pool).await?;
    let mut page = pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if revision(&page) != edit.revision {
        return Err(ApiError::conflict("Metadata changed. Reload before saving.").into());
    }
    let site = sites::get_in(&mut tx, &page.site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let m = edit.metadata;
    let redirects = sources(&m.redirects)?;
    if !page.has_address() && !redirects.is_empty() {
        return Err(Fail::field(
            "redirects",
            "A template has no address to redirect to.",
        ));
    }
    let before = metadata(&page).redirects;
    let owner = Target::page(&id);
    let reach = user.0.reach();
    for source in &redirects {
        // One that is in the way since must not stop other changes.
        if before.contains(&source.text()) {
            continue;
        }
        if !reach.has_address(source.text().trim_matches('/')) {
            return Err(refused(
                "This address is outside the part of the site you work on.".into(),
            ));
        }
        let site = &page.site_id;
        if let Some(found) = addresses::source_in_the_way(&mut tx, site, source, &owner).await? {
            return Err(refused(found.message()));
        }
    }
    let redirects: Vec<String> = redirects.iter().map(Source::text).collect();
    for (key, value) in [
        ("title", m.title),
        ("description", m.description),
        ("canonical", m.canonical),
        ("social_title", m.social_title),
        ("social_description", m.social_description),
        ("social_image", m.social_image),
    ] {
        if value.trim().is_empty() {
            page.seo.remove(key);
        } else {
            page.seo.insert(key.into(), json!(value.trim()));
        }
    }
    page.seo.insert("metadata_enabled".into(), json!(true));
    page.seo.insert("noindex".into(), json!(m.noindex));
    page.seo.insert("gesso_redirects".into(), json!(redirects));
    let actor = user.0.user_id.as_str();
    let saved = pages::update_by(
        &mut tx,
        &page,
        &Author::user(actor),
        Right::Allowed(Because::NoLook),
    )
    .await?;
    gesso_db::audit::record(
        &mut *tx,
        "page.seo",
        Some(actor),
        Some(&id),
        Some(&ip.to_string()),
        None,
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(response(&state, &saved, &site))
}

#[derive(Deserialize)]
struct Cursor {
    after: Option<String>,
    /// What the checks of all pages show, in one answer.
    #[serde(default)]
    review: bool,
    /// The page that somebody looks at.
    page: Option<String>,
    /// Words of the title or address: only the pages that fit best.
    q: Option<String>,
}

/// Most pages in one list of the checks. A site with more is searched.
const LISTED: usize = 200;
const FOUND: usize = 50;

async fn summaries(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
    Query(q): Query<Cursor>,
) -> Res<Json<Value>> {
    if q.review {
        // SQLite takes a limit below zero for none.
        let rows = titles(&state, &reach, &site, None, -1).await?;
        return Ok(Json(review(rows, q.page.as_deref(), q.q.as_deref())));
    }
    let mut rows = titles(&state, &reach, &site, q.after.as_deref(), 101).await?;
    let more = rows.len() > 100;
    rows.truncate(100);
    let next = rows.last().filter(|_| more).map(|(_, slug, _)| slug);
    let pages: Vec<_> = rows
        .iter()
        .map(|(id, slug, title)| json!({"id":id,"slug":slug,"title":title}))
        .collect();
    Ok(Json(json!({"pages":pages,"next_after":next})))
}

// Duplicate-title checks need the effective search title, not the internal name.
async fn titles(
    state: &AppState,
    reach: &Reach,
    site: &str,
    after: Option<&str>,
    limit: i64,
) -> Result<Vec<(String, String, String)>, DbError> {
    if reach.is_limited() {
        let after = after.map_or(("", ""), |slug| (slug, "\u{10ffff}"));
        let mut conn = state.pool.acquire().await?;
        let found = pages::list_seen(&mut conn, site, after, limit, reach, true).await?;
        return Ok(found.into_iter().map(|p| (p.id, p.slug, p.title)).collect());
    }
    Ok(sqlx::query_as("SELECT id,slug,
        CASE WHEN json_type(seo_json,'$.title')='text' THEN coalesce(nullif(json_extract(seo_json,'$.title'),''),title) ELSE title END
        FROM pages WHERE site_id=? AND page_kind='page' AND deleted_at IS NULL
          AND (? IS NULL OR slug>?) ORDER BY slug LIMIT ?")
        .bind(site).bind(after).bind(after).bind(limit).fetch_all(&state.pool).await?)
}

/// The pages with something to mend in their title or address, and all pages
/// as far as they fit in a list. `double`: another page has the same title.
fn review(rows: Vec<(String, String, String)>, page: Option<&str>, words: Option<&str>) -> Value {
    let key = |title: &str| title.trim().to_lowercase();
    // As the editor counts them.
    let long = |text: &str, most: usize| text.encode_utf16().count() > most;
    let mut same: HashMap<String, usize> = HashMap::new();
    for (_, _, title) in &rows {
        *same.entry(key(title)).or_default() += 1;
    }
    let double = |title: &str| same.get(&key(title)).is_some_and(|many| *many > 1);
    let row = |(id, slug, title): &(String, String, String)| json!({"id":id,"slug":slug,"title":title,"double":double(title)});
    if let Some(text) = words {
        let text = key(text);
        let mut found: Vec<_> = rows
            .iter()
            .map(|row| (format!("{} /{}", row.2, row.1).to_lowercase(), row))
            .filter(|(all, _)| text.split_whitespace().all(|word| all.contains(word)))
            .collect();
        found.sort_by_key(|(all, row)| {
            let address = text.trim_start_matches('/');
            let starts = all.starts_with(&text) || row.1.starts_with(address);
            (!starts, row.2.chars().count())
        });
        let pages: Vec<_> = found.iter().take(FOUND).map(|(_, one)| row(one)).collect();
        return json!({ "pages": pages, "more": found.len() > FOUND });
    }
    let mend: Vec<_> = rows
        .iter()
        .filter(|(_, slug, title)| {
            let title = title.trim();
            title.is_empty()
                || long(title, 60)
                || double(title)
                || long(slug, 75)
                || slug.contains('_')
        })
        .collect();
    let all = if rows.len() > LISTED { &[] } else { &rows[..] };
    json!({
        "count": rows.len(),
        "pages": all.iter().map(row).collect::<Vec<_>>(),
        "mend": mend.iter().take(LISTED).map(|one| row(one)).collect::<Vec<_>>(),
        "mend_count": mend.len(),
        "page": rows.iter().find(|(id, _, _)| Some(id.as_str()) == page).map(row),
    })
}

#[derive(Deserialize)]
struct Asked {
    /// Paths with commas between them.
    at: String,
}

/// Most addresses in one question. The menu has up to 40 and the header one.
const ASKED: usize = 64;

/// Which of these addresses visitors can open, and which are drafts. Only they
/// are looked up, however large the site is.
async fn lead_where(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
    Query(q): Query<Asked>,
) -> Res<Json<Value>> {
    let asked = q.at.split(',').map(|path| path.trim_matches('/'));
    let asked: BTreeSet<&str> = asked.filter(|path| is_address(path)).collect();
    if asked.len() > ASKED {
        return Err(ApiError::bad_request("too many addresses").into());
    }
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let found = crate::publish::lead_where(&mut conn, &site, &asked).await?;
    let of = |live: bool| -> Vec<&str> {
        let paths = found.iter().filter(|(_, is_live)| *is_live == live);
        paths.map(|(path, _)| *path).collect()
    };
    let mut drafts = of(false);
    // Of the drafts of others only that a link leads nowhere yet.
    drafts.retain(|path| !reach.is_limited() || reach.has_address(path));
    Ok(Json(json!({ "live": of(true), "drafts": drafts })))
}

// Model the site immediately after this page is published. Its old snapshot
// disappears, while all other pages retain their published paths and redirects.
async fn link_targets(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let mut found = targets(&state, &id).await?;
    if reach.is_limited() {
        // Of the drafts of others only that a link leads nowhere yet.
        found.drafts.retain(|path| reach.has_address(path));
    }
    let lost = found.lost.iter();
    let lost = lost.map(|(host, sources)| json!({ "host": host, "sources": sources }));
    let missing = crate::publish::count_deleted(&state.pool, &state.media.dir, &id).await?;
    Ok(Json(json!({
        "current": found.current,
        "published": found.published,
        "drafts": found.drafts,
        "redirects": found.redirects,
        "unsupported": lost.collect::<Vec<_>>(),
        "missingImages": missing,
    })))
}

/// Old addresses that a host in use cannot forward once this page is public.
pub(crate) async fn lost_addresses(state: &AppState, id: &str) -> Res<Vec<(String, Vec<String>)>> {
    let hosts = gesso_db::deploy::list(&state.pool).await?;
    if hosts.is_empty() {
        return Ok(Vec::new());
    }
    let page = pages::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let old = addresses::old(&state.pool, &page.site_id).await?;
    let kinds: Vec<&str> = hosts.iter().map(|host| host.kind.as_str()).collect();
    if crate::publish::all_follow(&kinds, &old) {
        return Ok(Vec::new());
    }
    Ok(targets(state, id).await?.lost)
}

/// Everything a link of this site can lead to, and what leads there.
struct Targets {
    /// `None` for a template.
    current: Option<String>,
    published: BTreeSet<String>,
    drafts: BTreeSet<String>,
    redirects: BTreeSet<String>,
    /// By host, the old addresses it does not forward.
    lost: Vec<(String, Vec<String>)>,
}

async fn targets(state: &AppState, id: &str) -> Res<Targets> {
    #[derive(sqlx::FromRow)]
    struct Row {
        current: bool,
        slug: String,
        live: Option<String>,
        aliases: Option<String>,
    }
    let rows = sqlx::query_as::<_, Row>(
        "SELECT p.id = source.id AS current, p.slug,
         CASE WHEN p.published_at IS NOT NULL THEN p.published_slug END AS live,
         json_extract(CASE WHEN p.id=source.id THEN p.seo_json
                           WHEN p.published_at IS NOT NULL THEN p.published_seo_json END,
                      '$.gesso_redirects') AS aliases
         FROM pages source JOIN pages p ON source.site_id=p.site_id
         WHERE source.id=? AND (p.id=source.id OR p.page_kind='page')
           AND p.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await
    .map_err(DbError::from)?;
    let page = pages::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let current = page.has_address().then_some(page.slug);
    let mut published = BTreeSet::new();
    let mut drafts = BTreeSet::new();
    let mut listed: Vec<(String, Vec<String>)> = Vec::new();
    for row in rows {
        let aliases = row.aliases.as_deref().map(serde_json::from_str::<Vec<_>>);
        let aliases = aliases.and_then(Result::ok).unwrap_or_default();
        if row.current {
            listed.push((row.slug, aliases));
            continue;
        }
        if row.live.as_ref() != Some(&row.slug) {
            drafts.insert(row.slug);
        }
        if let Some(slug) = row.live {
            published.insert(slug.clone());
            listed.push((slug, aliases));
        }
    }
    for (path, live) in addresses::item_paths(&state.pool, &page.site_id).await? {
        if live { &mut published } else { &mut drafts }.insert(path);
    }
    let stored = gesso_db::redirects::list_for_site(&state.pool, &page.site_id).await?;
    let live = published
        .iter()
        .chain(&current)
        .map(String::as_str)
        .collect();
    let old = crate::publish::redirects_of(&listed, &stored, &live);
    let redirects: BTreeSet<String> = old.iter().map(|old| old.source.text()).collect();
    drafts.retain(|slug| {
        !published.contains(slug) && !redirects.contains(slug) && Some(slug) != current.as_ref()
    });
    let hosts = gesso_db::deploy::list(&state.pool).await?;
    let lost: Vec<_> = hosts
        .iter()
        .filter_map(|host| {
            let lost = old
                .iter()
                .filter(|old| !crate::deploy::follows(&host.kind, old));
            let lost: Vec<String> = lost.map(|old| format!("/{}", old.source.text())).collect();
            (!lost.is_empty()).then(|| (host.kind.clone(), lost))
        })
        .collect();
    Ok(Targets {
        current,
        published,
        drafts,
        redirects,
        lost,
    })
}

/// The draft beside what visitors see now, both in the form the editor uses.
/// `live` is `null` while the page is not published. `revision` names the
/// draft that an approval is about. `approved` is what the draft said when it
/// was approved last.
async fn comparison(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let draft = pages::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let live = match published::page_in(&mut tx, &id).await? {
        Some(live) => Some(Page {
            id: live.id,
            site_id: live.site_id,
            slug: live.slug,
            title: live.title,
            tree: serde_json::from_value(live.tree).map_err(DbError::from)?,
            seo: live.seo,
            updated_at: live.published_at,
        }),
        None => None,
    };
    let approved = approvals::approved_in(&mut tx, &Target::page(&id)).await?;
    let looked = approvals::looked_in(&mut tx, &Target::page(&id)).await?;
    let side = |page: &Page| {
        json!({
            "title": page.title,
            "slug": page.has_address().then_some(&page.slug),
            "metadata": metadata(page),
            "root": crate::import::to_editor(page).root,
        })
    };
    let then = |then: &approvals::Decided| match &then.doc {
        Doc::Page(page) => Some(signed(side(page), then, &user.user_id)),
        Doc::Item { .. } => None,
    };
    Ok(Json(json!({
        "revision": revision(&draft),
        "draft": side(&draft),
        "live": live.as_ref().map(&side),
        "approved": approved.as_ref().and_then(then),
        "looked": looked.as_ref().and_then(then),
    })))
}

#[cfg(test)]
mod review_tests {
    use super::review;
    use serde_json::Value;

    fn rows(all: &[(&str, &str)]) -> Vec<(String, String, String)> {
        let row = |(i, (slug, title)): (usize, &(&str, &str))| {
            (format!("p{i}"), (*slug).into(), (*title).into())
        };
        all.iter().enumerate().map(row).collect()
    }

    fn slugs(list: &Value) -> Vec<&str> {
        let list = list.as_array().unwrap().iter();
        list.map(|page| page["slug"].as_str().unwrap()).collect()
    }

    #[test]
    fn names_the_pages_with_something_to_mend() {
        let (fits, long) = ("a".repeat(60), "b".repeat(61));
        let (deep, deeper) = ("c".repeat(75), "d".repeat(76));
        // Two UTF-16 units each, as the editor counts.
        let (faces, more_faces) = ("\u{1f600}".repeat(30), "\u{1f600}".repeat(31));
        let all = rows(&[
            ("", "Studio"),
            ("about", " STUDIO "),
            ("blank", "  "),
            ("deep", "Deep"),
            (&deep, "One"),
            (&deeper, "Two"),
            ("faces", &faces),
            ("fits", &fits),
            ("long", &long),
            ("more-faces", &more_faces),
            ("snake_case", "Snake"),
            ("uber", "\u{dc}ber uns"),
            ("uber-uns", "\u{fc}ber uns"),
        ]);
        let found = review(all, Some("p1"), None);
        assert_eq!(
            slugs(&found["mend"]),
            [
                "",
                "about",
                "blank",
                &deeper,
                "long",
                "more-faces",
                "snake_case",
                "uber",
                "uber-uns"
            ]
        );
        assert_eq!(
            (&found["count"], &found["mend_count"]),
            (&13.into(), &9.into())
        );
        assert_eq!(found["pages"].as_array().unwrap().len(), 13);
        assert_eq!(found["page"]["slug"], "about");
        assert_eq!(found["page"]["double"], true);
        assert_eq!(found["pages"][3]["double"], false);
        assert_eq!(review(rows(&[]), Some("gone"), None)["page"], Value::Null);
    }

    #[test]
    fn a_large_site_is_searched_instead_of_listed() {
        let names: Vec<_> = (0..2003)
            .map(|n| (format!("page_{n}"), format!("Page {n}")))
            .collect();
        let all: Vec<_> = names
            .iter()
            .map(|(slug, title)| (&slug[..], &title[..]))
            .collect();
        let found = review(rows(&all), None, None);
        assert_eq!(found["pages"], Value::Array(Vec::new()));
        assert_eq!(found["mend"].as_array().unwrap().len(), 200);
        assert_eq!(
            (&found["count"], &found["mend_count"]),
            (&2003.into(), &2003.into())
        );
        let search = |words| review(rows(&all), None, Some(words));
        assert_eq!(slugs(&search("PAGE 1999")["pages"]), ["page_1999"]);
        assert_eq!(slugs(&search("/page_200")["pages"])[0], "page_200");
        assert_eq!(slugs(&search("page")["pages"]).len(), 50);
        assert_eq!(search("page")["more"], true);
        assert_eq!(search("page 1999")["more"], false);
        assert!(slugs(&search("page zebra")["pages"]).is_empty());
    }
}
