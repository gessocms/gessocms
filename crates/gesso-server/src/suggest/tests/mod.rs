//! The service without an app and without a model: what they would send is
//! recorded here.

mod addresses;
mod answers;
mod apart;
mod blocks;
mod decisions;
mod edits;
pub(crate) mod files;
mod finding;
mod gone;
mod history;
mod outlines;
mod people;
mod reviews;
mod site;
mod translations;

use super::address;
use super::change::{self, Done, Edits, New, Who};
use super::decide::{self, Kept, Published, Which};
use super::names::Names;
use super::outline::View;
use super::read::{self, Read};
use super::refs::Refs;
use super::refusal::{Problem, Refusal};
use super::tell;
use crate::auth::AuthUser;
use crate::policy::Bypass;
use crate::testkit::{App, Person, SITE};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use gesso_core::changes::{ChangeSource, Op};
use gesso_core::content::{Target, TargetKind};
use gesso_core::roles::Role;
use gesso_db::change_sets::{self, ChangeSet, Overlaps};
use gesso_db::changes::NewChange;
use gesso_db::revisions::Base;
use gesso_db::sessions::SessionUser;
use gesso_db::targets::Doc;
use gesso_db::Right;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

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
pub(crate) struct Bench {
    pub app: App,
    pub site: String,
    pub user: AuthUser,
    /// Connection of the app.
    pub key: String,
    /// The same person in the editor.
    pub owner: Person,
}

pub(crate) fn as_user(id: &str, name: &str, role: Role, design: bool) -> AuthUser {
    AuthUser(SessionUser {
        session: None,
        user_id: id.to_owned(),
        name: name.to_owned(),
        role,
        design,
        messages: false,
        own: None,
        strong: true,
        needs_two_factor: false,
        visits_until: None,
    })
}

impl Bench {
    /// With the pages of a starter.
    pub async fn with(starter: &str) -> Self {
        Self::on(App::new().await, starter).await
    }

    pub async fn on(app: App, starter: &str) -> Self {
        sqlx::query("DELETE FROM sites")
            .execute(&app.pool)
            .await
            .unwrap();
        let owner = app.person("Ana", "owner").await;
        let body = json!({ "title": "Casa Lume", "slug": "", "starter": starter });
        owner.post("/api/editor/pages", body).await.expect(201);
        let site = sqlx::query_scalar("SELECT id FROM sites");
        let site: String = site.fetch_one(&app.pool).await.unwrap();
        Self::of(app, site, owner).await
    }

    /// With nothing on it.
    pub async fn bare() -> Self {
        let app = App::new().await;
        let owner = app.person("Ana", "owner").await;
        Self::of(app, SITE.to_owned(), owner).await
    }

