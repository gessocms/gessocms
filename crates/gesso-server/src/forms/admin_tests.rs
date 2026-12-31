//! Who may see, change, export and delete forms, and what is recorded.

use super::*;
use crate::testkit::{App, Person};
use std::collections::BTreeSet;
use std::time::Duration;

const PASSWORD: &str = "S3cr3t-SMTP-Passw0rd";

async fn form(owner: &Person) -> String {
    let made = owner
        .post(
            "/sites/s/forms",
            json!({
                "title": "Contact",
                "fields": [{"label": "Email", "kind": "text", "required": false}],
                "settings": {
                    "notifyEmail": "owner@studio.test", "smtpHost": "mail.studio.test",
                    "smtpPort": 587, "smtpUsername": "studio", "smtpPassword": PASSWORD,
                },
            }),
        )
        .await
        .expect(201);
    made.json()["id"].as_str().unwrap().to_owned()
}

async fn respond(app: &App, form: &str, answer: &str, at: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO form_submissions (form_id, answers, created_at) VALUES (?, ?, ?)
         RETURNING id",
    )
    .bind(form)
    .bind(json!([answer]).to_string())
    .bind(at)
    .fetch_one(&app.pool)
    .await
    .unwrap()
}

async fn stored(app: &App, form: &str) -> String {
    sqlx::query_scalar("SELECT settings FROM forms WHERE id = ?")
        .bind(form)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

async fn answers(app: &App) -> Vec<String> {
    sqlx::query_scalar("SELECT answers FROM form_submissions ORDER BY id")
        .fetch_all(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn only_owners_see_or_change_where_responses_are_sent() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let form = form(&owner).await;
    let path = format!("/sites/s/forms/{form}");
    let before = stored(&app, &form).await;

    for role in ["editor", "contributor", "reviewer", "viewer"] {
        let person = app.person(role, role).await;
        for settings in [
            json!({"notifyEmail": "thief@attacker.test", "smtpHost": "mx.attacker.test"}),
            json!({"allowedOrigins": ["https://attacker.test"]}),
            json!({"turnstileSiteKey": ""}),
            json!({"maxSubmissions": 1}),
        ] {
            person
                .patch(&path, json!({"settings": settings}))
                .await
                .expect(403);
        }
        person
            .post(
                "/sites/s/forms",
                json!({"title": "Mine", "settings": {"notifyEmail": "thief@attacker.test"},
                       "fields": [{"label": "A", "kind": "text", "required": false}]}),
            )
            .await
            .expect(403);
        let listed = person.get("/sites/s/forms").await.expect(200);
        assert_eq!(listed.json()["forms"][0]["settings"], Value::Null);
        for private in ["owner@studio.test", "mail.studio.test", "\"studio\""] {
            assert!(!listed.text.contains(private), "{role} can read {private}");
        }
    }
    assert_eq!(stored(&app, &form).await, before);
    let listed = owner.get("/sites/s/forms").await;
    let settings = &listed.json()["forms"][0]["settings"];
    assert_eq!(settings["smtpConfigured"], true);
    assert!(!listed.text.contains(PASSWORD));
}

#[tokio::test]
async fn editors_still_create_and_close_forms_but_contributors_cannot() {
    let app = App::new().await;
    let new = json!({
        "title": "Survey", "fields": [{"label": "A", "kind": "text", "required": false}],
    });
    let editor = app.person("eddie", "editor").await;
    let made = editor.post("/sites/s/forms", new.clone()).await.expect(201);
    let path = format!("/sites/s/forms/{}", made.json()["id"].as_str().unwrap());
    editor
        .patch(&path, json!({"active": false}))
        .await
        .expect(204);
    let contributor = app.person("cora", "contributor").await;
    contributor.post("/sites/s/forms", new).await.expect(403);
    contributor
        .patch(&path, json!({"active": true}))
        .await
        .expect(403);
    assert_eq!(app.events("form.%").await, ["form.create", "form.close"]);
}

#[tokio::test]
async fn a_change_of_mail_server_drops_the_password_and_is_recorded_without_values() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let form = form(&owner).await;
    let path = format!("/sites/s/forms/{form}");
    assert!(!stored(&app, &form).await.contains(PASSWORD));

    let change = json!({"settings": {"smtpHost": "mx.elsewhere.test"}});
    owner.patch(&path, change.clone()).await.expect(204);
    let settings: Settings = decode(&stored(&app, &form).await).unwrap();
    assert_eq!(settings.smtp_host, "mx.elsewhere.test");
    assert_eq!(settings.smtp_password, "");
    assert_eq!(
        app.audit("form.settings").await,
        [(
            "form.settings".into(),
            Some("olive".into()),
            Some("smtpHost, smtpPassword".into())
        )]
    );
    // Saving the same values again is not a change.
    owner.patch(&path, change).await.expect(204);
    assert_eq!(app.events("form.settings").await.len(), 1);
}

#[tokio::test]
async fn plain_text_secrets_from_an_older_version_are_sealed_at_start() {
    let app = App::new().await;
    let old = json!({
        "smtpHost": "mail.studio.test", "smtpPassword": PASSWORD,
        "resendApiKey": "re_live_key", "turnstileSiteKey": "k", "turnstileSecret": "0x-secret",
        "notifyEmail": "owner@studio.test",
    });
    sqlx::query(
        "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
         VALUES ('f', (SELECT id FROM sites), 'T', '[]', ?, 0)",
    )
    .bind(old.to_string())
    .execute(&app.pool)
    .await
    .unwrap();
    let keys = crate::secretbox::load(&app.state.config).unwrap();
    crate::secretbox::migrate(&app.pool, &keys).await.unwrap();

    let after = stored(&app, "f").await;
    for plain in [PASSWORD, "re_live_key", "0x-secret"] {
        assert!(!after.contains(plain), "{plain} is stored in clear");
    }
    let settings: Settings = decode(&after).unwrap();
    assert_eq!(settings.notify_email, "owner@studio.test");
    let secrets = Secrets::form(app.state.secret.as_ref(), "f");
    let open = |field, value: &str| secrets.open(field, value).unwrap();
    assert_eq!(open("smtpPassword", &settings.smtp_password), PASSWORD);
    assert_eq!(
        open("turnstileSecret", &settings.turnstile_secret),
        "0x-secret"
    );
    crate::secretbox::migrate(&app.pool, &keys).await.unwrap();
    assert_eq!(stored(&app, "f").await, after, "a second start is a no-op");
}

#[tokio::test]
async fn owners_delete_one_several_or_all_responses_and_the_form() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let editor = app.person("eddie", "editor").await;
    let form = form(&owner).await;
    let path = format!("/sites/s/forms/{form}");
    let mut ids = Vec::new();
    for n in 1..=5 {
        ids.push(respond(&app, &form, &format!("a{n}"), n).await);
    }
    let one = format!("{path}/submissions/{}", ids[0]);
    let bulk = format!("{path}/submissions/delete");
    editor.delete(&one).await.expect(403);
    editor.post(&bulk, json!({"all": true})).await.expect(403);
    editor.delete(&path).await.expect(403);
    assert_eq!(answers(&app).await.len(), 5);

    owner.delete(&one).await.expect(204);
    owner.delete(&one).await.expect(404);
    let several = json!({"ids": [ids[1], ids[3]]});
    let several = owner.post(&bulk, several).await.expect(200);
    assert_eq!(several.json(), json!({"deleted": 2}));
    assert_eq!(answers(&app).await, [r#"["a3"]"#, r#"["a5"]"#]);
    for unclear in [json!({}), json!({"all": true, "ids": [ids[2]]})] {
        owner.post(&bulk, unclear).await.expect(400);
    }
    let elsewhere = format!("/sites/other/forms/{form}/submissions/delete");
    owner
        .post(&elsewhere, json!({"all": true}))
        .await
        .expect(404);
    let all = owner.post(&bulk, json!({"all": true})).await.expect(200);
    assert_eq!(all.json(), json!({"deleted": 2}));

    respond(&app, &form, "last", 9).await;
    owner.delete(&path).await.expect(204);
    assert!(answers(&app).await.is_empty());
    let details: Vec<_> = app
        .audit("form.%delete")
        .await
        .into_iter()
        .map(|row| row.2.unwrap())
        .collect();
    assert_eq!(
        details,
        [
            format!("response {}", ids[0]),
            "2 responses".into(),
            "all 2 responses".into(),
            "1 responses".into(),
        ]
    );
    let label: Option<String> =
        sqlx::query_scalar("SELECT label FROM audit_log WHERE event = 'form.delete'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(label.as_deref(), Some("Contact"));
}

#[tokio::test]
async fn responses_expire_only_on_forms_with_a_retention_period() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let short = form(&owner).await;
    let kept = form(&owner).await;
    let now = 100 * DAY_MS;
    for id in [&short, &kept] {
        respond(&app, id, "old", now - 31 * DAY_MS).await;
        respond(&app, id, "new", now - 29 * DAY_MS).await;
    }
    sweep(&app.state, now).await.unwrap();
    assert_eq!(answers(&app).await.len(), 4);

    owner
        .patch(
            &format!("/sites/s/forms/{short}"),
            json!({"settings": {"retentionDays": 30}}),
        )
        .await
        .expect(204);
    sweep(&app.state, now).await.unwrap();
    sweep(&app.state, now).await.unwrap();
    assert_eq!(
        answers(&app).await,
        [r#"["new"]"#, r#"["old"]"#, r#"["new"]"#]
    );
    assert_eq!(
        app.audit("form.submissions.expire").await,
        [(
            "form.submissions.expire".into(),
            None,
            Some("1 responses older than 30 days".into())
        )]
    );
}

/// With a script, say. Nothing in this process hears of that.
#[tokio::test]
async fn a_period_that_another_process_sets_is_noticed() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let form = form(&owner).await;
    respond(&app, &form, "old", gesso_db::now_ms() - 2 * DAY_MS).await;
    let alarm = Alarm::new(&app.pool, &["forms"]).looking_every(Duration::from_millis(100));
    let state = app.state.clone();
    let worker = tokio::spawn(async move { keep_to_retention(&state, &alarm).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(answers(&app).await.len(), 1);

    // Without a turn, which is what tells the others.
    sqlx::query("UPDATE forms SET settings = json_set(settings, '$.retentionDays', 1)")
        .execute(&app.pool)
        .await
        .unwrap();
    let gone = async {
        while !answers(&app).await.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let gone = tokio::time::timeout(Duration::from_secs(10), gone).await;
    worker.abort();
    assert!(gone.is_ok(), "the answer is still there");
}

#[tokio::test]
async fn exports_are_recorded() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let form = form(&owner).await;
    respond(&app, &form, "a", 1).await;
    let csv = owner
        .get(&format!("/forms/{form}/submissions.csv"))
        .await
        .expect(200);
    assert!(csv.text.contains("Email"));
    assert_eq!(app.events("form.export").await.len(), 1);
}

#[tokio::test]
async fn a_refused_setting_or_field_is_named() {
    let app = App::new().await;
    let owner = app.person("olive", "owner").await;
    let path = format!("/sites/s/forms/{}", form(&owner).await);
    for (settings, field) in [
        (json!({"notifyEmail": "nobody"}), "notifyEmail"),
        (json!({"allowedOrigins": ["somewhere"]}), "allowedOrigins"),
        (json!({"turnstileSiteKey": "0x"}), "turnstileSecret"),
        (json!({"smtpHost": "https://mail.test"}), "smtpHost"),
        (json!({"smtpPassword": "x".repeat(257)}), "smtpPassword"),
    ] {
        let refused = owner.patch(&path, json!({"settings": settings})).await;
        assert_eq!(refused.expect(422).json()["field"], field);
    }
    let mail = json!({"enabled": true, "from": "nobody", "smtpHost": "mail.test"});
    let refused = owner.put("/sites/s/mail", mail).await.expect(422);
    assert_eq!(refused.json()["field"], "notifyFrom");

    let good = json!({"label": "Name", "kind": "text", "required": false});
    for (fields, field) in [
        (json!([]), "fields"),
        (
            json!([good, {"label": " ", "kind": "text", "required": false}]),
            "fields.1.label",
        ),
        (
            json!([{"label": "Size", "kind": "select", "required": false, "options": []}]),
            "fields.0.options",
        ),
    ] {
        let form = json!({"title": "Contact", "fields": fields});
        let refused = owner.post("/sites/s/forms", form).await.expect(422);
        assert_eq!(refused.json()["field"], field);
    }
}

#[tokio::test]
async fn a_notice_waits_for_a_lookup_and_is_not_lost() {
    use crate::ai::names::waits;
    let app = App::new().await;
    let settings = Settings {
        notify_email: "owner@studio.test".into(),
        smtp_host: "mail.notice.waits.test".into(),
        ..Settings::default()
    };
    waits::fill(Feature::FormMail, None, "notices", 4).await;
    notify(&app.state, "f", &settings, "Hi".into(), "Text".into());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(waits::most("notice"), 0);
    // The others let go after six seconds.
    for _ in 0..100 {
        if waits::most("notice") == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the mail server was never looked up");
}

/// An owner lets one editor read what visitors sent, and takes it back. The
/// switch for the design stays as it is.
#[tokio::test]
async fn an_owner_lets_an_editor_read_the_messages() {
    let app = App::new().await;
    let (owner, editor) = (
        app.person("olive", "owner").await,
        app.person("ed", "editor").await,
    );
    let other = app.person("eva", "editor").await;
    let form = form(&owner).await;
    respond(&app, &form, "Hello", 1).await;
    let person = format!("/api/auth/users/{}", editor.id);
    let give = |on: bool| json!({ "role": "editor", "messages": on });
    editor.get("/sites/s/messages").await.expect(403);
    editor.patch(&person, give(true)).await.expect(403);

    owner.patch(&person, give(true)).await.expect(200);
    let read = editor.get("/sites/s/messages").await.expect(200);
    assert!(read.text.contains("Hello"), "{}", read.text);
    other.get("/sites/s/messages").await.expect(403);
    // Where the messages go is still for owners only.
    let to = json!({ "settings": { "notifyEmail": "ed@studio.test" } });
    let path = format!("/sites/s/forms/{form}");
    editor.patch(&path, to).await.expect(403);
    let all = owner.get("/api/auth/users").await.expect(200).json();
    let of = |id: &str| {
        let all = all["users"].as_array().unwrap();
        all.iter().find(|one| one["id"] == id).unwrap().clone()
    };
    assert_eq!(of(&editor.id)["messages"], true);
    assert_eq!(of(&other.id)["messages"], false);
    let design = json!({ "role": "editor", "design": true });
    owner.patch(&person, design).await.expect(200);
    editor.get("/sites/s/messages").await.expect(200);

    owner.patch(&person, give(false)).await.expect(200);
    editor.get("/sites/s/messages").await.expect(403);
    let told = app.audit("role_changed").await;
    let told: Vec<_> = told
        .iter()
        .filter_map(|(_, _, detail)| detail.as_deref())
        .collect();
    assert!(
        told.iter()
            .any(|one| one.contains("may read form messages")),
        "{told:?}"
    );

    // An invitation carries it.
    let invite = json!({ "role": "editor", "messages": true });
    let made = owner.post("/api/auth/invites", invite).await.expect(200);
    let look = json!({ "token": made.json()["token"] });
    let look = owner.post("/api/auth/invite/look", look).await;
    assert_eq!(look.expect(200).json()["messages"], true);
}

/// Messages are read in any order, one by one or all up to one, by two people and
/// in two forms, with new ones in between: each person still has as new exactly
/// those that they have not read.
#[tokio::test]
async fn what_is_new_is_what_somebody_has_not_read() {
    let app = App::new().await;
    let people = [
        app.person("olive", "owner").await,
        app.person("otto", "owner").await,
    ];
    let forms = [form(&people[0]).await, form(&people[0]).await];
    let mut there: Vec<i64> = Vec::new();
    let mut new = [BTreeSet::new(), BTreeSet::new()];
    for step in 0..40_usize {
        if there.len() < 20 && step % 3 != 2 {
            let id = respond(&app, &forms[step * step % 7 % 2], "Hello", 1).await;
            there.push(id);
            new.iter_mut().for_each(|new| _ = new.insert(id));
        }
        let who = step / 2 % 2;
        let id = there[step * 7 % there.len()];
        let body = match step % 11 {
            10 => json!({ "upTo": id }),
            _ => json!({ "ids": [id] }),
        };
        new[who].retain(|one| *one != id && (step % 11 != 10 || *one > id));
        let read = people[who].post("/sites/s/messages/read", body).await;
        read.expect(204);
        // The other one is asked now and then: requests are counted.
        for (at, (person, new)) in people.iter().zip(&new).enumerate() {
            if at != who && step % 8 != 0 {
                continue;
            }
            let all = person.get("/sites/s/messages").await.expect(200).json();
            assert_eq!(all["unread"], new.len(), "step {step}");
            let shown = all["messages"].as_array().unwrap().iter();
            let shown: BTreeSet<i64> = shown
                .filter(|one| one["read"] == false)
                .map(|one| one["id"].as_i64().unwrap())
                .collect();
            assert_eq!(shown, *new, "step {step}");
        }
    }
    // Whatever the number says already is not written down as well.
    let twice: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages_read r JOIN messages_seen s USING (user_id)
         WHERE r.submission_id <= s.submission_id",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(twice, 0);
}
