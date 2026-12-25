//! The service without an app and without a model: what they would send is
//! recorded here.

mod outlines;

use super::change::{self, Done, Edits, New, Who};
use super::names::Names;
use super::outline::View;
use super::read::{self, Read};
use super::refusal::{Problem, Refusal};
use crate::auth::AuthUser;
use crate::testkit::{App, SITE};
use gesso_core::roles::Role;
use gesso_db::sessions::SessionUser;
use serde_json::{json, Map, Value};

pub(super) const STARTERS: [&str; 7] = [
    "blog",
    "changelog",
    "journal",
    "local-business",
    "north-studio",
    "portfolio",
    "product-launch",
];

/// A site, and somebody whose app works on it.
pub(super) struct Bench {
    pub app: App,
    pub site: String,
    pub user: AuthUser,
    /// Connection of the app.
    pub key: String,
}

fn as_user(id: &str, name: &str, role: Role, design: bool) -> AuthUser {
    AuthUser(SessionUser {
        session: None,
        user_id: id.to_owned(),
        name: name.to_owned(),
        role,
        design,
        strong: true,
        needs_two_factor: false,
    })
}

impl Bench {
    /// With the pages of a starter.
    pub async fn with(starter: &str) -> Self {
        let app = App::new().await;
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let owner = app.person("Ana", "owner").await;
        let body = json!({ "title": "Casa Lume", "slug": "", "starter": starter });
        owner.post("/api/editor/pages", body).await.expect(201);
        let site = sqlx::query_scalar("SELECT id FROM sites");
        let site: String = site.fetch_one(&app.pool).await.unwrap();
        Self::of(app, site, &owner.id).await
    }

    /// With nothing on it.
    pub async fn bare() -> Self {
        let app = App::new().await;
        let owner = app.person("Ana", "owner").await;
        Self::of(app, SITE.to_owned(), &owner.id).await
    }

    async fn of(app: App, site: String, user: &str) -> Self {
        let mut bench = Self {
            user: as_user(user, "Ana", Role::Owner, true),
            app,
            site,
            key: String::new(),
        };
        bench.key = bench.connect(user).await;
        bench
    }

    /// A connection of this person.
    pub async fn connect(&self, user: &str) -> String {
        let token = crate::auth::hash_secret(&gesso_core::content::new_id());
        let new = gesso_db::connections::NewKey {
            site_id: &self.site,
            user_id: user,
            name: "Claude",
            level: gesso_db::connections::Level::Publish,
            strong: false,
            token_hash: &token,
            expires_at: None,
        };
        let here = gesso_db::sessions::Asked::Here;
        let now = gesso_db::now_ms();
        gesso_db::connections::add_key(&self.app.pool, here, &new, None, now)
            .await
            .unwrap();
        let id =
            sqlx::query_scalar("SELECT id FROM ai_connections ORDER BY created_at DESC, id DESC");
        id.fetch_one(&self.app.pool).await.unwrap()
    }

    pub fn who(&self) -> Who<'_> {
        Who {
            user: &self.user,
            app: "Claude",
            connection: Some(&self.key),
            ip: None,
        }
    }

    pub async fn read(&self, at: &str) -> String {
        self.read_as(at, View::Outline).await.unwrap()
    }

    pub async fn read_as(&self, at: &str, view: View) -> Result<String, Refusal> {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let mut names = Names::load(&mut conn, &self.site).await.unwrap();
        let live = false;
        refusal(read::read(&mut conn, &mut names, Read { at, view, live }).await)
    }

    pub async fn edit(&self, edits: Value) -> Result<Done, Refusal> {
        self.edit_in(None, edits, Map::new()).await
    }

    pub async fn edit_in(
        &self,
        change: Option<&str>,
        edits: Value,
        rev: Map<String, Value>,
    ) -> Result<Done, Refusal> {
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let ask = Edits {
            edits: edits.as_array().unwrap(),
            rev: Some(&rev),
            note: "Say it better",
            change,
            most: 100,
        };
        let done = refusal(change::edit(&mut tx, &self.site, self.who(), ask).await)?;
        tx.commit().await.unwrap();
        Ok(done)
    }

    pub async fn create(&self, new: New<'_>) -> Result<Done, Refusal> {
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let state = &self.app.state;
        let made = change::create(&mut tx, state, &self.site, self.who(), new).await;
        let done = refusal(made)?;
        tx.commit().await.unwrap();
        Ok(done)
    }
}

#[track_caller]
pub(super) fn refusal<T>(result: Result<T, Problem>) -> Result<T, Refusal> {
    match result {
        Ok(done) => Ok(done),
        Err(Problem::Refused(refusal)) => Err(refusal),
        Err(Problem::Broken(error)) => panic!("{error:?}"),
    }
}

/// The short name of the first block whose line has `text` in it.
#[track_caller]
pub(super) fn find(outline: &str, text: &str) -> String {
    let line = outline.lines().find(|line| line.contains(text));
    let line = line.unwrap_or_else(|| panic!("no {text} in\n{outline}"));
    let from = line.find('[').unwrap() + 1;
    line[from..].split(']').next().unwrap().to_owned()
}

pub(super) const NEW: New<'static> = New {
    kind: "page",
    title: "Pricing",
    slug: None,
    description: None,
    fields: None,
    blocks: None,
    note: None,
    change: None,
};
