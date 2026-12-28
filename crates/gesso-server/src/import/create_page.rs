//! `POST /api/editor/pages`: a writer creates a page.
//!
//! A database with no site yet gets one default site in the same transaction,
//! so the first page after passkey setup does not need an import.

use super::editor_pages::{load_editor, EditorPage};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::media::Ingested;
use crate::publish::{check_page_path, parse_language, LANG_KEY};
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::changes::{extras_from_seo, extras_into_seo};
use gesso_core::content::{
    address, new_id, validate_id, Node, Page, Site, Target, MAX_NAME_LEN, STARTER_KEY, ZONE_KEY,
};
use gesso_core::languages;
use gesso_core::reach::Reach;
use gesso_core::repeat::OPTIONAL;
use gesso_core::roles::Permission;
use gesso_core::zone::Zone;
use gesso_db::rights::{Because, Right};
use gesso_db::{approvals, audit, DbError};
use serde::Deserialize;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;

const DEFAULT_SITE_NAME: &str = "Site";
pub(crate) const DEFAULT_SITE_DOMAIN: &str = "localhost";

/// Control characters (NUL, newlines, C1) and bidi overrides must not become
/// a page name or the starter heading.
fn title_banned(title: &str) -> bool {
    title.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Layout {
    Blank,
    Article,
    Landing,
    About,
    Contact,
    Prices,
    Gallery,
    Team,
}

impl Layout {
    /// The ready-made sections that a page of this kind begins with. All that
    /// it says is in `sections.json`.
    fn sections(&self) -> &'static [&'static str] {
        match self {
            Self::Blank | Self::Article | Self::Landing => &[],
            Self::About => &["text-picture", "values", "call"],
            Self::Contact => &["contact", "hours", "address"],
            Self::Prices => &["price-list", "questions", "call"],
            Self::Gallery => &["pictures", "call"],
            Self::Team => &["team", "action"],
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewPage {
    title: String,
    /// Empty is the home page. Without it the address is made from the title.
    slug: Option<String>,
    #[serde(default)]
    site_id: Option<String>,
    starter: Option<String>,
    layout: Option<Layout>,
    /// A page that somebody saved, by its id.
    template: Option<String>,
    /// Zone of the browser, for a site that is made with its first page.
    #[serde(rename = "timeZone")]
    time_zone: Option<String>,
    /// Language of what visitors will read, for the same.
    lang: Option<String>,
}

/// What a new site has from the browser of whoever makes it. A browser can know
/// a zone that this program does not, and then nobody has chosen yet.
#[derive(Default)]
struct Own {
    zone: Option<Zone>,
    lang: Option<String>,
}

impl WireBody for NewPage {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        if self.starter.is_some() && self.layout.is_some() {
            return Err(Fail::field(
                "layout",
                "choose a site starter or a page layout",
            ));
        }
        if let Some(template) = &self.template {
            if self.starter.is_some() || self.layout.is_some() {
                return Err(Fail::field(
                    "template",
                    "choose a template or a page layout",
                ));
            }
            validate_id(template).map_err(|_| Fail::field("template", "invalid id"))?;
        }
        let slug = self.slug.as_deref().unwrap_or_default().trim();
        if self.starter.is_some() && (self.site_id.is_some() || !slug.is_empty()) {
            return Err(Fail::field("starter", "only available for a new site"));
        }
        let title = self.title.trim();
        if title.is_empty() {
            return Err(Fail::field("title", "required"));
        }
        if title.len() > MAX_NAME_LEN {
            return Err(Fail::field("title", "too long"));
        }
        if title_banned(title) {
            return Err(Fail::field("title", "invalid title"));
        }
        // A path like `docs/setup`, empty for home, and not a folder the site
        // keeps for itself. `..` fails the same check.
        check_page_path(slug)?;
        if let Some(id) = self.site_id.as_deref() {
            let id = id.trim();
            if !id.is_empty() {
                validate_id(id).map_err(|_| Fail::field("site_id", "invalid id"))?;
            }
        }
        Ok(())
    }
}

fn writer(user: Option<Extension<AuthUser>>) -> Res<AuthUser> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized().into());
    };
    user.require(Permission::Edit)?;
    Ok(user)
}