    async fn of(app: App, site: String, owner: Person) -> Self {
        let mut bench = Self {
            user: as_user(&owner.id, "Ana", Role::Owner, true),
            app,
            site,
            key: String::new(),
            owner,
        };
        bench.key = bench.connect(&bench.owner.id).await;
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
            person: false,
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

    /// Somebody else on this site.
    pub async fn colleague(&self, name: &str, role: Role) -> AuthUser {
        let person = self.app.person(name, role.as_str()).await;
        as_user(&person.id, name, role, role == Role::Owner)
    }

    pub async fn target(&self, at: &str) -> Target {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let mut names = Names::load(&mut conn, &self.site).await.unwrap();
        match address::find(&mut conn, &mut names, at).await.unwrap() {
            address::Thing::Doc(target) => target,
            address::Thing::File(id) => panic!("{id} is a file"),
        }
    }

    /// The draft as it is stored.
    pub async fn doc(&self, target: &Target) -> Doc {
        let mut conn = self.app.pool.acquire().await.unwrap();
        Doc::get_in(&mut conn, target).await.unwrap().unwrap()
    }

    /// A person saves this in the editor.
    pub async fn person_writes(&self, who: &AuthUser, target: &Target, patch: Vec<Op>) {
        let new = NewChange {
            site_id: &self.site,
            target,
            source: ChangeSource::User,
            patch,
            built: &[],
            created_by: Some(&who.0.user_id),
            ip: None,
            keep: true,
            right: Right::Design,
        };
        let here = gesso_db::sessions::Asked::Here;
        let saved = gesso_db::changes::save(&self.app.pool, here, new, Base::default()).await;
        saved.unwrap();
    }

    /// The person publishes what is at this address.
    pub async fn go_live(&self, at: &str) {
        let target = self.target(at).await;
        let of = match target.kind {
            TargetKind::Page => format!("/pages/{}", target.id),
            _ => format!("/items/{}", target.id),
        };
        self.owner.publish(&of).await.expect(200);
    }

    /// A picture in the library, by its address.
    pub async fn picture(&self, name: &str, alt: &str) -> String {
        let shade = name.bytes().fold(0u8, u8::wrapping_add);
        let row = self.owner.upload(shade).await;
        let id = row["id"].as_str().unwrap().to_owned();
        sqlx::query("UPDATE media SET original_name = ?, alt = ? WHERE id = ?")
            .bind(name)
            .bind(alt)
            .bind(&id)
            .execute(&self.app.pool)
            .await
            .unwrap();
        let mut conn = self.app.pool.acquire().await.unwrap();
        let mut names = Names::load(&mut conn, &self.site).await.unwrap();
        names.learn(&mut conn, &id).await.unwrap();
        names.file(&id).unwrap().address.clone()
    }

    /// The full id of the block with this short name.
    pub async fn block(&self, target: &Target, short: &str) -> String {
        let refs = Refs::of(&self.doc(target).await.node());
        match refs.find(short) {
            super::refs::Found::One(id) => id,
            other => panic!("{short}: {other:?}"),
        }
    }

    pub async fn set(&self, id: &str) -> ChangeSet {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let set = change_sets::get_in(&mut conn, &self.site, id).await;
        set.unwrap().unwrap()
    }

    /// The person of this bench keeps everything that is open.
    pub async fn keep(&self, id: &str, overlaps: &BTreeMap<String, Overlaps>) -> Kept {
        self.keep_as(&self.user, id, overlaps).await.unwrap()
    }

    pub async fn keep_as(
        &self,
        user: &AuthUser,
        id: &str,
        overlaps: &BTreeMap<String, Overlaps>,
    ) -> Result<Kept, StatusCode> {
        self.keep_some(user, id, Which::All, overlaps).await
    }

    pub async fn keep_some(
        &self,
        user: &AuthUser,
        id: &str,
        which: Which<'_>,
        overlaps: &BTreeMap<String, Overlaps>,
    ) -> Result<Kept, StatusCode> {
        let set = self.set(id).await;
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let state = &self.app.state;
        let bypass = Bypass::default();
        let kept = decide::keep(&mut tx, state, (user, None), &bypass, &set, which, overlaps).await;
        let (kept, after) = kept.map_err(|fail| fail.into_response().status())?;
        tx.commit().await.unwrap();
        after.run(state).await;
        Ok(kept)
    }

    pub async fn take_back(&self, id: &str) -> usize {
        let set = self.set(id).await;
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let by = (Some(self.user.0.user_id.as_str()), None);
        let gone = decide::take_back(&mut tx, &self.app.state, by, &set, Which::All).await;
        tx.commit().await.unwrap();
        gone.unwrap().trashed
    }

    /// A person takes back what was kept.
    pub async fn undo(&self, id: &str) {
        let set = self.set(id).await;
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let (state, bypass) = (&self.app.state, Bypass::default());
        let done = decide::undo(
            &mut tx,
            state,
            (&self.user, None),
            &bypass,
            &set,
            Which::All,
        )
        .await;
        let after = done.map_err(|fail| fail.into_response().status()).unwrap();
        let after = after.unwrap();
        tx.commit().await.unwrap();
        after.run(state).await;
    }

    pub async fn publish(&self, id: &str) -> Result<Published, Refusal> {
        self.publish_at(id, None).await
    }

    pub async fn publish_at(&self, id: &str, due: Option<i64>) -> Result<Published, Refusal> {
        let set = self.set(id).await;
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let state = &self.app.state;
        let done = decide::publish(&mut tx, state, self.who(), &set, due).await;
        let (published, after) = refusal(done)?;
        tx.commit().await.unwrap();
        after.run(state).await;
        Ok(published)
    }

    pub async fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        let count = sqlx::query_scalar(sqlx::AssertSqlSafe(sql));
        count.fetch_one(&self.app.pool).await.unwrap()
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
pub(crate) fn find(outline: &str, text: &str) -> String {
    // Not in the name of a block, which is made of random letters.
    let words = |line: &str| match line.split_once(']') {
        Some((_, words)) if !text.contains(['[', ']']) => words.contains(text),
        _ => line.contains(text),
    };
    let line = outline.lines().find(|line| words(line));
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
    translation_of: None,
    language: None,
};
