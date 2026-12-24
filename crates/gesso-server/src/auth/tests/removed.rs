//! Whom an owner removed stays out, by every way, until an owner says so.

use super::browser::{member, Browser};
use super::sso::{person, scene, went_to, Scene, IN};
use super::*;

const OUT: &str = "/editor/?sso=removed";

/// Every newcomer gets in, so only the removal can keep somebody out.
fn open() -> Value {
    json!({ "create": true, "newcomerRole": "viewer", "groups": [
        { "group": "staff", "role": "editor" },
    ]})
}

/// Somebody in a group that gives a role.
fn staff(sub: &str) -> Value {
    let mut who = person(sub, &format!("{sub}@example.test"));
    who["groups"] = json!(["staff"]);
    who
}

/// The same as a provider says it that does not check addresses.
fn unchecked(mut who: Value) -> Value {
    who.as_object_mut().unwrap().remove("email_verified");
    who
}

impl Scene {
    async fn remove(&mut self, id: &str) {
        let uri = format!("/api/auth/users/{id}");
        let done = self.owner.call(Method::DELETE, &uri, None).await;
        assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    }

    async fn id_of(&mut self, name: &str) -> String {
        let users = self.owner.get("/api/auth/users").await.body;
        let all = users["users"].as_array().unwrap();
        let found = all.iter().find(|u| u["name"] == name).unwrap();
        found["id"].as_str().unwrap().to_owned()
    }

    async fn removed(&mut self) -> Vec<Value> {
        let all = self.owner.get("/api/auth/sso").await.body["removed"].clone();
        all.as_array().unwrap().clone()
    }

    async fn let_in(&mut self, id: &Value) {
        let uri = format!("/api/auth/sso/removed/{}", id.as_str().unwrap());
        let done = self.owner.call(Method::DELETE, &uri, None).await;
        assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    }

    async fn invite(&mut self) -> Value {
        let role = json!({ "role": "viewer" });
        let made = self.owner.post("/api/auth/invites", role).await;
        made.body["token"].clone()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let found = sqlx::query_scalar(sql).fetch_one(&self.env.state.pool);
        found.await.unwrap()
    }

    /// `b`, who is signed in, connects the provider as `who`.
    async fn connect(&self, b: &mut Browser, who: Value) -> String {
        let proof = json!({ "currentPassword": self.password });
        let begun = b.post("/api/auth/sso/connect", proof).await;
        assert_eq!(begun.status, StatusCode::OK, "{:?}", begun.body);
        let back = self.idp.authorize(begun.body["url"].as_str().unwrap(), who);
        went_to(&b.get(&back).await).to_owned()
    }
}

#[tokio::test]
async fn disconnecting_first_does_not_help() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (mut dan, id) = member(&s.env, &mut s.owner, "editor", "Dan", &password).await;
    let mut before = staff("dan-1");
    before["email"] = json!("daniel@example.test");
    assert_eq!(
        s.connect(&mut dan, before.clone()).await,
        "/editor/?sso=connected"
    );
    // Another one replaces it, and then he disconnects that.
    let second = staff("dan-2");
    assert_eq!(
        s.connect(&mut dan, second.clone()).await,
        "/editor/?sso=connected"
    );
    let gone = dan.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(gone.status, StatusCode::OK);
    s.remove(&id).await;
    for who in [before.clone(), second.clone(), unchecked(second.clone())] {
        assert_eq!(s.sign_in(who).await.1, OUT);
    }
    // The address he had there is enough, also with a new account there.
    let mut other = staff("dan-3");
    other["email"] = json!("daniel@example.test");
    assert_eq!(s.sign_in(other).await.1, OUT);
    assert_eq!(s.sign_in(staff("eve")).await.1, IN, "nobody else");

    let list = s.removed().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "Dan");
    assert_eq!(list[0]["email"], "dan@example.test");
    s.let_in(&list[0]["id"]).await;
    let kept = "SELECT (SELECT count(*) FROM removed_people) + (SELECT count(*) FROM sso_traces)";
    assert_eq!(s.count(kept).await, 0, "nothing about him is kept");
    assert_eq!(s.sign_in(second).await.1, IN);
}