/// Store one page and record who made it. A starter makes several, and each is
/// a page created.
async fn create(
    tx: &mut SqliteConnection,
    page: Page,
    by: Actor<'_>,
    right: Right<'_>,
) -> Res<Page> {
    let page = crate::templates::create_page_in(tx, page, right).await?;
    note_made(tx, &page, by).await?;
    Ok(page)
}

async fn note_made(tx: &mut SqliteConnection, page: &Page, by: Actor<'_>) -> Res<()> {
    approvals::note_editor(tx, &Target::page(&page.id), by.user).await?;
    audit::record(
        &mut *tx,
        "page.create",
        Some(by.user),
        Some(&page.id),
        by.ip,
        None,
    )
    .await?;
    Ok(())
}

/// The address somebody chose, or a free one made from the title.
async fn free_or(
    tx: &mut SqliteConnection,
    reach: &Reach,
    site: &str,
    slug: Option<String>,
    title: &str,
) -> Res<String> {
    Ok(match slug {
        Some(slug) if reach.has_address(&slug) => slug,
        Some(_) => return Err(ApiError::outside().into()),
        None => {
            let mut base = address::slug_or(title, "page");
            // Below the first folder that they work on.
            if reach.is_limited() {
                match reach.folder().ok_or_else(ApiError::outside)? {
                    "" => {}
                    at => base = format!("{at}/{base}"),
                }
            }
            gesso_db::addresses::free_path_in(tx, site, &base).await?
        }
    })
}

/// The page is made: say whose its words are, and what waits for it.
async fn finish(state: &AppState, mut tx: gesso_db::Tx, actor: Actor<'_>, page: Page) -> Res<Page> {
    let made = Target::page(&page.id);
    gesso_db::pending::made_by_in(&mut tx, &made, Some(actor.user)).await?;
    // An entry of the menu that led nowhere waits for this draft from now on.
    let waits = crate::appearance::waits_in(&mut tx, &page.site_id, &page.slug).await?;
    let owed = crate::publish::owe_if(state, waits);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(page)
}

/// Where the writing begins. Visitors do not see it before something is in it.
fn empty_text(seo: &mut Map<String, Value>) -> Node {
    let text = Node {
        id: new_id(),
        kind: "rich-text".into(),
        text: Some(String::new()),
        style: Map::new(),
        binding: None,
        children: vec![],
    };
    let mut extras = extras_from_seo(seo);
    let own = extras.entry(text.id.clone()).or_default();
    own.insert(OPTIONAL.into(), Value::Bool(true));
    extras_into_seo(seo, &extras);
    text
}

/// Settings of a new site: its days begin where whoever makes it is. The
/// starter says for which trade its words are.
fn settings_with(own: Own, starter: Option<&str>) -> Map<String, Value> {
    let zone = own.zone.map(|zone| (ZONE_KEY, zone.name().into()));
    let lang = own.lang.map(|lang| (LANG_KEY, lang.into()));
    let starter = starter.map(|id| (STARTER_KEY, id.into()));
    let all = [zone, lang, starter].into_iter().flatten();
    all.map(|(key, value)| (key.to_owned(), value)).collect()
}

/// Create the page, with what its starter brings along. The files of its
/// pictures are written first, and taken away again when nothing came of it.
async fn insert(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    title: String,
    slug: Option<String>,
    site_id: Option<String>,
    from: (Option<String>, Option<Layout>),
    own: Own,
) -> Res<Page> {
    let mut files = Vec::new();
    let lang = own.lang.as_deref().and_then(languages::spoken);
    if let Some(starter) = &from.0 {
        if gesso_db::sites::first_id_in(
            &mut *state
                .pool
                .acquire()
                .await
                .map_err(gesso_db::DbError::from)?,
        )
        .await?
        .is_some()
        {
            return Err(ApiError::conflict("a site already exists").into());
        }
        for picture in crate::templates::pictures(starter, lang)
            .map_err(|_| Fail::field("starter", "invalid template"))?
        {
            let kept = crate::media::ingest_bytes(
                state,
                &picture.bytes,
                &picture.name,
                &picture.alt,
                &user.0.user_id,
            );
            match kept.await {
                Ok(file) => files.push(file),
                Err(e) => {
                    crate::media::rollback_ingested(state, files).await;
                    return Err(e.into());
                }
            }
        }
    }
    let made = write(state, (user, ip), title, slug, site_id, from, own, &files).await;
    crate::media::end_ingested(state, files, made.is_ok()).await;
    made
}

