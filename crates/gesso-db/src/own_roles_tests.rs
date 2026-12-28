//! What a role of the site's own allows, and who may give it.

use crate::own_roles::{self, Given, NewRole, Rights, Where, Within};
use crate::sessions::{self, Asked, SessionUser};
use crate::users::{self, Audit};
use crate::{test_pool, DbError};
use gesso_core::content::Target;
use gesso_core::reach::{Place, Reach};
use gesso_core::roles::{Access, Permission, Role};
use sqlx::SqlitePool;

fn folder(at: &str) -> Place {
    Place::Folder { at: at.into() }
}

fn role(name: &str, holds: &[Permission], reach: Where, places: Vec<Place>) -> NewRole {
    NewRole {
        name: name.into(),
        holds: holds.iter().copied().collect(),
        reach,
        places,
    }
}

async fn person(pool: &SqlitePool, id: &str, role: &str) {
    sqlx::query(
        "INSERT INTO users (id, name, role, may_design, created_at) VALUES (?1, ?1, ?2, 0, 0)",
    )
    .bind(id)
    .bind(role)
    .execute(pool)
    .await
    .unwrap();
}

async fn make(pool: &SqlitePool, new: NewRole) -> String {
    let made = own_roles::save(pool, Asked::Here, None, new, Audit::default()).await;
    made.unwrap().id
}

fn own(role_id: &str, places: Option<Vec<Place>>) -> Given {
    Given {
        role: Role::Custom,
        design: false,
        messages: false,
        role_id: Some(role_id.into()),
        places,
    }
}

async fn give(pool: &SqlitePool, who: &str, to: Given) -> Result<(), DbError> {
    users::set_role(
        pool,
        Asked::Here,
        who,
        to,
        Default::default(),
        Audit::default(),
    )
    .await
}

/// A session of this person, as the server has it.
async fn session(pool: &SqlitePool, who: &str) -> SessionUser {
    let token = [who.as_bytes()[0]; 32];
    let now = crate::now_ms();
    sessions::create(pool, &token, who, now, now + 60_000)
        .await
        .unwrap();
    sessions::lookup(pool, &token, now).await.unwrap().unwrap()
}

