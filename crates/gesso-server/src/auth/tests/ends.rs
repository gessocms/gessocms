//! What ends when a person is removed, loses a role, signs out or gets a new
//! password. One list for everything that lets somebody in or shows a draft,
//! so that nothing new is forgotten in one of these places.
//!
//! The same list for people is in `docs-site/content/auth.md`, "What ends".

use super::browser::{member, Browser};
use super::sso::{person, scene, Scene, IN};
use super::*;
use crate::auth::session::hash_token;
use gesso_core::content::{Target, TargetKind};
use gesso_db::connections::{add_key, Level, NewKey};
use gesso_db::links::{self, NewLink};

const MIA: &str = "mia@example.test";

/// What Mia has left, and the invitations of others.
#[derive(Debug, PartialEq, Eq)]
struct Left {
    sessions: i64,
    /// AI apps, keys, and what an app has not picked up yet.
    apps: i64,
    /// Preview links that work: one to the whole site, one to a page.
    links: usize,
    invites: i64,
    invites_of_others: i64,
}

/// In the order of [`Left`].
type Row = (&'static str, [usize; 5]);

const BEFORE: [usize; 5] = [2, 2, 2, 1, 1];

const ENDS: &[Row] = &[
    // Of open invitations nobody knows who has them.
    ("removed", [0, 0, 0, 0, 0]),
    // What stays does no more than the new role may.
    ("now an editor", [2, 2, 2, 0, 1]),
    ("now a contributor", [2, 2, 1, 0, 1]),
    ("now a viewer", [2, 2, 0, 0, 1]),
    ("in no group of the provider", [0, 0, 0, 0, 1]),
    // Signing out. The person says whether apps and keys go as well.
    ("signs out", [1, 2, 2, 1, 1]),
    ("signs out one session", [1, 2, 2, 1, 1]),
    ("signs out one session and apps", [1, 0, 2, 1, 1]),
    ("signs out the others", [1, 2, 2, 1, 1]),
    ("signs out the others and apps", [1, 0, 2, 1, 1]),
    ("signs out everywhere", [0, 2, 2, 1, 1]),
    ("signs out everywhere and apps", [0, 0, 2, 1, 1]),
    ("a new browser was not them", [1, 0, 2, 1, 1]),
    ("signed out by an owner", [0, 0, 2, 1, 1]),
    ("the provider is required", [0, 2, 2, 1, 1]),
    // Another way in.
    ("new password", [1, 2, 2, 1, 1]),
    ("new password and apps", [1, 0, 2, 1, 1]),
    ("two-step sign-in", [1, 2, 2, 1, 1]),
    ("two-step sign-in and apps", [1, 0, 2, 1, 1]),
    ("recovery key", [0, 0, 2, 1, 1]),
    ("reset link", [0, 0, 2, 1, 1]),
    // The one session is the new one.
    ("reset link with the provider", [1, 0, 2, 1, 1]),
];

/// Mia is an owner, signed in twice, and has one of everything.
struct World {
    s: Scene,
    mia: Browser,
    other: Browser,
    id: String,
}

fn groups() -> Value {
    json!({ "groups": [{ "group": "bosses", "role": "owner" }] })
}

fn mia_with(groups: Value) -> Value {
    let mut who = person("mia", MIA);
    who["groups"] = groups;
    who
}

impl World {
    async fn new() -> Self {
        let mut s = scene(groups()).await;
        let password = s.password.clone();
        let (mia, id) = member(&s.env, &mut s.owner, "owner", "Mia", &password).await;
        let mut other = Browser::new(&s.env, "10.0.0.30");
        assert_eq!(other.sign_in(MIA, &password).await.status, StatusCode::OK);
        let mut world = Self { s, mia, other, id };
        world.fill().await;
        world
    }

    async fn fill(&mut self) {
        let pool = &self.s.env.state.pool;
        let site =
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)";
        sqlx::query(site).execute(pool).await.unwrap();
        let key = NewKey {
            site_id: "s",
            user_id: &self.id,
            name: "Script",
            level: Level::Publish,
            strong: true,
            token_hash: &[1; 32],
            expires_at: None,
        };
        assert!(
            add_key(pool, gesso_db::sessions::Asked::Here, &key, None, now())
                .await
                .unwrap()
                .is_some()
        );
        sqlx::query(
            "INSERT INTO ai_codes (code_hash, site_id, user_id, name, client_id, host,
                 redirect_uri, challenge, level, strong, replaces, expires_at)
             VALUES (x'01', 's', ?, 'App', 'c', 'h', 'r', 'c', 'look', 1, 0, ?)",
        )
        .bind(&self.id)
        .bind(now() + 60_000)
        .execute(pool)
        .await
        .unwrap();
        let page = Target {
            kind: TargetKind::Page,
            id: "p".into(),
        };
        let mut tx = gesso_db::begin_immediate(pool).await.unwrap();
        for (secret, target) in [([1; 32], None), ([2; 32], Some(&page))] {
            let new = NewLink {
                token_hash: &secret,
                site_id: "s",
                target,
                password_hash: None,
                comments: false,
                note: None,
                created_by: &self.id,
                expires_at: now() + 60_000,
                ip: None,
            };
            links::create_in(&mut tx, gesso_db::sessions::Asked::Here, new)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        for browser in [&mut self.mia, &mut self.s.owner] {
            let made = browser
                .post("/api/auth/invites", json!({ "role": "editor" }))
                .await;
            assert_eq!(made.status, StatusCode::OK, "{:?}", made.body);
        }
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let count = sqlx::query_scalar(sql).bind(&self.id);
        count.fetch_one(&self.s.env.state.pool).await.unwrap()
    }

    async fn left(&self) -> Left {
        let mut conn = self.s.env.state.pool.acquire().await.unwrap();
        let mut working = 0;
        for secret in [[1; 32], [2; 32]] {
            let link = links::open_in(&mut conn, &secret).await.unwrap();
            working += usize::from(link.is_some_and(|link| link.works(now())));
        }
        drop(conn);
        const APPS: &str = "SELECT (SELECT count(*) FROM ai_connections WHERE user_id = ?1)
            + (SELECT count(*) FROM ai_codes WHERE user_id = ?1)";
        const OPEN: &str = "SELECT count(*) FROM invites WHERE used_at IS NULL AND created_by = ?";
        const REST: &str = "SELECT count(*) FROM invites WHERE used_at IS NULL AND created_by <> ?";
        Left {
            sessions: self
                .count("SELECT count(*) FROM sessions WHERE user_id = ?")
                .await,
            apps: self.count(APPS).await,
            links: working,
            invites: self.count(OPEN).await,
            invites_of_others: self.count(REST).await,
        }
    }

    async fn role(&mut self, role: &str) -> Reply {
        let uri = format!("/api/auth/users/{}", self.id);
        let body = Some(json!({ "role": role }));
        self.s.owner.call(Method::PATCH, &uri, body).await
    }

    async fn reset(&mut self) -> Value {
        let uri = format!("/api/auth/users/{}/reset", self.id);
        self.s.owner.post(&uri, json!({})).await.body["token"].clone()
    }

    async fn recover(&mut self, key: &Value) -> Reply {
        let body = json!({ "key": key, "password": test_secret() });
        let mut anybody = self.s.browser();
        anybody.post("/api/auth/password/recover", body).await
    }

    /// `end`: with the AI apps and keys.
    async fn act(&mut self, what: &str, end: bool) -> Option<Reply> {
        let of = format!("/api/auth/users/{}", self.id);
        let password = self.s.password.clone();
        let with = json!({ "endConnections": end });
        Some(match what {
            "removed" => self.s.owner.call(Method::DELETE, &of, None).await,
            "now an editor" => self.role("editor").await,
            "now a contributor" => self.role("contributor").await,
            "now a viewer" => self.role("viewer").await,
            "in no group of the provider" => {
                let mut mia = self.s.browser();
                let reset = json!({ "reset": self.reset().await });
                self.s.round(&mut mia, reset, mia_with(json!([]))).await;
                // Her role comes from a group now, and then the group is gone.
                assert_eq!(self.role("editor").await.status, StatusCode::OK);
                let in_group = mia_with(json!(["bosses"]));
                assert_eq!(self.s.sign_in(in_group).await.1, IN);
                self.refill().await;
                let place = self.s.sign_in(mia_with(json!([]))).await.1;
                assert_eq!(place, "/editor/?sso=no-group");
                return None;
            }
            "signs out" => self.mia.post("/api/auth/logout", json!({})).await,
            "signs out one session" => {
                let account = self.mia.get("/api/auth/account").await.body;
                let mut devices = account["devices"].as_array().unwrap().iter();
                let other = devices.find(|one| one["current"] == false).unwrap();
                let body = json!({ "id": other["id"], "endConnections": end });
                self.mia.post("/api/auth/devices/revoke", body).await
            }
            "signs out the others" => self.mia.post("/api/auth/logout/others", with).await,
            "signs out everywhere" => self.mia.post("/api/auth/logout/everywhere", with).await,
            "a new browser was not them" => {
                let asked = self.mia.get("/api/auth/browsers").await.body;
                let body = json!({ "id": asked["browsers"][0]["id"], "mine": false });
                let reply = self.mia.post("/api/auth/browsers", body).await;
                assert!(!self.other.is_in().await && self.mia.is_in().await);
                reply
            }
            "signed out by an owner" => {
                let reply = self.s.owner.post(&format!("{of}/logout"), json!({})).await;
                assert_eq!(reply.body["ended"], 2);
                reply
            }
            "the provider is required" => {
                self.s.connect_owner().await;
                let boss = self.s.owner_id().await;
                let owner = person("boss", super::sso::MAIL);
                assert_eq!(self.s.sign_in(owner).await.1, IN);
                self.s.require(&[&boss]).await
            }
            "new password" => {
                let next = test_secret();
                let body = json!({ "currentPassword": password, "password": next,
                    "disable": false, "endConnections": end });
                self.mia.post("/api/auth/password", body).await
            }
            "two-step sign-in" => {
                let begin = json!({ "currentPassword": password });
                let begun = self.mia.post("/api/auth/two-factor/begin", begin).await;
                let secret = begun.body["secret"].as_str().unwrap();
                let code = crate::auth::totp::current_code(secret, now());
                let body = json!({ "code": code, "endConnections": end });
                self.mia.post("/api/auth/two-factor/enable", body).await
            }
            "recovery key" => {
                let key = test_secret();
                sqlx::query("UPDATE passwords SET recovery_hash = ? WHERE user_id = ?")
                    .bind(hash_token(&key).as_slice())
                    .bind(&self.id)
                    .execute(&self.s.env.state.pool)
                    .await
                    .unwrap();
                self.recover(&json!(key)).await
            }
            "reset link" => {
                let key = self.reset().await;
                self.recover(&key).await
            }
            "reset link with the provider" => {
                let mut mia = self.s.browser();
                let reset = json!({ "reset": self.reset().await });
                let place = self.s.round(&mut mia, reset, mia_with(json!(["bosses"])));
                assert_eq!(place.await, IN);
                return None;
            }
            _ => panic!("nothing does {what}"),
        })
    }

    /// Once more, after the first ended on the way.
    async fn refill(&mut self) {
        let pool = &self.s.env.state.pool;
        for sql in [
            "DELETE FROM sites",
            "DELETE FROM invites",
            "DELETE FROM preview_links",
        ] {
            sqlx::query(sql).execute(pool).await.unwrap();
        }
        let password = self.s.password.clone();
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(&self.id)
            .execute(pool)
            .await
            .unwrap();
        let hash = "INSERT OR REPLACE INTO passwords (user_id, password_hash, recovery_hash)
            SELECT ?, password_hash, zeroblob(32) FROM passwords LIMIT 1";
        sqlx::query(hash)
            .bind(&self.id)
            .execute(pool)
            .await
            .unwrap();
        for browser in [&mut self.mia, &mut self.other] {
            assert_eq!(browser.sign_in(MIA, &password).await.status, StatusCode::OK);
        }
        self.fill().await;
        assert_eq!(self.left().await, left(BEFORE));
    }
}

