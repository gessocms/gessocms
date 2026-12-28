//! No order of steps locks every owner out.
//!
//! Not a list of orders somebody thought of: from a site with two owners,
//! every step is taken from every state that can be reached, until there is
//! no new one. So this holds for sequences of any length. In each state an
//! owner signs in without the provider, through the same statements that the
//! sign-in page ends in.
//!
//! All of it takes minutes, so the everyday run stops after two steps, from
//! a new site and from one that requires the provider, and goes on at random. Run the whole with
//! `cargo test -p gesso-db --release any_order -- --ignored --nocapture`.

use super::sso::{self, By, ByGroup, Person, Purpose, Read, Saved, Session, Settings};
use crate::account::{self, NewKey};
use crate::connections::Apps;
use crate::own_roles::Given;
use crate::passwords::{self, NewSession};
use crate::sessions::Asked;
use crate::users::{self, Audit};
use crate::DbError;
use gesso_core::roles::{Access, Role};
use sqlx::SqlitePool;
use std::collections::{HashSet, VecDeque};

const NOW: i64 = 1_000_000;
const LATER: i64 = i64::MAX / 2;
const PEOPLE: [&str; 2] = ["ann", "bo"];
const ISSUER: &str = "https://id.test";

fn by(user: &str) -> By<'_> {
    By {
        user,
        asked: Asked::Here,
        ip: "::1",
        now: NOW,
    }
}

fn hash(text: &str) -> Vec<u8> {
    let mut out = vec![0; 32];
    out[..text.len()].copy_from_slice(text.as_bytes());
    out
}

async fn run(pool: &SqlitePool, sql: &'static str, user: &str) {
    sqlx::query(sql).bind(user).execute(pool).await.unwrap();
}

/// What decides who gets in. Everything else is the same in every state.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct State {
    /// Role, password, passkey, exempt, connected, by group.
    people: Vec<(String, String, bool, bool, bool, bool, bool)>,
    /// Issuer, proven, required.
    provider: Option<(String, bool, bool)>,
}

async fn read(pool: &SqlitePool) -> State {
    let people = sqlx::query_as(
        "SELECT id, role, EXISTS (SELECT 1 FROM passwords WHERE user_id = id),
             EXISTS (SELECT 1 FROM passkeys WHERE user_id = id),
             EXISTS (SELECT 1 FROM sso_exempt WHERE user_id = id),
             EXISTS (SELECT 1 FROM sso_identities WHERE user_id = users.id),
             EXISTS (SELECT 1 FROM sso_identities WHERE user_id = users.id AND by_group = 1)
         FROM users ORDER BY id",
    );
    let provider = sqlx::query_as("SELECT issuer, proven_at IS NOT NULL, required FROM sso");
    State {
        people: people.fetch_all(pool).await.unwrap(),
        provider: provider.fetch_optional(pool).await.unwrap(),
    }
}

async fn write(pool: &SqlitePool, state: &State) {
    let mut tx = crate::begin_immediate(pool).await.unwrap();
    sqlx::raw_sql(
        "DELETE FROM users; DELETE FROM sso; DELETE FROM audit_log; DELETE FROM password_resets;
         DELETE FROM removed_people;",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    for (id, role, password, passkey, exempt, connected, by_group) in &state.people {
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?1, ?1, ?2, 1)")
            .bind(id)
            .bind(role)
            .execute(&mut *tx)
            .await
            .unwrap();
        for (there, sql) in [
            (true, "INSERT INTO sessions (token_hash, user_id, created_at, expires_at, seen_at) VALUES (?2, ?1, 1, 4611686018427387903, 4611686018427387903)"),
            (*password, "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?1, ?1, ?2)"),
            (*passkey, "INSERT INTO passkeys (credential_id, user_id, public_key, sign_count, created_at) VALUES (?1, ?1, ?2, 0, 1)"),
            (*exempt, "INSERT INTO sso_exempt (user_id) VALUES (?1)"),
            (*connected, "INSERT INTO sso_identities (issuer, subject, user_id, created_at) VALUES ('https://id.test', ?1, ?1, 1)"),
            (*by_group, "UPDATE sso_identities SET by_group = 1 WHERE user_id = ?1"),
        ] {
            if there {
                let query = sqlx::query(sql).bind(id).bind(hash(id));
                query.execute(&mut *tx).await.unwrap();
            }
        }
    }
    if let Some((issuer, proven, required)) = &state.provider {
        sqlx::query(
            "INSERT INTO sso (id, label, issuer, client_id, metadata, checked_at, rules, proven_at,
                 required, updated_at) VALUES ('main', 'ID', ?, 'c', '{}', 1, '{}', ?, ?, 1)",
        )
        .bind(issuer)
        .bind(proven.then_some(1))
        .bind(required)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
}