#[tokio::test]
async fn neither_does_a_new_address_at_the_provider() {
    let mut s = scene(open()).await;
    assert_eq!(s.sign_in(staff("lee")).await.1, IN);
    let mut moved = staff("lee");
    moved["email"] = json!("other@example.test");
    assert_eq!(s.sign_in(moved).await.1, IN);
    let id = s.id_of("lee").await;
    s.remove(&id).await;
    // Another account there, with either address.
    for address in ["lee@example.test", "other@example.test"] {
        let mut again = staff("lee-2");
        again["email"] = json!(address);
        assert_eq!(s.sign_in(again).await.1, OUT, "{address}");
    }
}

#[tokio::test]
async fn somebody_who_never_used_the_provider_is_known_by_the_address() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Pia", &password).await;
    s.remove(&id).await;
    let pia = staff("pia");
    assert_eq!(s.sign_in(pia.clone()).await.1, OUT);
    assert_eq!(s.sign_in(unchecked(pia.clone())).await.1, OUT);
    // Some providers leave the address out and give a name for signing in.
    let mut named = pia.clone();
    named.as_object_mut().unwrap().remove("email");
    named["preferred_username"] = json!("Pia@Example.test");
    assert_eq!(s.sign_in(named).await.1, OUT);
    // It holds with domains and for connecting by address as well, also when
    // somebody else takes the address here in the meantime.
    let token = s.invite().await;
    let join = json!({ "token": token, "name": "Kim", "email": "pia@example.test",
        "password": password });
    let joined = s.browser().post("/api/auth/invite/accept", join).await;
    assert_eq!(joined.status, StatusCode::OK, "{:?}", joined.body);
    let mut rules = open();
    rules["matchEmail"] = json!(true);
    rules["domains"] = json!(["example.test"]);
    assert_eq!(s.save(rules).await.status, StatusCode::OK);
    assert_eq!(s.sign_in(pia).await.1, OUT);
}

/// A provider can leave the address out and give a name for signing in, or give
/// an address that nobody could choose for an account here.
#[tokio::test]
async fn every_address_the_provider_names_is_remembered() {
    let mut s = scene(open()).await;
    let named = |sub: &str, claim: &str, address: &str| {
        let mut who = staff(sub);
        who.as_object_mut().unwrap().remove("email");
        who[claim] = json!(address);
        who
    };
    for (name, claim, address, again) in [
        ("una", "preferred_username", "una@x.test", "Una@X.test"),
        ("ulf", "upn", "ulf@x.test", "ulf@x.test"),
        ("ob", "email", "O'Brien@x.test", "o'brien@x.test"),
        ("jo", "email", "j\u{f6}rg@x.test", "J\u{d6}RG@x.test"),
    ] {
        let first = named(&format!("{name}-1"), claim, address);
        assert_eq!(s.sign_in(first.clone()).await.1, IN, "{name}");
        let users = s.owner.get("/api/auth/users").await.body;
        let all = users["users"].as_array().unwrap().iter();
        let user = all.clone().find(|u| u["name"] == format!("{name}-1"));
        assert_eq!(user.unwrap()["hasAddress"], true, "{name}");
        let id = s.id_of(&format!("{name}-1")).await;
        s.remove(&id).await;
        assert_eq!(s.sign_in(first).await.1, OUT, "{name}");
        for claim in ["email", "preferred_username", "upn"] {
            let other = named(&format!("{name}-2"), claim, again);
            assert_eq!(s.sign_in(other).await.1, OUT, "{name} by {claim}");
        }
        let shown = &s.removed().await[0]["email"];
        assert_eq!(*shown, again.to_lowercase(), "{name}");
    }
    // A name that is no address says nothing: another provider has another Kim.
    let kim = named("kim-1", "preferred_username", "kim");
    assert_eq!(s.sign_in(kim).await.1, IN);
    let users = s.owner.get("/api/auth/users").await.body;
    let all = users["users"].as_array().unwrap();
    let kim = all.iter().find(|u| u["name"] == "kim-1").unwrap();
    assert_eq!(kim["hasAddress"], false);
    let id = kim["id"].as_str().unwrap().to_owned();
    s.remove(&id).await;
    let another = named("kim-2", "preferred_username", "kim");
    assert_eq!(s.sign_in(another).await.1, IN);
}

