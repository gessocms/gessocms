//! A link to a new password by mail.

use super::browser::{member, Browser};
use super::*;
use crate::testkit::{letter_box, mail_to};
use tokio::sync::mpsc::UnboundedReceiver;

const OWNER: &str = "owner@example.test";
const ASK: &str = "/api/auth/password/forgot";

struct Post {
    env: Env,
    letters: UnboundedReceiver<String>,
}

impl Post {
    /// A server with mail of its own, one site and an owner.
    async fn new() -> (Self, Browser, String) {
        let (port, letters) = letter_box().await;
        let mut config = test_config();
        config.host = mail_to(port);
        let env = env_with(config.clone()).await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s','S','s.test',1)")
            .execute(&env.state.pool)
            .await
            .unwrap();
        crate::mail::note_server(&config, &env.state.pool)
            .await
            .unwrap();
        let password = test_secret();
        let mut owner = Browser::new(&env, "10.0.0.1");
        owner.set_up(OWNER, &password).await;
        (Self { env, letters }, owner, password)
    }

    /// Ask for a link, and wait until the server has looked for the account.
    async fn ask(&self, ip: &str, email: &str) -> Reply {
        let mut stranger = Browser::new(&self.env, ip);
        let answer = stranger.post(ASK, json!({ "email": email })).await;
        let places = &self.env.state.auth.forgotten;
        while places.available_permits() < 16 {
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        answer
    }

    /// The mails that go out now.
    async fn sent(&mut self) -> Vec<String> {
        let later = gesso_db::now_ms() + 1;
        crate::mail::send_due(&self.env.state, later).await.unwrap();
        std::iter::from_fn(|| self.letters.try_recv().ok()).collect()
    }

    async fn run(&self, sql: &'static str) {
        sqlx::query(sql)
            .execute(&self.env.state.pool)
            .await
            .unwrap();
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.env.state.pool)
            .await
            .unwrap()
    }

    async fn use_link(&self, key: &str, password: &str) -> Reply {
        let body = json!({ "key": key, "password": password });
        Browser::new(&self.env, "10.0.0.7")
            .post("/api/auth/password/recover", body)
            .await
    }
}

/// The key of the link in a mail, which starts with where this server is.
fn key(letter: &str) -> String {
    let link = format!("{ORIGIN}/editor/?reset#");
    let (_, rest) = letter.split_once(&link).expect(letter);
    rest.split_whitespace().next().unwrap().to_owned()
}

#[tokio::test]
async fn a_link_comes_by_mail_and_the_old_password_works_until_it_is_used() {
    let (mut post, mut owner, old) = Post::new().await;
    assert_eq!(
        post.ask("10.0.0.2", " Owner@Example.test ").await.status,
        202
    );
    let letters = post.sent().await;
    let [letter] = letters.as_slice() else {
        panic!("{letters:?}")
    };
    assert!(letter.contains("To: owner@example.test") && letter.contains("From: post@host.test"));
    let link = key(letter);
    let stored = "SELECT count(*) FROM reset_mails WHERE length(token_hash) = 32";
    assert_eq!(post.count(stored).await, 1, "only its hash is kept");

    let mut other = Browser::new(&post.env, "10.0.0.3");
    assert_eq!(other.sign_in(OWNER, &old).await.status, 200);
    assert!(owner.is_in().await, "asking ends nothing");
    // The new browser is told of by mail, and that is all.
    assert!(!post.sent().await.iter().any(|m| m.contains("?reset#")));

    let new = test_secret();
    let done = post.use_link(&link, &new).await;
    assert_eq!(done.status, 200, "{:?}", done.body);
    assert_eq!(done.body["signInAs"], OWNER);
    assert!(!owner.is_in().await && !other.is_in().await);
    assert_eq!(other.sign_in(OWNER, &old).await.status, 401);
    assert_eq!(other.sign_in(OWNER, &new).await.status, 200);
    assert_eq!(
        post.use_link(&link, &test_secret()).await.status,
        401,
        "once"
    );
    let told = post.sent().await;
    assert!(told
        .iter()
        .any(|m| m.contains("new password, chosen from 10.0.0.7")));
}