async fn rights(pool: &SqlitePool, who: &str) -> Rights {
    let mut conn = pool.acquire().await.unwrap();
    own_roles::rights_in(&mut conn, who).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_role_says_what_and_where() {
    let pool = test_pool().await;
    person(&pool, "ann", "owner").await;
    person(&pool, "bo", "viewer").await;
    let holds = [Permission::Edit, Permission::Publish];
    let manager = make(
        &pool,
        role(" Branch  manager ", &holds, Where::Person, vec![]),
    )
    .await;

    let none = give(&pool, "bo", own(&manager, None)).await;
    assert!(matches!(
        none,
        Err(DbError::Refused {
            field: "places",
            ..
        })
    ));
    let austin = vec![folder("/branches/austin/")];
    give(&pool, "bo", own(&manager, Some(austin)))
        .await
        .unwrap();

    let is = rights(&pool, "bo").await;
    assert_eq!(is.own.as_ref().unwrap().name, "Branch manager");
    assert_eq!(is.reach(), Reach::only(vec![folder("branches/austin")]));
    assert!(is.can(Permission::Publish) && !is.can(Permission::Delete));
    let me = session(&pool, "bo").await;
    assert_eq!(me.rights(), is);

    // What the role says counts at once, also in a request on its way.
    let less = role("Branch manager", &holds[..1], Where::Person, vec![]);
    let by = Audit::default();
    own_roles::save(&pool, Asked::Here, Some(&manager), less, by)
        .await
        .unwrap();
    assert!(!rights(&pool, "bo").await.can(Permission::Publish));
    let late = Asked::By(&me).begin(&pool).await;
    assert!(matches!(late, Err(DbError::SessionChanged)));

    let still = own_roles::remove(&pool, Asked::Here, &manager, by).await;
    assert!(matches!(still, Err(DbError::Refused { field: "role", .. })));
    give(&pool, "bo", Given::plain(Access::of(Role::Viewer, false)))
        .await
        .unwrap();
    own_roles::remove(&pool, Asked::Here, &manager, by)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_role_that_makes_no_sense_is_refused() {
    use Permission::*;
    let pool = test_pool().await;
    let place = vec![folder("a")];
    for (new, field) in [
        (role(" ", &[Edit], Where::Everywhere, vec![]), "name"),
        (role("Owner", &[Edit], Where::Everywhere, vec![]), "name"),
        (role("A", &[Publish], Where::Everywhere, vec![]), "holds"),
        (
            role("A", &[ManageTeam], Where::Places, place.clone()),
            "holds",
        ),
        (role("A", &[Messages], Where::Person, vec![]), "holds"),
        (role("A", &[Edit], Where::Places, vec![]), "places"),
        (
            role("A", &[Edit], Where::Places, vec![folder("a//b")]),
            "places",
        ),
        (
            role(
                "A",
                &[Edit],
                Where::Places,
                vec![Place::Page { id: "no".into() }],
            ),
            "places",
        ),
    ] {
        let told = format!("{new:?}");
        match own_roles::save(&pool, Asked::Here, None, new, Audit::default()).await {
            Err(DbError::Refused { field: is, .. }) => assert_eq!(is, field, "{told}"),
            other => panic!("{told}: {other:?}"),
        }
    }
    make(&pool, role("Desk", &[Edit], Where::Places, place.clone())).await;
    let twin = role("desk", &[Edit], Where::Places, place);
    let twin = own_roles::save(&pool, Asked::Here, None, twin, Audit::default()).await;
    assert!(matches!(twin, Err(DbError::Refused { field: "name", .. })));
}

/// Every pair of somebody who may manage the team and what they try to give.
#[tokio::test]
async fn nobody_gives_or_takes_more_than_they_have() {
    use Permission::*;
    let pool = test_pool().await;
    person(&pool, "ann", "owner").await;
    person(&pool, "lead", "viewer").await;
    let lead = make(
        &pool,
        role(
            "Lead",
            &[Edit, Comment, ManageTeam],
            Where::Everywhere,
            vec![],
        ),
    );
    let lead = lead.await;
    give(&pool, "lead", own(&lead, None)).await.unwrap();
    let writer = make(&pool, role("Writer", &[Edit], Where::Person, vec![])).await;
    let press = make(
        &pool,
        role("Press", &[Edit, Publish], Where::Person, vec![]),
    )
    .await;
    let at = || Some(vec![folder("news")]);
    let built_in = |role| Given::plain(Access::of(role, false));

    let me = session(&pool, "lead").await;
    let mut n = 0;
    for (given, allowed) in [
        (built_in(Role::Viewer), true),
        (built_in(Role::Contributor), true),
        (built_in(Role::Reviewer), false),
        (built_in(Role::Editor), false),
        (built_in(Role::Owner), false),
        (own(&writer, at()), true),
        (own(&lead, None), true),
        (own(&press, at()), false),
    ] {
        n += 1;
        let told = format!("{given:?}");
        let by = Audit::default();
        // To give it.
        person(&pool, &format!("to{n}"), "viewer").await;
        let new = format!("to{n}");
        let to = users::set_role(
            &pool,
            Asked::By(&me),
            &new,
            given.clone(),
            Default::default(),
            by,
        )
        .await;
        // To invite with it.
        let invite = [n; 32];
        let invited = users::create_invite(
            &pool,
            Asked::By(&me),
            &invite,
            given.clone(),
            None,
            "lead",
            1,
            9,
            None,
        );
        let invited = invited.await;
        // To take it away, remove who has it, or open their account.
        person(&pool, &format!("of{n}"), "viewer").await;
        let who = format!("of{n}");
        give(&pool, &who, given).await.unwrap();
        let key = [100 + n; 32];
        let by_me = Asked::By(&me);
        let reset = crate::passwords::create_reset(&pool, by_me, &who, &key, false, 1, 9).await;
        let viewer = built_in(Role::Viewer);
        let taken =
            users::set_role(&pool, Asked::By(&me), &who, viewer, Default::default(), by).await;
        // Taken away or not, the account is what it was for the last step.
        let removed = if allowed {
            users::remove(&pool, Asked::By(&me), &who, by).await
        } else {
            let removed = users::remove(&pool, Asked::By(&me), &who, by).await;
            assert!(users::get(&pool, &who).await.unwrap().is_some(), "{told}");
            removed
        };
        for (what, result) in [
            ("give", to),
            ("invite", invited),
            ("reset", reset),
            ("take", taken),
            ("remove", removed),
        ] {
            match (allowed, result) {
                (true, Ok(())) | (false, Err(DbError::MoreThanOwn)) => {}
                (_, other) => panic!("{what} {told}: {other:?}"),
            }
        }
    }
}

#[tokio::test]
async fn an_owner_always_remains() {
    let pool = test_pool().await;
    person(&pool, "ann", "owner").await;
    let all = make(
        &pool,
        role("All", &Permission::ALL, Where::Everywhere, vec![]),
    )
    .await;
    // Somebody with every permission is still no owner.
    let last = give(&pool, "ann", own(&all, None)).await;
    assert!(matches!(last, Err(DbError::LastOwner)));
    person(&pool, "bo", "owner").await;
    give(&pool, "ann", own(&all, None)).await.unwrap();
    let ann = session(&pool, "ann").await;
    let by = Audit::default();
    let gone = users::remove(&pool, Asked::By(&ann), "bo", by).await;
    assert!(matches!(gone, Err(DbError::MoreThanOwn)));
    let last = users::remove(&pool, Asked::Here, "bo", by).await;
    assert!(matches!(last, Err(DbError::LastOwner)));
}

/// The conditions for lists and the question about one thing say the same.
#[tokio::test]
async fn lists_and_single_questions_agree() {
    let pool = test_pool().await;
    let run = |sql: &'static str| sqlx::query(sql).execute(&pool);
    run("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)")
        .await
        .unwrap();
    for (id, kind, slug) in [
        ("home", "page", ""),
        ("a", "page", "a"),
        ("ab", "page", "a/b"),
        ("a-b", "page", "a-b"),
        ("up", "page", "A/b"),
        ("odd", "page", "a_/b"),
        ("frame", "part", "a/frame"),
    ] {
        sqlx::query(
            "INSERT INTO pages (id, site_id, title, slug, page_kind, tree_json, updated_at)
             VALUES (?1, (SELECT id FROM sites LIMIT 1), ?1, ?2, ?3, '{}', 0)",
        )
        .bind(id)
        .bind(slug)
        .bind(kind)
        .execute(&pool)
        .await
        .unwrap();
    }
    for collection in ["c1", "c2"] {
        sqlx::query(
            "INSERT INTO collections (id, site_id, name, slug)
             VALUES (?1, (SELECT id FROM sites LIMIT 1), ?1, ?1)",
        )
        .bind(collection)
        .execute(&pool)
        .await
        .unwrap();
        for n in 1..=2 {
            sqlx::query(
                "INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at)
                 VALUES (?1, ?2, ?1, '{}', 0, 0)",
            )
            .bind(format!("{collection}i{n}"))
            .bind(collection)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    let item = |collection: &str, id: &str| Place::Item {
        collection: collection.into(),
        id: id.into(),
    };
    let reaches = [
        Reach::Everywhere,
        Reach::only(vec![]),
        Reach::only(vec![folder("")]),
        Reach::only(vec![folder("a")]),
        Reach::only(vec![folder("a_")]),
        Reach::only(vec![folder("a/b"), Place::Page { id: "home".into() }]),
        Reach::only(vec![Place::Page { id: "frame".into() }]),
        Reach::only(vec![
            Place::Collection { id: "c1".into() },
            item("c2", "c2i2"),
        ]),
        Reach::only(vec![
            folder("it's"),
            Place::Page {
                id: "x' OR 1 --".into(),
            },
        ]),
    ];
    let mut conn = pool.acquire().await.unwrap();
    for reach in reaches {
        let pages = format!("SELECT id, ({}) FROM pages p", reach.pages("p"));
        let items = format!("SELECT id, ({}) FROM items i", reach.items("i"));
        let both = format!(
            "SELECT id, ({}) FROM (SELECT id FROM pages UNION SELECT id FROM items) b",
            reach.targets("b.id")
        );
        for (sql, kinds) in [(pages, "p"), (items, "i"), (both, "pi")] {
            let rows: Vec<(String, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                .fetch_all(&mut *conn)
                .await
                .unwrap();
            assert!(rows.len() >= 4);
            for (id, listed) in rows {
                let mut single = false;
                if kinds.contains('p') {
                    single |= own_roles::has_in(&mut conn, &reach, &Target::page(&id))
                        .await
                        .unwrap();
                }
                if kinds.contains('i') {
                    single |= own_roles::has_in(&mut conn, &reach, &Target::item(&id))
                        .await
                        .unwrap();
                }
                assert_eq!(listed, single, "{reach:?} {id}: {sql}");
            }
        }
    }
}