/// An account that was only connected is remembered as well.
#[tokio::test]
async fn a_connected_name_is_remembered_after_it_was_replaced() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (mut dan, id) = member(&s.env, &mut s.owner, "editor", "Dan", &password).await;
    for (sub, name) in [("dan-1", "daniel@x.test"), ("dan-2", "dan@y.test")] {
        let mut who = staff(sub);
        who.as_object_mut().unwrap().remove("email");
        who["preferred_username"] = json!(name);
        assert_eq!(s.connect(&mut dan, who).await, "/editor/?sso=connected");
    }
    s.remove(&id).await;
    for name in ["daniel@x.test", "dan@y.test"] {
        let mut who = staff("dan-3");
        who["email"] = json!(name);
        assert_eq!(s.sign_in(who).await.1, OUT, "{name}");
    }
}

#[tokio::test]
async fn no_other_way_leads_back_in() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (_, place) = s.sign_in(staff("gone")).await;
    assert_eq!(place, IN);
    let (mut carl, carl_id) = member(&s.env, &mut s.owner, "viewer", "Carl", &password).await;
    let before = s.invite().await;
    let id = s.id_of("gone").await;
    s.remove(&id).await;

    // An invitation from before, with the provider or with a password.
    let mut b = s.browser();
    let begun = json!({ "invite": before });
    let place = s.round(&mut b, begun, staff("gone")).await;
    assert_eq!(place, "/editor/?sso=invite");
    let join = json!({ "token": before, "name": "Gone", "email": "new@example.test",
        "password": password });
    let joined = s.browser().post("/api/auth/invite/accept", join).await;
    assert_eq!(joined.status, StatusCode::NOT_FOUND);
    // The account of a colleague, or a reset link for it.
    assert_eq!(s.connect(&mut carl, staff("gone")).await, OUT);
    let uri = format!("/api/auth/users/{carl_id}/reset");
    let made = s.owner.post(&uri, json!({})).await;
    let reset = json!({ "reset": made.body["token"] });
    assert_eq!(s.round(&mut b, reset, staff("gone")).await, OUT);
    assert_eq!(s.removed().await.len(), 1, "none of that let anybody in");

    // An invitation from now on is an owner's word.
    let token = s.invite().await;
    let begun = json!({ "invite": token });
    assert_eq!(s.round(&mut b, begun, staff("gone")).await, IN);
    assert!(s.removed().await.is_empty());
}

#[tokio::test]
async fn removed_twice_and_let_in_once() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Mia", &password).await;
    s.remove(&id).await;
    // Invited again, with a password and without a word to the provider.
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Mia", &password).await;
    assert_eq!(s.sign_in(staff("mia")).await.1, OUT);
    s.remove(&id).await;
    let list = s.removed().await;
    assert_eq!(list.len(), 1, "{list:?}");
    s.let_in(&list[0]["id"]).await;
    assert_eq!(s.sign_in(staff("mia")).await.1, IN);
}