#[tokio::test]
async fn nobody_learns_which_addresses_have_an_account() {
    let (mut post, _owner, _) = Post::new().await;
    let look = |reply: &Reply| (reply.status, reply.body.clone(), reply.headers.clone());
    let known = post.ask("10.0.0.2", OWNER).await;
    let unknown = post.ask("10.0.0.3", "nobody@example.test").await;
    assert_eq!(look(&known), look(&unknown));
    // Not from the limit of an account, which nobody hears about ...
    for _ in 0..3 {
        let again = post.ask("10.0.0.4", OWNER).await;
        assert_eq!(look(&again), look(&unknown));
    }
    // ... nor from the one of a stranger, which counts every address.
    for email in [OWNER, "nobody@example.test"] {
        let ip = if email == OWNER {
            "10.0.0.5"
        } else {
            "10.0.0.6"
        };
        let mut answers = Vec::new();
        for _ in 0..7 {
            answers.push(post.ask(ip, email).await.status.as_u16());
        }
        assert_eq!(answers, [202, 202, 202, 202, 202, 202, 429], "{email}");
    }
    assert_eq!(post.sent().await.len(), 1, "one at a time");
    let asked = "SELECT count(*) FROM audit_log WHERE event = 'reset_mail_asked'";
    assert_eq!(post.count(asked).await, 1);
}

#[tokio::test]
async fn whoever_asks_for_somebody_else_ends_none_of_their_links() {
    let (mut post, _owner, _) = Post::new().await;
    let mut links = Vec::new();
    for _ in 0..7 {
        post.ask("10.0.0.2", OWNER).await;
        links.extend(post.sent().await.iter().map(|m| key(m)));
        post.run("UPDATE reset_mails SET created_at = created_at - 61000")
            .await;
    }
    assert_eq!(links.len(), 5, "no more than so many in an hour");
    let first = post.use_link(&links[0], &test_secret()).await;
    assert_eq!(first.status, 200, "{:?}", first.body);
    let last = post.use_link(&links[4], &test_secret()).await;
    assert_eq!(last.status, 401, "they end together");
}

#[tokio::test]
async fn a_link_ends_with_the_address_the_password_and_the_hour() {
    let (mut post, _owner, _) = Post::new().await;
    for end in [
        "UPDATE users SET email = 'moved@example.test'",
        "UPDATE passwords SET password_hash = password_hash || ''",
        "UPDATE reset_mails SET expires_at = 1",
    ] {
        post.run("UPDATE users SET email = 'owner@example.test'")
            .await;
        post.run("DELETE FROM reset_mails").await;
        post.ask("10.0.0.2", OWNER).await;
        let link = key(&post.sent().await[0]);
        post.run(end).await;
        assert_eq!(post.use_link(&link, &test_secret()).await.status, 401);
    }
}

#[tokio::test]
async fn two_step_sign_in_stays_and_the_provider_is_named_where_it_is_needed() {
    let (mut post, mut owner, _) = Post::new().await;
    let (_, bea) = member(&post.env, &mut owner, "editor", "Bea", &test_secret()).await;
    sqlx::query(
        "INSERT INTO two_factor (user_id, nonce, ciphertext, enabled_at, created_at)
         VALUES (?, zeroblob(12), zeroblob(40), 1, 1)",
    )
    .bind(&bea)
    .execute(&post.env.state.pool)
    .await
    .unwrap();
    post.ask("10.0.0.2", "bea@example.test").await;
    let letter = post.sent().await.remove(0);
    assert!(letter.contains("a code from your app"));
    let new = test_secret();
    assert_eq!(post.use_link(&key(&letter), &new).await.status, 200);
    let mut browser = Browser::new(&post.env, "10.0.0.8");
    let half = browser.sign_in("bea@example.test", &new).await;
    assert_eq!(half.body["twoFactorRequired"], true);
    assert!(!browser.is_in().await);

    // With a required provider a password opens nothing, except for who may.
    post.run(
        "INSERT INTO sso (id, label, issuer, client_id, metadata, checked_at, rules, required, updated_at)
         VALUES ('main', 'Test ID', 'https://id.test', 'gesso', '{}', 1, '{}', 1, 1)",
    )
    .await;
    sqlx::query("INSERT INTO sso_exempt (user_id) SELECT id FROM users WHERE role = 'owner'")
        .execute(&post.env.state.pool)
        .await
        .unwrap();
    post.sent().await;
    post.ask("10.0.0.2", "bea@example.test").await;
    let letter = post.sent().await.remove(0);
    assert!(letter.contains("identity provider") && !letter.contains("?reset#"));
    post.ask("10.0.0.2", OWNER).await;
    let link = key(&post.sent().await[0]);
    assert_eq!(post.use_link(&link, &test_secret()).await.status, 200);
}