fn now() -> i64 {
    gesso_db::now_ms()
}

fn left([sessions, apps, links, invites, others]: [usize; 5]) -> Left {
    Left {
        sessions: sessions as i64,
        apps: apps as i64,
        links,
        invites: invites as i64,
        invites_of_others: others as i64,
    }
}

#[tokio::test]
async fn what_ends_and_what_stays() {
    for (what, expected) in ENDS {
        let mut world = World::new().await;
        assert_eq!(world.left().await, left(BEFORE), "{what}");
        let (action, end) = match what.strip_suffix(" and apps") {
            Some(action) => (action, true),
            None => (*what, false),
        };
        if let Some(reply) = world.act(action, end).await {
            assert!(reply.status.is_success(), "{what}: {:?}", reply.body);
        }
        assert_eq!(world.left().await, left(*expected), "{what}");
        // The one who did not do it keeps what is theirs.
        assert!(world.s.owner.is_in().await, "{what}");
    }
}

/// The tables with something in them that lets somebody in or shows a draft.
/// A new one has to be looked at here, and in the list above.
#[tokio::test]
async fn nothing_that_belongs_to_a_person_is_missing_from_the_list() {
    let env = env().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT m.name FROM sqlite_schema m, pragma_table_info(m.name) c
         WHERE m.type = 'table' AND (c.name LIKE '%token%hash' OR c.name = 'code_hash')
         ORDER BY m.name",
    )
    .fetch_all(&env.state.pool)
    .await
    .unwrap();
    let known = [
        "ai_codes",
        "ai_connections",
        "invites",
        // Ends with a new password, and when it is used.
        "password_resets",
        "preview_links",
        "sessions",
        // Only beside a password. They go with two-step sign-in.
        "two_factor_codes",
    ];
    assert_eq!(tables, known);
}