fn names(list: &[Value]) -> Vec<&str> {
    let mut names: Vec<_> = list.iter().map(|r| r["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    names
}

/// One address, two people: `desk@` goes from one to the next.
#[tokio::test]
async fn letting_one_in_lets_nobody_else_in() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let mut ivo = staff("ivo");
    ivo["email"] = json!("desk@example.test");
    assert_eq!(s.sign_in(unchecked(ivo.clone())).await.1, IN);
    let id = s.id_of("ivo").await;
    s.remove(&id).await;
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Desk", &password).await;
    s.remove(&id).await;
    let list = s.removed().await;
    assert_eq!(names(&list), ["Desk", "ivo"]);
    let of = |name: &str| list.iter().find(|r| r["name"] == name).unwrap().clone();
    let tie = |name: &str| json!([{ "name": name, "how": "removed" }]);
    assert_eq!(of("Desk")["ties"], tie("ivo"));
    assert_eq!(of("ivo")["ties"], tie("Desk"));

    s.let_in(&of("Desk")["id"]).await;
    let list = s.removed().await;
    assert_eq!(names(&list), ["ivo"]);
    assert_eq!(list[0]["ties"], json!([]));
    ivo["email"] = json!("elsewhere@example.test");
    assert_eq!(s.sign_in(ivo.clone()).await.1, OUT, "nobody let him in");
    // The address says nothing about which of the two it is.
    let mut desk = staff("new");
    desk["email"] = json!("desk@example.test");
    assert_eq!(s.sign_in(desk).await.1, OUT);
}

/// The same with an invitation: it is for one person.
#[tokio::test]
async fn an_invitation_lets_one_person_in() {
    let mut s = scene(open()).await;
    let shared = |sub: &str| {
        let mut who = unchecked(staff(sub));
        who["email"] = json!("shared@example.test");
        who
    };
    for sub in ["ira", "jo"] {
        assert_eq!(s.sign_in(shared(sub)).await.1, IN);
    }
    for sub in ["ira", "jo"] {
        let id = s.id_of(sub).await;
        s.remove(&id).await;
    }
    assert_eq!(names(&s.removed().await), ["ira", "jo"]);
    let mut b = s.browser();
    let begun = json!({ "invite": s.invite().await });
    assert_eq!(s.round(&mut b, begun, shared("jo")).await, IN);
    assert_eq!(names(&s.removed().await), ["ira"]);
    assert_eq!(s.sign_in(staff("ira")).await.1, OUT);
}

/// A colleague's account opens with the sign-in of somebody who is removed.
#[tokio::test]
async fn a_borrowed_sign_in_is_named_and_does_not_help_later() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    let (mut fay, fay_id) = member(&s.env, &mut s.owner, "editor", "Fay", &password).await;
    let (mut eve, _) = member(&s.env, &mut s.owner, "editor", "Eve", &password).await;
    let mut hers = staff("fay-1");
    hers["email"] = json!("fay@corp.test");
    assert_eq!(
        s.connect(&mut fay, hers.clone()).await,
        "/editor/?sso=connected"
    );
    let gone = fay.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(gone.status, StatusCode::OK);
    assert_eq!(
        s.connect(&mut eve, hers.clone()).await,
        "/editor/?sso=connected"
    );

    // The owner reads it before the removal, and on the list.
    let tie = json!([{ "name": "Eve", "how": "account" }]);
    let users = s.owner.get("/api/auth/users").await.body;
    let all = users["users"].as_array().unwrap();
    let of = |name: &str| all.iter().find(|u| u["name"] == name).unwrap()["ties"].clone();
    assert_eq!(of("Fay"), tie);
    s.remove(&fay_id).await;
    let list = s.removed().await;
    assert_eq!(names(&list), ["Fay"]);
    assert_eq!(list[0]["ties"], tie);

    // It opens Eve's account as long as that is connected, and nothing after.
    assert_eq!(s.sign_in(hers.clone()).await.1, IN);
    let gone = eve.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(gone.status, StatusCode::OK, "{:?}", gone.body);
    assert_eq!(s.sign_in(hers.clone()).await.1, OUT);
    assert_eq!(s.connect(&mut eve, hers).await, OUT);
    assert_eq!(s.removed().await[0]["ties"], json!([]));
}

/// Two members with one address: the one who stays keeps what they have.
#[tokio::test]
async fn an_address_of_a_member_is_named_too() {
    let mut s = scene(open()).await;
    let shared = |sub: &str| {
        let mut who = unchecked(staff(sub));
        who["email"] = json!("shared@example.test");
        who
    };
    for sub in ["ira", "jo"] {
        assert_eq!(s.sign_in(shared(sub)).await.1, IN);
    }
    let id = s.id_of("ira").await;
    s.remove(&id).await;
    let list = s.removed().await;
    assert_eq!(list[0]["ties"], json!([{ "name": "jo", "how": "address" }]));
    assert_eq!(s.sign_in(shared("jo")).await.1, IN);
    assert_eq!(s.sign_in(shared("ira-2")).await.1, OUT);
}

