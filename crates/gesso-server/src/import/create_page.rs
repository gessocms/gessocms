//! `POST /api/editor/pages`: a writer creates a page.
//!
//! A database with no site yet gets one default site in the same transaction,
//! so the first page after passkey setup does not need an import.

use super::editor_pages::{to_editor, EditorPage};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{new_id, validate_id, validate_slug, Node, Page, Site, MAX_NAME_LEN};
use serde::Deserialize;
use serde_json::Map;

const DEFAULT_SITE_NAME: &str = "Site";
const DEFAULT_SITE_DOMAIN: &str = "localhost";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewPage {
    title: String,
    slug: String,
    #[serde(default)]
    site_id: Option<String>,
}

impl WireBody for NewPage {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err(Fail::field("title", "required"));
        }
        if title.len() > MAX_NAME_LEN {
            return Err(Fail::field("title", "too long"));
        }
        // `validate_slug` allows only `[a-z0-9-]`, so `..`, slashes and
        // encoded dots cannot become a path.
        validate_slug(self.slug.trim(), true).map_err(|_| Fail::field("slug", "invalid slug"))?;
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
    if !user.0.role.can_edit() {
        return Err(ApiError::forbidden("not allowed").into());
    }
    Ok(user)
}

fn starter_tree(title: &str) -> Node {
    Node {
        id: new_id(),
        kind: "section".into(),
        style: Map::new(),
        text: None,
        binding: None,
        children: vec![Node {
            id: new_id(),
            kind: "heading".into(),
            style: Map::new(),
            text: Some(title.to_owned()),
            binding: None,
            children: vec![],
        }],
    }
}

fn slug_taken() -> Fail {
    ApiError::conflict("a page with this slug already exists").into()
}

async fn insert(
    state: &AppState,
    title: String,
    slug: String,
    site_id: Option<String>,
) -> Res<Page> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let site_id = match site_id {
        Some(id) => {
            if gesso_db::sites::get_in(&mut tx, &id).await?.is_none() {
                return Err(ApiError::not_found().into());
            }
            id
        }
        None => match gesso_db::sites::first_id_in(&mut tx).await? {
            Some(id) => id,
            None => {
                let site = gesso_db::sites::create_in(
                    &mut tx,
                    Site {
                        id: new_id(),
                        name: DEFAULT_SITE_NAME.into(),
                        domain: DEFAULT_SITE_DOMAIN.into(),
                        settings: Map::new(),
                        created_at: 0,
                    },
                )
                .await?;
                site.id
            }
        },
    };
    let taken = gesso_db::pages::slugs_in(&mut tx, &site_id).await?;
    if taken.iter().any(|existing| existing == &slug) {
        return Err(slug_taken());
    }
    let tree = starter_tree(&title);
    let page = Page {
        id: new_id(),
        site_id,
        slug,
        title,
        tree,
        seo: Map::new(),
        updated_at: 0,
    };
    let page = match gesso_db::pages::create_in(&mut tx, page).await {
        Ok(page) => page,
        Err(gesso_db::DbError::Conflict) => return Err(slug_taken()),
        Err(err) => return Err(err.into()),
    };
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
    let title = body.title.trim().to_owned();
    let slug = body.slug.trim().to_owned();
    let site_id = body
        .site_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let page = insert(&state, title, slug, site_id).await?;
    if let Err(err) = gesso_db::audit::record(
        &state.pool,
        "page.create",
        Some(user.0.user_id.as_str()),
        Some(page.id.as_str()),
        Some(&ip.to_string()),
        None,
    )
    .await
    {
        tracing::error!(error = %err, "audit write failed");
    }
    Ok((StatusCode::CREATED, Json(to_editor(&page))))
}
