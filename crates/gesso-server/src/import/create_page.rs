//! `POST /api/editor/pages`: a writer creates a page.
//!
//! A database with no site yet gets one default site in the same transaction,
//! so the first page after passkey setup does not need an import.

use super::editor_pages::{load_editor, EditorPage};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::publish::is_publishable_slug;
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{new_id, validate_id, Page, Site, MAX_NAME_LEN};
use gesso_core::roles::Permission;
use gesso_db::approvals;
use serde::Deserialize;
use serde_json::Map;

const DEFAULT_SITE_NAME: &str = "Site";
const DEFAULT_SITE_DOMAIN: &str = "localhost";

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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewPage {
    title: String,
    slug: String,
    #[serde(default)]
    site_id: Option<String>,
    starter: Option<String>,
    layout: Option<Layout>,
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
        if self.starter.is_some() && (self.site_id.is_some() || !self.slug.trim().is_empty()) {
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
        // Publishable slugs are `[a-z0-9-]`, empty for home, and not a
        // reserved folder name (`media`, `con`, `index`, …). `..` and
        // slashes fail the same check.
        if !is_publishable_slug(self.slug.trim()) {
            return Err(Fail::field("slug", "invalid slug"));
        }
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

fn slug_taken() -> Fail {
    ApiError::conflict("a page with this slug already exists").into()
}

async fn insert(
    state: &AppState,
    actor: Actor<'_>,
    title: String,
    slug: String,
    site_id: Option<String>,
    starter: Option<String>,
    layout: Option<Layout>,
) -> Res<Page> {
    let author = actor.user;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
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
                        settings: Map::new(),
                        created_at: 0,
                    },
                )
                .await?;
                new_site = true;
                site.id
            }
        },
    };
    let taken = gesso_db::pages::slugs_in(&mut tx, &site_id).await?;
    if taken.iter().any(|existing| existing == &slug) {
        return Err(slug_taken());
    }
    let article = matches!(layout, Some(Layout::Article));
    let template = starter.as_deref().unwrap_or(match layout {
        Some(Layout::Landing) => "product-launch",
        _ => "blank",
    });
    let site_name = gesso_db::sites::get_in(&mut tx, &site_id)
        .await?
        .map_or_else(String::new, |site| site.name);
    let invalid = |_| Fail::field("starter", "invalid template");
    let mut instance =
        crate::templates::instantiate(template, &site_id, &site_name).map_err(invalid)?;
    if starter.is_some() {
        crate::appearance::start_in(&mut tx, actor, &site_id, &site_name, &instance.look).await?;
    } else if new_site {
        let look = crate::templates::load("blank").map_err(invalid)?.look;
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
        crate::templates::insert_collections(&mut tx, &instance).await?;
        let mut home = None;
        for (i, mut page) in instance.pages.into_iter().enumerate() {
            if i == home_i {
                page.title = title.clone();
            }
            let created = match crate::templates::create_page_in(&mut tx, page).await {
                Ok(page) => page,
                Err(gesso_db::DbError::Conflict) => return Err(slug_taken()),
                Err(err) => return Err(err.into()),
            };
            approvals::note_editor(&mut tx, &created.id, author).await?;
            if i == home_i {
                home = Some(created);
            }
        }
        tx.commit().await.map_err(gesso_db::DbError::from)?;
        return home.ok_or_else(|| Fail::field("starter", "expected a home page"));
    }
    let mut page = instance.pages.swap_remove(home_i);
    if let Some(heading) = page.tree.children.iter_mut().find(|n| n.kind == "heading") {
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
        let mut intro = gesso_core::content::Node {
            id: new_id(),
            kind: "text".into(),
            text: Some("Introduce your story here.".into()),
            style: Map::new(),
            binding: None,
            children: vec![],
        };
        intro.style.insert("font-size".into(), "1.25rem".into());
        intro.style.insert("line-height".into(), "1.65".into());
        intro.style.insert("color".into(), muted.into());
        if themed {
            intro.style.insert("max-width".into(), "34em".into());
        }
        page.tree.children.push(intro);
    }
    page.site_id = site_id;
    page.slug = slug;
    page.title = title;
    page.updated_at = 0;
    let page = match crate::templates::create_page_in(&mut tx, page).await {
        Ok(page) => page,
        Err(gesso_db::DbError::Conflict) => return Err(slug_taken()),
        Err(err) => return Err(err.into()),
    };
    approvals::note_editor(&mut tx, &page.id, author).await?;
    tx.commit().await.map_err(gesso_db::DbError::from)?;
    Ok(page)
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
    let slug = body.slug.trim().to_owned();
    let site_id = body
        .site_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let author = user.0.user_id.as_str();
    let from = ip.to_string();
    let actor = Actor {
        user: author,
        ip: Some(&from),
    };
    let page = insert(
        &state,
        actor,
        title,
        slug,
        site_id,
        body.starter,
        body.layout,
    )
    .await?;
    if let Err(err) = gesso_db::audit::record(
        &state.pool,
        "page.create",
        Some(author),
        Some(page.id.as_str()),
        Some(&from),
        None,
    )
    .await
    {
        tracing::error!(error = %err, "audit write failed");
    }
    Ok((
        StatusCode::CREATED,
        Json(load_editor(&state.pool, &page).await?),
    ))
}