#[allow(clippy::too_many_arguments)]
async fn write(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    title: String,
    slug: Option<String>,
    site_id: Option<String>,
    (starter, layout): (Option<String>, Option<Layout>),
    own: Own,
    files: &[Ingested<'_>],
) -> Res<Page> {
    let actor = Actor::of(user, ip);
    let mut tx = user.begin(&state.pool).await?;
    let mut new_site = false;
    let site_id = match site_id {
        Some(id) => {
            if gesso_db::sites::get_in(&mut tx, &id).await?.is_none() {
                return Err(ApiError::not_found().into());
            }
            id
        }
        None => match gesso_db::sites::first_id_in(&mut tx).await? {
            Some(_) if starter.is_some() => {
                return Err(ApiError::conflict("a site already exists").into())
            }
            Some(id) => id,
            None => {
                let site = gesso_db::sites::create_in(
                    &mut tx,
                    Site {
                        id: new_id(),
                        name: if starter.is_some() {
                            title.clone()
                        } else {
                            DEFAULT_SITE_NAME.into()
                        },
                        domain: DEFAULT_SITE_DOMAIN.into(),
                        settings: settings_with(own, starter.as_deref()),
                        created_at: 0,
                    },
                )
                .await?;
                new_site = true;
                site.id
            }
        },
    };
    let sections = layout.as_ref().map_or(&[][..], Layout::sections);
    let article = matches!(layout, Some(Layout::Article));
    let blank = matches!(layout, None | Some(Layout::Blank));
    let template = starter.as_deref().unwrap_or(match layout {
        Some(Layout::Landing) => "product-launch",
        _ => "blank",
    });
    let site = gesso_db::sites::get_in(&mut tx, &site_id).await?;
    let lang = (site.as_ref()).and_then(|site| crate::templates::spoken(&site.settings));
    let site_name = site.map_or_else(String::new, |site| site.name);
    let invalid = |_| Fail::field("starter", "invalid template");
    let mut instance =
        crate::templates::instantiate(template, &site_id, &site_name, lang).map_err(invalid)?;
    if starter.is_some() {
        crate::appearance::start_in(&mut tx, actor, &site_id, &site_name, &instance.look).await?;
    } else if new_site {
        let look = crate::templates::load("blank", None).map_err(invalid)?.look;
        crate::appearance::start_in(&mut tx, actor, &site_id, &site_name, &look).await?;
    }
    let home_i = instance
        .pages
        .iter()
        .position(|p| p.slug.is_empty())
        .ok_or_else(|| Fail::field("starter", "expected a home page"))?;
    // Without a theme a page falls back to the browser's own serif. Themed sites set the font.
    let themed = crate::appearance::has_font_in(&mut tx, &site_id).await?;
    if !themed {
        let style = &mut instance.pages[home_i].tree.style;
        style.insert("font-family".into(), "system-ui, sans-serif".into());
    }
    if starter.is_some() {
        for file in files.iter().filter_map(Ingested::new_row) {
            gesso_db::media::insert_in(&mut tx, &file).await?;
        }
        crate::templates::insert_collections(&mut tx, &instance, user.design()).await?;
        for form in &instance.forms {
            crate::forms::create_sample(&mut tx, actor, &site_id, form).await?;
        }
        let mut home = None;
        for (i, mut page) in instance.pages.into_iter().enumerate() {
            if i == home_i {
                page.title = title.clone();
            }
            let created = create(&mut tx, page, actor, user.design()).await?;
            if i == home_i {
                home = Some(created);
            }
        }
        tx.commit().await.map_err(gesso_db::DbError::from)?;
        return home.ok_or_else(|| Fail::field("starter", "expected a home page"));
    }
    let mut page = instance.pages.swap_remove(home_i);
    if !sections.is_empty() {
        let tree = crate::publish::sections::page_of(&mut tx, &site_id, &title, sections).await?;
        let (mut tree, extras) = crate::render::layout::stored(&tree);
        if !themed {
            tree.style
                .insert("font-family".into(), "system-ui, sans-serif".into());
        }
        page.tree = tree;
        page.seo = Map::new();
        extras_into_seo(&mut page.seo, &extras);
    } else if let Some(heading) = page.tree.children.iter_mut().find(|n| n.kind == "heading") {
        heading.text = Some(title.clone());
    }
    if article {
        // A site without a theme has no look of its own for the article to take.
        let (look, muted): (&[_], _) = if themed {
            (&[], "var(--site-muted)")
        } else {
            let look = &[
                ("padding", "72px 9%"),
                ("background-color", "#fff8ee"),
                ("color", "#482811"),
                ("font-family", "Georgia"),
                ("min-height", "70vh"),
            ];
            (look, "#724833")
        };
        for (key, value) in look {
            page.tree.style.insert((*key).into(), (*value).into());
        }
        let mut intro = empty_text(&mut page.seo);
        intro.style.insert("font-size".into(), "1.25rem".into());
        intro.style.insert("line-height".into(), "1.65".into());
        intro.style.insert("color".into(), muted.into());
        if themed {
            intro.style.insert("max-width".into(), "34em".into());
        }
        page.tree.children.push(intro);
    } else if blank {
        let mut text = empty_text(&mut page.seo);
        for (key, value) in [
            ("margin", "var(--site-space-l) 0 0"),
            ("font-size", "var(--site-text-normal)"),
            ("line-height", "1.65"),
            // About 65 characters.
            ("max-width", "34em"),
        ] {
            text.style.insert(key.into(), value.into());
        }
        page.tree.children.push(text);
    }
    page.slug = free_or(&mut tx, &user.0.reach(), &site_id, slug, &title).await?;
    page.site_id = site_id;
    page.title = title;
    page.updated_at = 0;
    let page = create(&mut tx, page, actor, Right::Allowed(Because::ServerMade)).await?;
    finish(state, tx, actor, page).await
}

/// A page like one that somebody saved, on the site it was saved on.
async fn from_template(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    site: Option<String>,
    template: &str,
    (title, slug): (String, Option<String>),
) -> Res<Page> {
    let actor = Actor::of(user, ip);
    let mut tx = user.begin(&state.pool).await?;
    let gone = || Fail::field("template", "This template is not there any more.");
    let site = match site {
        Some(site) => site,
        None => gesso_db::sites::first_id_in(&mut tx)
            .await?
            .ok_or_else(gone)?,
    };
    let slug = free_or(&mut tx, &user.0.reach(), &site, slug, &title).await?;
    let page = gesso_db::page_templates::page_in(&mut tx, &site, template, (title, slug));
    let page = page.await.map_err(|e| match e {
        DbError::NotFound => gone(),
        e => e.into(),
    })?;
    note_made(&mut tx, &page, actor).await?;
    finish(state, tx, actor, page).await
}

pub async fn create_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<NewPage>,
) -> Res<(StatusCode, Json<EditorPage>)> {
    let user = writer(user)?;
    if body.starter.is_some() {
        // A starter also creates collections.
        user.require(Permission::ManageSchema)?;
    }
    let title = body.title.trim().to_owned();
    let slug = match body.starter {
        Some(_) => Some(String::new()),
        None => body.slug.map(|slug| slug.trim().to_owned()),
    };
    let site_id = body
        .site_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let ip = ip.to_string();
    if let Some(template) = body.template {
        let new = (title, slug);
        let page = from_template(&state, (&user, &ip), site_id, &template, new).await?;
        let page = load_editor(&state.pool, &page).await?;
        return Ok((StatusCode::CREATED, Json(page)));
    }
    let page = insert(
        &state,
        (&user, &ip),
        title,
        slug,
        site_id,
        (body.starter, body.layout),
        Own {
            zone: body.time_zone.as_deref().and_then(Zone::named),
            lang: body.lang.as_deref().and_then(parse_language),
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(load_editor(&state.pool, &page).await?),
    ))
}