/// What the groups of somebody say.
#[derive(Clone, Copy, Debug)]
enum Says {
    Unused,
    Nothing,
    Role(Role),
}

impl From<Says> for ByGroup {
    fn from(says: Says) -> Self {
        match says {
            Says::Unused => Self::Unused,
            Says::Nothing => Self::Nothing,
            Says::Role(role) => Self::Role(plain(role)),
        }
    }
}

fn plain(role: Role) -> Given {
    Given::plain(Access::of(role, false))
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Save(&'static str, bool),
    RemoveProvider,
    /// Bits: who of the two is named.
    Require(u8),
    StopRequiring,
    Role(&'static str, Role),
    RemoveUser(&'static str),
    SetPassword(&'static str),
    DropPassword(&'static str),
    AddPasskey(&'static str),
    DropPasskey(&'static str),
    Connect(&'static str),
    Disconnect(&'static str),
    /// Sign in with the provider, which says these groups.
    Enter(&'static str, Says),
    ResetLink(&'static str),
    /// A reset link used with the provider, which says these groups.
    ResetWithProvider(&'static str, Says),
    /// `gesso reset-owner`, and the link it prints.
    ResetOwner(&'static str),
}

fn steps() -> Vec<Step> {
    let mut all = vec![
        Step::Save(ISSUER, false),
        Step::Save(ISSUER, true),
        Step::Save("https://other.test", true),
        Step::RemoveProvider,
        Step::StopRequiring,
    ];
    all.extend((0..4).map(Step::Require));
    for who in PEOPLE {
        all.extend([
            Step::Role(who, Role::Owner),
            Step::Role(who, Role::Editor),
            Step::RemoveUser(who),
            Step::SetPassword(who),
            Step::DropPassword(who),
            Step::AddPasskey(who),
            Step::DropPasskey(who),
            Step::Connect(who),
            Step::Disconnect(who),
            Step::Enter(who, Says::Unused),
            Step::Enter(who, Says::Nothing),
            Step::Enter(who, Says::Role(Role::Editor)),
            Step::Enter(who, Says::Role(Role::Owner)),
            Step::ResetLink(who),
            Step::ResetWithProvider(who, Says::Unused),
            Step::ResetWithProvider(who, Says::Nothing),
            Step::ResetWithProvider(who, Says::Role(Role::Editor)),
            Step::ResetOwner(who),
        ]);
    }
    all
}

async fn come_in(pool: &SqlitePool, who: &str, purpose: Purpose, by_group: Says) -> bool {
    let person = Person {
        issuer: ISSUER,
        subject: who,
        email: None,
        shown: None,
        addresses: &[],
        name: who,
        by_group: by_group.into(),
        newcomer: None,
        match_email: false,
        would_match: false,
        unconfirmed: false,
        second_step: true,
    };
    let session = Session {
        token: &hash("in"),
        device: "",
        expires: LATER,
    };
    let provider = sso::get(pool).await.unwrap();
    let nothing = Read {
        revision: 0,
        client_id: "",
        rules: "",
    };
    let read = provider.as_ref().map_or(nothing, |p| p.read());
    sso::enter(pool, &purpose, read, &person, &session, "::1", NOW)
        .await
        .unwrap()
        .is_ok()
}

/// Take a step as the server does. Refusals are fine; broken rules are not.
async fn take(pool: &SqlitePool, step: Step) {
    let audit = Audit::default();
    let refused = |result: Result<(), DbError>| match result {
        Ok(()) | Err(DbError::LastOwner | DbError::LastWayIn | DbError::NotFound) => {}
        Err(other) => panic!("{step:?}: {other}"),
    };
    match step {
        Step::Save(issuer, new_secret) => {
            let provider = sso::get(pool).await.unwrap();
            let settings = Settings {
                old: provider.as_ref().map(|p| p.read()),
                label: "ID",
                issuer,
                client_id: "c",
                secret: new_secret.then_some(None),
                metadata: "{}",
                rules: "{}",
                longest: LATER,
                regrouped: new_secret,
                unconfirmed: new_secret,
                current: &hash("ann"),
            };
            sso::save(pool, &settings, by("x")).await.unwrap();
        }
        Step::RemoveProvider => {
            sso::remove(pool, by("x")).await.unwrap();
        }
        Step::Require(named) => {
            let named: Vec<String> = PEOPLE
                .iter()
                .enumerate()
                .filter(|(n, _)| named & (1 << n) != 0)
                .map(|(_, who)| (*who).to_owned())
                .collect();
            sso::require(pool, &named, &hash("ann"), by("x"))
                .await
                .unwrap();
        }
        Step::StopRequiring => sso::stop_requiring(pool, by("x")).await.unwrap(),
        Step::Role(who, role) => refused(
            users::set_role(
                pool,
                Asked::Here,
                who,
                plain(role),
                Default::default(),
                audit,
            )
            .await,
        ),
        Step::RemoveUser(who) => refused(users::remove(pool, Asked::Here, who, audit).await),
        Step::SetPassword(who) => {
            passwords::configure(
                pool,
                Asked::Here,
                who,
                &hash(who),
                Some((who, &hash(who))),
                Apps::Stay,
            )
            .await
            .unwrap();
        }
        Step::DropPassword(who) => {
            passwords::configure(pool, Asked::Here, who, &hash(who), None, Apps::Stay)
                .await
                .unwrap();
        }
        Step::AddPasskey(who) => {
            let key = NewKey {
                id: who,
                label: "k",
                public_key: &[1],
                count: 0,
            };
            account::add_first(pool, Asked::Here, who, &hash(who), key)
                .await
                .unwrap();
        }
        Step::DropPasskey(who) => {
            account::remove_last_with_password(pool, Asked::Here, who, &hash(who), who, Apps::Stay)
                .await
                .unwrap();
        }
        Step::Connect(who) => {
            let purpose = Purpose::Link {
                user: who.into(),
                session: hash(who),
            };
            come_in(pool, who, purpose, Says::Unused).await;
        }
        Step::Disconnect(who) => {
            sso::disconnect(pool, by(who)).await.unwrap();
        }
        Step::Enter(who, groups) => {
            come_in(pool, who, Purpose::Login, groups).await;
        }
        Step::ResetWithProvider(who, groups) => {
            if users::get(pool, who).await.unwrap().is_none() {
                return;
            }
            let key = hash("reset");
            passwords::create_reset(pool, Asked::Here, who, &key, false, NOW, LATER)
                .await
                .unwrap();
            come_in(pool, who, Purpose::Reset(key), groups).await;
        }
        Step::ResetLink(who) | Step::ResetOwner(who) => {
            let role = users::get(pool, who).await.unwrap().map(|u| u.role);
            let from_shell = matches!(step, Step::ResetOwner(_));
            if role.is_none() || (from_shell && role != Some(Role::Owner)) {
                return;
            }
            if from_shell {
                sso::exempt(pool, who).await.unwrap();
            }
            let key = hash("reset");
            passwords::create_reset(pool, Asked::Here, who, &key, false, NOW, LATER)
                .await
                .unwrap();
            if !sso::is_no_use(pool, &key, NOW).await.unwrap() {
                passwords::recover(pool, &key, who, &hash(who), NOW)
                    .await
                    .unwrap()
                    .expect("a new link works");
            }
            if from_shell {
                let id = Some(who.to_owned());
                assert_eq!(way_in(pool, &read(pool).await, id).await, 1, "reset-owner");
            }
        }
    }
}

/// How many owners (or whether `only`) get a session with what they have,
/// without the provider.
async fn way_in(pool: &SqlitePool, state: &State, only: Option<String>) -> usize {
    let mut found = 0;
    for (id, role, password, passkey, ..) in &state.people {
        if role != "owner" || only.as_ref().is_some_and(|only| only != id) {
            continue;
        }
        let token = hash("try");
        let mut works = false;
        if *password {
            let session = NewSession {
                token: &token,
                device: "",
                strong: false,
                now: NOW,
                expires: LATER,
            };
            works |= passwords::issue(pool, id, id, session).await.unwrap();
        }
        if *passkey && !works {
            works |= account::issue(pool, id, id, &token, "", NOW, LATER)
                .await
                .unwrap();
        }
        assert_eq!(
            works,
            (*password || *passkey) && sso::may_sign_in_here(pool, id).await.unwrap(),
            "the page and the database agree"
        );
        crate::sessions::revoke(pool, &token).await.unwrap();
        found += usize::from(works);
    }
    found
}

async fn two_owners() -> SqlitePool {
    let pool = crate::test_pool().await;
    for who in PEOPLE {
        let sql = "INSERT INTO users (id, name, role, created_at) VALUES (?1, ?1, 'owner', 1)";
        run(&pool, sql, who).await;
        let sql = "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?1, ?1, randomblob(32))";
        run(&pool, sql, who).await;
    }
    pool
}

async fn check(pool: &SqlitePool, before: &State, step: Step, after: &State) {
    assert!(
        way_in(pool, after, None).await > 0,
        "{step:?} locks everybody out of {before:?}"
    );
}

/// Every step from every state, up to a number of steps in a row.
async fn explore(pool: &SqlitePool, depth: usize) -> HashSet<State> {
    let steps = steps();
    let start = read(pool).await;
    let mut seen = HashSet::from([start.clone()]);
    let mut open = VecDeque::from([(start, 0)]);
    let (mut taken, mut deepest) = (0, 0);
    while let Some((state, at)) = open.pop_front() {
        if at == depth {
            break;
        }
        deepest = at;
        for step in &steps {
            write(pool, &state).await;
            take(pool, *step).await;
            taken += 1;
            let next = read(pool).await;
            if next == state || !seen.insert(next.clone()) {
                continue;
            }
            check(pool, &state, *step, &next).await;
            open.push_back((next, at + 1));
        }
    }
    println!("{} states, {taken} steps, {deepest} deep", seen.len());
    seen
}

fn required(states: &HashSet<State>) -> usize {
    let required = |s: &&State| s.provider.as_ref().is_some_and(|p| p.2);
    states.iter().filter(required).count()
}

#[tokio::test]
async fn no_few_steps_lock_every_owner_out() {
    let pool = two_owners().await;
    let start = read(&pool).await;
    explore(&pool, 2).await;
    write(&pool, &start).await;
    for step in [
        Step::Save(ISSUER, false),
        Step::Connect("ann"),
        Step::Enter("ann", Says::Unused),
        Step::Require(1),
    ] {
        take(&pool, step).await;
    }
    let locked = read(&pool).await;
    let seen = explore(&pool, 2).await;
    assert!(required(&seen) > 20, "too few to mean anything");

    // On from there without looking at each branch. The numbers are the same
    // in every run.
    let steps = steps();
    let mut random = 0x2545_f491_u64;
    for turn in 0..60 {
        let mut state = if turn % 2 == 0 { &start } else { &locked }.clone();
        for _ in 0..40 {
            // The steps end sessions, which would end the walk.
            write(&pool, &state).await;
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let step = steps[(random % steps.len() as u64) as usize];
            take(&pool, step).await;
            let next = read(&pool).await;
            if next != state {
                check(&pool, &state, step, &next).await;
            }
            state = next;
        }
    }
}

#[tokio::test]
#[ignore = "takes minutes"]
async fn no_steps_in_any_order_lock_every_owner_out() {
    let pool = two_owners().await;
    let seen = explore(&pool, usize::MAX).await;
    println!("{} of them with the provider required", required(&seen));
    assert!(required(&seen) > 100, "too few to mean anything");
}

/// What the second of two owners changes was worked out from what the first
/// one replaced: whether groups give other roles, and whose secret it is.
#[tokio::test]
async fn settings_saved_meanwhile_are_not_written_over() {
    let pool = crate::test_pool().await;
    let save = async |old: Option<Read<'_>>, rules| {
        let settings = Settings {
            old,
            label: "ID",
            issuer: ISSUER,
            client_id: "c",
            secret: None,
            metadata: "{}",
            rules,
            longest: LATER,
            regrouped: false,
            unconfirmed: false,
            current: &hash("ann"),
        };
        sso::save(&pool, &settings, by("x")).await.unwrap()
    };
    assert_eq!(save(None, "\"one\"").await, Saved::Done);
    assert_eq!(save(None, "\"two\"").await, Saved::Changed);
    let one = sso::get(&pool).await.unwrap().unwrap();
    assert_eq!(save(Some(one.read()), "\"two\"").await, Saved::Done);
    assert_eq!(save(Some(one.read()), "\"three\"").await, Saved::Changed);
    assert_eq!(sso::get(&pool).await.unwrap().unwrap().rules, "\"two\"");
}