#[tokio::test]
async fn owners_can_switch_it_off_and_nothing_offers_it_without_mail() {
    let (mut post, mut owner, _) = Post::new().await;
    let mut stranger = Browser::new(&post.env, "10.0.0.2");
    let offered =
        async |who: &mut Browser| who.get("/api/auth/status").await.body["resetByMail"].clone();
    assert_eq!(offered(&mut stranger).await, true);
    post.ask("10.0.0.3", OWNER).await;
    let link = key(&post.sent().await[0]);
    let off = json!({ "allowed": false });
    let refused = stranger
        .put("/api/auth/password/by-mail", off.clone())
        .await;
    assert_eq!(refused.status, 401);
    let done = owner.put("/api/auth/password/by-mail", off).await;
    assert_eq!(done.body, json!({ "allowed": false, "works": false }));
    assert_eq!(offered(&mut stranger).await, Value::Null);
    assert_eq!(post.ask("10.0.0.3", OWNER).await.status, 409);
    assert_eq!(post.use_link(&link, &test_secret()).await.status, 401);

    owner
        .put("/api/auth/password/by-mail", json!({ "allowed": true }))
        .await;
    assert_eq!(offered(&mut stranger).await, true);
    post.run("DELETE FROM meta WHERE key = 'server_mail'").await;
    assert_eq!(offered(&mut stranger).await, Value::Null);
    assert_eq!(post.ask("10.0.0.3", OWNER).await.status, 409);
}

#[tokio::test]
async fn an_account_with_only_a_passkey_gets_no_way_past_it() {
    let (mut post, _owner, _) = Post::new().await;
    post.run(
        "INSERT INTO passkeys (credential_id, user_id, public_key, sign_count, created_at)
         SELECT 'c1', id, x'02', 0, 1 FROM users",
    )
    .await;
    // With a password beside it the link changes nothing about the passkey.
    post.ask("10.0.0.2", OWNER).await;
    let link = key(&post.sent().await[0]);
    post.run("DELETE FROM reset_mails").await;
    post.run("DELETE FROM passwords").await;
    let known = post.ask("10.0.0.3", OWNER).await;
    let unknown = post.ask("10.0.0.4", "nobody@example.test").await;
    assert_eq!((known.status, &known.body), (unknown.status, &unknown.body));
    let letter = post.sent().await.remove(0);
    assert!(
        letter.contains("passkey") && !letter.contains("?reset#"),
        "{letter}"
    );
    // Not a way to fill a mailbox either.
    post.ask("10.0.0.6", OWNER).await;
    assert_eq!(post.sent().await.len(), 0);
    // A link of before would not work either.
    let changed = sqlx::query("UPDATE reset_mails SET token_hash = ?")
        .bind(crate::auth::session::hash_token(&link))
        .execute(&post.env.state.pool)
        .await
        .unwrap();
    assert_eq!(changed.rows_affected(), 1);
    assert_eq!(post.use_link(&link, &test_secret()).await.status, 401);
    let set = "SELECT count(*) FROM passwords";
    assert_eq!(post.count(set).await, 0);

    // Whoever has neither can get in again.
    post.run("DELETE FROM passkeys").await;
    post.run("DELETE FROM reset_mails").await;
    post.run("DELETE FROM mail_outbox").await;
    post.ask("10.0.0.5", OWNER).await;
    let link = key(&post.sent().await[0]);
    assert_eq!(post.use_link(&link, &test_secret()).await.status, 200);
}