#[tokio::test]
async fn what_belongs_to_another_account_keeps_nobody_out() {
    let mut s = scene(open()).await;
    let password = s.password.clone();
    // Two accounts, one after the other connected as the same person.
    let (mut old, id) = member(&s.env, &mut s.owner, "viewer", "Old", &password).await;
    s.connect(&mut old, staff("kim")).await;
    old.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(s.sign_in(staff("kim")).await.1, IN);
    s.remove(&id).await;
    assert_eq!(s.sign_in(staff("kim")).await.1, IN);
    // Nobody is on the list whom nothing could be compared with.
    crate::auth::test_session(&s.env.state.pool, "Nameless", "viewer").await;
    let id = s.id_of("Nameless").await;
    s.remove(&id).await;
    let names: Vec<Value> = s
        .removed()
        .await
        .into_iter()
        .map(|r| r["name"].clone())
        .collect();
    assert_eq!(names, ["Old"]);
}

#[tokio::test]
async fn another_provider_does_not_help_either() {
    let mut s = scene(open()).await;
    let (_, place) = s.sign_in(unchecked(staff("ann"))).await;
    assert_eq!(place, IN);
    let id = s.id_of("ann").await;
    s.remove(&id).await;
    // As if she had been connected to another one: only the address is left.
    sqlx::query("UPDATE sso_traces SET issuer = 'https://old.test' WHERE issuer <> ''")
        .execute(&s.env.state.pool)
        .await
        .unwrap();
    assert_eq!(s.sign_in(unchecked(staff("ann"))).await.1, OUT);
}

/// Refused only when there is an account it could be.
#[tokio::test]
async fn connecting_by_address_keeps_no_newcomer_out() {
    let mut s = scene(
        json!({ "create": true, "newcomerRole": "viewer", "matchEmail": true,
        "groups": [{ "group": "staff", "role": "editor" }] }),
    )
    .await;
    let password = s.password.clone();
    member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    let new = |sub: &str| unchecked(person(sub, &format!("{sub}@example.test")));
    assert_eq!(s.sign_in(new("nia")).await.1, IN);
    assert_eq!(s.role("nia").await.as_deref(), Some("viewer"));
    assert_eq!(s.sign_in(unchecked(staff("sam"))).await.1, IN);
    assert_eq!(s.role("sam").await.as_deref(), Some("editor"));
    // There is one, and nobody knows whether it is theirs.
    assert_eq!(s.sign_in(new("ed")).await.1, "/editor/?sso=unconfirmed");
    // An owner's would not be connected anyway. No second account either.
    let mut boss = new("boss");
    boss["email"] = json!(super::sso::MAIL);
    assert_eq!(
        s.sign_in(boss.clone()).await.1,
        "/editor/?sso=known-address"
    );
    let quiet = json!({ "create": true, "newcomerRole": "viewer" });
    assert_eq!(s.save(quiet).await.status, StatusCode::OK);
    assert_eq!(s.sign_in(new("ed")).await.1, "/editor/?sso=known-address");
    // Who would get no account hears nothing about those of others.
    assert_eq!(s.save(json!({})).await.status, StatusCode::OK);
    assert_eq!(s.sign_in(new("ed")).await.1, "/editor/?sso=no-account");
}

#[tokio::test]
async fn a_role_goes_with_the_last_group_on_the_list() {
    let mut s = scene(open()).await;
    let mut boss_rules = open();
    boss_rules["groups"][0]["role"] = json!("owner");
    s.save(boss_rules).await;
    let (mut amy, place) = s.sign_in(staff("amy")).await;
    assert_eq!(place, IN);
    assert_eq!(s.role("amy").await.as_deref(), Some("owner"));
    let shown = s.owner.get("/api/auth/sso").await.body;
    assert_eq!(shown["provider"]["byGroup"], 1);
    let none = json!({ "create": true, "newcomerRole": "viewer" });
    assert_eq!(s.save(none).await.status, StatusCode::OK);
    assert!(!amy.is_in().await);
    assert_eq!(s.sign_in(staff("amy")).await.1, "/editor/?sso=no-group");
    assert_eq!(s.role("amy").await.as_deref(), Some("viewer"));
    // An owner gives her one by hand, and that one stays.
    let id = s.id_of("amy").await;
    let uri = format!("/api/auth/users/{id}");
    let role = Some(json!({ "role": "editor" }));
    let given = s.owner.call(Method::PATCH, &uri, role).await;
    assert_eq!(given.status, StatusCode::OK, "{:?}", given.body);
    assert_eq!(s.sign_in(staff("amy")).await.1, IN);
    assert_eq!(s.role("amy").await.as_deref(), Some("editor"));
}
