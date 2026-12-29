//! The names of the theme and the text, button and block styles of a site, as
//! the editor reads and changes them.

use super::{around::blocks, load_in, load_site, stale, write_in, Appearance};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::{
    wire::{Fail, Res, Wire, WireBody},
    AppState, ClientIp, Turn,
};
use crate::policy::Bypass;
use crate::publish::owe;
use crate::render::canvas::{self, Canvas};
use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use gesso_core::blocks::Looks;
use gesso_core::design::{Design, Group, Look, Named, Used};
use gesso_core::roles::Permission;
use gesso_db::parts::Version;
use gesso_db::usage::{self, Usage};
use gesso_db::{approvals, DbError};
use gesso_render::{dark_colors, theme_colors, weak_contrast, SiteTheme, WeakContrast};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, HashSet};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/design", get(read).put(save))
        .route("/sites/{site_id}/design/preview", post(preview))
        .route("/sites/{site_id}/design/uses", get(read_uses))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Name {
    id: String,
    name: String,
    value: String,
    /// What people read in place of `value`, when it is something else.
    #[serde(skip_serializing_if = "Option::is_none")]
    shown: Option<String>,
    /// In dark mode, when it is another one there.
    #[serde(skip_serializing_if = "Option::is_none")]
    dark: Option<String>,
    /// What a style is set to.
    css: String,
    built_in: bool,
    /// The site has its own value or name for a built-in one.
    changed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Style {
    id: String,
    name: String,
    style: BTreeMap<String, String>,
    built_in: bool,
    changed: bool,
}

#[derive(Serialize)]
struct Offer {
    revision: u32,
    colors: Vec<Name>,
    r#type: Vec<Name>,
    space: Vec<Name>,
    radius: Vec<Name>,
    shadow: Vec<Name>,
    width: Vec<Name>,
    font: Vec<Name>,
    weight: Vec<Name>,
    line: Vec<Name>,
    gradient: Vec<Name>,
    text: Vec<Style>,
    buttons: Vec<Style>,
    classes: Vec<Style>,
    /// What the site stores: only its changes. This is what a change sends.
    own: Design,
    warnings: Vec<WeakContrast>,
    /// The site has locations, so its blocks can say what is for which.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    locations: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    revision: u32,
    own: Design,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 128 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

fn offer(doc: Appearance) -> Offer {
    let theme = doc.shell(&HashSet::new()).theme.unwrap_or_default();
    let names = |group| names(&doc.design, &theme, group);
    let styles = |family| styles(&doc.design, family);
    Offer {
        revision: doc.revision,
        colors: names(Group::Color),
        r#type: names(Group::Type),
        space: names(Group::Space),
        radius: names(Group::Radius),
        shadow: names(Group::Shadow),
        width: names(Group::Width),
        font: names(Group::Font),
        weight: names(Group::Weight),
        line: names(Group::Line),
        gradient: names(Group::Gradient),
        text: styles(Looks::Text),
        buttons: styles(Looks::Button),
        classes: styles(Looks::Block),
        warnings: weak_contrast(&theme, &doc.design),
        own: doc.design,
        locations: false,
    }
}

fn names(design: &Design, theme: &SiteTheme, group: Group) -> Vec<Name> {
    let (colors, dark) = match group {
        Group::Color => (theme_colors(theme, design), dark_colors(theme, design)),
        _ => Default::default(),
    };
    let built_in = Design::built_in().names(group);
    let all = design.all_names(group).into_iter();
    let value = |n: &Named| match colors.iter().find(|(id, _)| *id == n.id) {
        Some((_, value)) => value.clone(),
        None => design.value(group, &n.id).unwrap_or_default().to_owned(),
    };
    all.map(|n| (n, value(n)))
        .map(|(n, value)| Name {
            id: n.id.clone(),
            name: n.name.clone(),
            shown: (group == Group::Type).then(|| in_pixels(&value)).flatten(),
            value,
            dark: match dark.iter().find(|(id, _)| *id == n.id) {
                Some((_, value)) => Some(value.clone()),
                None => n.dark.clone(),
            },
            css: format!("var({})", group.variable(&n.id)),
            built_in: built_in.iter().any(|b| b.id == n.id),
            changed: built_in.iter().any(|b| b.id == n.id && b != n),
        })
        .collect()
}

/// A size in rem as a browser shows it whose reader did not ask for larger text.
pub(super) fn in_pixels(value: &str) -> Option<String> {
    let rem: f64 = value.strip_suffix("rem")?.parse().ok()?;
    let px = format!("{:.3}", rem * 16.0);
    let px = px.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{px}px"))
}

fn styles(design: &Design, family: Looks) -> Vec<Style> {
    let built_in = Design::built_in().looks(family);
    let style = |look: &Look| Style {
        id: look.id.clone(),
        name: look.name.clone(),
        style: look.style.clone(),
        built_in: built_in.iter().any(|b| b.id == look.id),
        changed: built_in.iter().any(|b| b.id == look.id && b != look),
    };
    design.all_looks(family).into_iter().map(style).collect()
}

async fn read(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Offer>> {
    let mut offer = offer(load_site(&s, &id).await?);
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    offer.locations = gesso_db::locations::on_in(&mut conn, &id).await?;
    Ok(Json(offer))
}

async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(change): Wire<Change>,
) -> Res<Json<Offer>> {
    user.require(Permission::ManageAppearance)?;
    load_site(&s, &id).await?;
    let mut tx = user.begin(&s.pool).await?;
    let mut doc = load_in(&mut tx, &id).await?;
    if doc.revision != change.revision {
        return Err(stale());
    }
    if doc.design == change.own {
        return Ok(Json(offer(doc)));
    }
    change
        .own
        .check(&doc.design)
        .map_err(|message| Fail::field("own", message))?;
    if approvals::required(&mut tx, &id).await? {
        let admitted = bypass.admit(&mut tx, &user, &id, "appearance.update");
        admitted.await.map_err(Fail::from)?;
    }
    doc.design = change.own;
    let ip = ip.to_string();
    let doc = write_in(&mut tx, Actor::of(&user, &ip), &id, doc).await?;
    let owed = owe(&s);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&s);
    owed.pay().await;
    Ok(Json(offer(doc)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    /// The page to show it with.
    page: Option<String>,
    /// The document that `PUT /appearance` would take.
    look: Appearance,
}

impl WireBody for Trial {
    const MAX_BYTES: usize = <Appearance as WireBody>::MAX_BYTES + 256;
    fn validate(&self) -> Res<()> {
        self.look.validate()
    }
}

#[derive(Serialize)]
struct Tried {
    design: Offer,
    /// What `GET /pages/{id}/canvas` would answer with this look.
    #[serde(skip_serializing_if = "Option::is_none")]
    canvas: Option<Canvas>,
}

/// What a look comes to, before visitors get it. Stores nothing.
async fn preview(
    State(s): State<AppState>,
    _turn: Turn,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    Wire(trial): Wire<Trial>,
) -> Res<Json<Tried>> {
    user.require(Permission::ManageAppearance)?;
    let previous = load_site(&s, &id).await?;
    let mut look = trial.look;
    look.clean(&previous, user.can(Permission::ManageSettings))?;
    if look.webfont_url != previous.webfont_url {
        // Nobody asks a font service for anything before it is published.
        look.webfont_url = None;
    }
    let canvas = match trial.page {
        Some(page) => {
            if let Some(around) = &look.around {
                let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
                look.placed = blocks(&mut conn, &id, None, around, Version::Live).await?;
            }
            Some(canvas::with_look(&s, &id, &page, &look).await?)
        }
        None => None,
    };
    let design = offer(look);
    Ok(Json(Tried { design, canvas }))
}

#[derive(Deserialize)]
struct Of {
    /// A custom property, like `--site-c-sand`.
    name: Option<String>,
    /// The id of a text or button style.
    look: Option<String>,
    /// The id of a block style.
    class: Option<String>,
}

/// How many pages use each name and style, or where one of them is used.
async fn read_uses(
    State(s): State<AppState>,
    _turn: Turn,
    Path(site): Path<String>,
    Query(of): Query<Of>,
) -> Res<Response> {
    load_site(&s, &site).await?;
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    let site = &*site;
    let target = match (&of.name, &of.look, &of.class) {
        (Some(variable), ..) => usage::Target::Variable { site, variable },
        (_, Some(look), _) => usage::Target::Look { site, look },
        (.., Some(class)) => usage::Target::Class { site, class },
        _ => return Ok(Json(usage::design_uses(&mut conn, site).await?).into_response()),
    };
    let used = usage::find(&mut conn, target).await?;
    let places = used.places.iter().map(|place| {
        json!({
            "kind": place.kind, "id": place.id, "title": place.title, "slug": place.slug,
            "name": place.name(), "live": place.live, "trashed": place.trashed,
        })
    });
    Ok(Json(json!({ "places": places.collect::<Vec<_>>() })).into_response())
}

pub(super) async fn uses(
    conn: &mut SqliteConnection,
    site: &str,
    of: &Used,
) -> Result<Usage, DbError> {
    let target = match of {
        Used::Variable(variable, _) => usage::Target::Variable { site, variable },
        Used::Look(Looks::Block, class, _) => usage::Target::Class { site, class },
        Used::Look(_, look, _) => usage::Target::Look { site, look },
    };
    usage::find(conn, target).await
}

/// The names of `now` that `was` does not have and that something refers to go
/// back with it: a page that got one since would lose its look.
pub(super) async fn keep_used(
    conn: &mut SqliteConnection,
    site: &str,
    now: &Design,
    was: &mut Design,
) -> Result<(), DbError> {
    let mut used = Vec::new();
    for gone in now.dropped(was) {
        if !uses(conn, site, &gone).await?.is_empty() {
            used.push(gone);
        }
    }
    was.take(now, &used);
    Ok(())
}

/// Refuse to take away what a page still refers to: it would lose its look.
pub(super) async fn check_unused(conn: &mut SqliteConnection, site: &str, gone: &Used) -> Res<()> {
    let (Used::Variable(_, name) | Used::Look(_, _, name)) = gone;
    let used = uses(conn, site, gone).await?;
    if used.is_empty() {
        return Ok(());
    }
    let places = used.summary();
    let message =
        format!("\"{name}\" is still used in {places}. Choose something else there first.");
    Err(Fail::in_use(message, &used))
}

#[cfg(test)]
mod tests {
    use crate::testkit::{App, SITE};
    use serde_json::{json, Value};

    const PATH: &str = "/sites/01HSTVD10AAAAAAAAAAAAAAAAA/design";

    fn find<'a>(list: &'a Value, id: &str) -> &'a Value {
        let mut all = list.as_array().unwrap().iter();
        all.find(|n| n["id"] == id).unwrap()
    }

    #[tokio::test]
    async fn a_page_uses_only_names_that_the_site_has() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let sand = |id: &str| json!({ "id": id, "name": "Sand", "value": "#eeddcc" });
        let own = json!({ "colors": [sand("sand")] });
        let body = json!({ "revision": 0, "own": own });
        owner.put(PATH, body).await.expect(200);
        let page = app.page("offer").await;
        let changes = format!("/sites/{SITE}/pages/{page}/changes");
        let button = |id: &str, color: &str| {
            json!({ "op": "insert", "parent": page, "index": 0, "node":
                { "id": id, "kind": "button", "props": { "text": "Go", "href": "/x" },
                  "style": { "color": color }, "children": [] } })
        };
        let id = "01HSTVD10BTTN0AAAAAAAAAAAA";
        let send = |patch: Value, keep: bool| {
            let body = json!({ "keep": keep, "patch": [patch] });
            let (owner, changes) = (&owner, &changes);
            async move { owner.post(changes, body).await }
        };
        let good = button(id, "var(--site-c-sand)");
        send(good, true).await.expect(201);
        let set = |prop: &str, value: &str| json!({ "op": "set_style", "id": id, "prop": prop, "value": value });
        for (prop, value) in [
            ("color", "var(--site-c-gone)"),
            ("color", "VAR(--site-c-gone)"),
            ("hover:color", "var(--site-c-gone)"),
            ("mobile:focus:color", "Var( --site-c-gone )"),
            ("border", "1px solid var(--site-c-gone)"),
        ] {
            for keep in [true, false] {
                let refused = send(set(prop, value), keep).await.expect(422).json();
                let why = "There is no \"--site-c-gone\" in the design of this site.";
                assert_eq!(refused["message"], why, "{prop}: {value}");
            }
        }
        let other = "01HSTVD10BTTN0AAAAAAAAAAAB";
        send(button(other, "var(--site-c-gone)"), true)
            .await
            .expect(422);

        // The same of a text or button style, and of a new shared part.
        let look =
            |id: &str, look: &str| json!({ "op": "set", "id": id, "prop": "look", "value": look });
        let refused = send(look(id, "gone"), true).await.expect(422).json();
        let why = "There is no \"gone\" in the design of this site.";
        assert_eq!(refused["message"], why);
        send(look(id, "title"), true).await.expect(422);
        send(look(id, "main"), true).await.expect(201);
        let mut dressed = button(other, "red");
        dressed["node"]["props"]["look"] = json!("gone");
        send(dressed.clone(), true).await.expect(422);
        let parts = format!("/sites/{SITE}/parts");
        let part = |node: Value| {
            json!({ "name": "Offer", "node": {
            "id": "01HSTVD10SECT0AAAAAAAAAAAA", "kind": "section", "props": {}, "children": [node] } })
        };
        owner
            .post(&parts, part(dressed["node"].take()))
            .await
            .expect(422);
        let pale = || part(button(id, "var(--site-c-gone)")["node"].take());
        let refused = owner.post(&parts, pale()).await.expect(422).json();
        assert!(refused["message"]
            .as_str()
            .unwrap()
            .contains("--site-c-gone"));
        let good = part(button(id, "var(--site-c-sand)")["node"].take());
        owner.post(&parts, good).await.expect(201);

        // What is on the page already can be moved and copied.
        sqlx::query("UPDATE site_appearance SET document = replace(document, 'sand', 'mud')")
            .execute(&app.pool)
            .await
            .unwrap();
        send(button(other, "var(--site-c-sand)"), true)
            .await
            .expect(201);
        send(set("color", "var(--site-c-mud)"), true)
            .await
            .expect(201);
    }

    #[tokio::test]
    async fn names_and_styles_change_in_one_place() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let first = owner.get(PATH).await.expect(200).json();
        assert_eq!(first["own"], json!({}));
        assert_eq!(find(&first["colors"], "ink")["css"], "var(--site-ink)");
        assert_eq!(find(&first["colors"], "ink")["value"], "#18181b");
        assert_eq!(find(&first["buttons"], "main")["builtIn"], true);
        // Sizes of text follow what a visitor chose in the browser, and people read pixels.
        for size in first["type"].as_array().unwrap() {
            assert!(size["value"].as_str().unwrap().ends_with("rem"), "{size}");
        }
        assert_eq!(find(&first["type"], "normal")["value"], "1.0625rem");
        assert_eq!(find(&first["type"], "normal")["shown"], "17px");
        assert_eq!(find(&first["space"], "s").get("shown"), None);

        let page = app.page("offer").await;
        let patch = json!([
            {"op": "insert", "parent": page, "index": 0, "node":
                {"id": "01HSTVD10BTTN0AAAAAAAAAAAA", "kind": "button",
                 "props": {"text": "Go", "href": "/x", "look": "soft"},
                 "style": {"margin": "var(--site-space-wide)"}, "children": []}}
        ]);
        let own = json!({
            "space": [{"id": "wide", "name": "Wide", "value": "128px"}],
            "buttons": [{"id": "soft", "name": "Soft",
                "style": {"background-color": "var(--site-surface)", "hover:color": "var(--site-accent)"}}],
        });
        let saved = owner
            .put(PATH, json!({"revision": first["revision"], "own": own}))
            .await
            .expect(200)
            .json();
        assert_eq!(saved["own"], own);
        assert_eq!(
            find(&saved["space"], "wide")["css"],
            "var(--site-space-wide)"
        );
        owner
            .post(
                &format!("/sites/{SITE}/pages/{page}/changes"),
                json!({"keep": true, "patch": patch}),
            )
            .await
            .expect(201);
        owner
            .post(&format!("/pages/{page}/publish"), json!({}))
            .await
            .expect(200);
        let public = app.state.public_dir.join("offer/index.html");
        let html = std::fs::read_to_string(&public).unwrap();
        assert!(html.contains("class=\"b-soft a\""), "{html}");
        assert!(html.contains(".b-soft:where(:hover){color:var(--site-accent)}"));
        assert!(html.contains("--site-space-wide:128px"));
        app.same_as_a_full_build().await;

        // Still used, so it stays. A second editor with an older copy waits.
        let gone = json!({"revision": saved["revision"], "own": {"space": own["space"]}});
        let refused = owner.put(PATH, gone).await.expect(409).json();
        assert_eq!(refused["error"], "in_use");
        assert_eq!(refused["pages"][0]["id"], page.as_str());
        let gone = json!({"revision": saved["revision"], "own": {"buttons": own["buttons"]}});
        owner.put(PATH, gone).await.expect(409);
        let stale = json!({"revision": first["revision"], "own": {}});
        assert_eq!(
            owner.put(PATH, stale).await.expect(409).json()["error"],
            "conflict"
        );

        // Saving the menu does not touch it, whatever that request says.
        let look = format!("/sites/{SITE}/appearance");
        let mut doc = owner.get(&look).await.json();
        doc["design"] = json!({});
        let doc = owner.put(&look, doc).await.expect(200).json();
        assert_eq!(doc["design"], own);
        let wider = json!({"revision": doc["revision"], "own": {
            "space": [{"id": "wide", "name": "Wide", "value": "200px"}], "buttons": own["buttons"]}});
        owner.put(PATH, wider).await.expect(200);
        app.rebuilt(0).await;
        let html = std::fs::read_to_string(&public).unwrap();
        assert!(html.contains("--site-space-wide:200px"), "{html}");
    }

    #[tokio::test]
    async fn a_block_style_is_worn_counted_and_kept_while_it_is_used() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let own = json!({
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc"}],
            "classes": [
                {"id": "card", "name": "Card", "style": {"padding": "24px", "parent-hover:opacity": "0.8"}},
                {"id": "wide", "name": "Wide", "style": {"background-color": "var(--site-c-sand)", "enter:opacity": "0"}}],
        });
        let saved = owner
            .put(PATH, json!({"revision": 0, "own": own}))
            .await
            .expect(200)
            .json();
        assert_eq!(find(&saved["classes"], "card")["builtIn"], false);
        let page = app.page("offer").await;
        let changes = format!("/sites/{SITE}/pages/{page}/changes");
        let id = "01HSTVD10BTTN0AAAAAAAAAAAA";
        let insert = |classes: &str| {
            json!({"keep": true, "patch": [{"op": "insert", "parent": page, "index": 0, "node":
                {"id": id, "kind": "container", "props": {"classes": classes},
                 "style": {"color": "var(--site-c-sand)"}, "children": []}}]})
        };
        let refused = owner
            .post(&changes, insert("card gone"))
            .await
            .expect(422)
            .json();
        assert_eq!(refused["field"], "classes");
        owner.post(&changes, insert("card wide")).await.expect(201);
        owner
            .post(&format!("/pages/{page}/publish"), json!({}))
            .await
            .expect(200);
        let public = app.state.public_dir.join("offer/index.html");
        let html = std::fs::read_to_string(&public).unwrap();
        assert!(html.contains("class=\"c-card c-wide a\""), "{html}");
        assert!(
            html.contains(":where(:hover)>.c-card{opacity:0.8}"),
            "{html}"
        );
        assert!(
            html.contains("@keyframes enter-c-wide{from{opacity:0}}"),
            "{html}"
        );
        app.same_as_a_full_build().await;

        let uses = owner.get(&format!("{PATH}/uses")).await.expect(200).json();
        assert_eq!(uses["classes"], json!({"card": 1, "wide": 1}));
        assert_eq!(uses["names"]["--site-c-sand"], 1);
        // A page saved to start others from wears them too.
        let kept = json!({"page": page, "name": "Offer"});
        let all = format!("/sites/{SITE}/page-templates");
        owner.post(&all, kept).await.expect(201);
        let both = owner.get(&format!("{PATH}/uses")).await.expect(200).json();
        assert_eq!(both["classes"], json!({"card": 2, "wide": 2}));
        let place = owner
            .get(&format!("{PATH}/uses?class=card"))
            .await
            .expect(200)
            .json();
        assert_eq!(place["places"][0]["id"], page.as_str());
        assert_eq!(place["places"][0]["live"], true);
        let gone = json!({"revision": saved["revision"], "own": {"colors": own["colors"]}});
        assert_eq!(
            owner.put(PATH, gone).await.expect(409).json()["error"],
            "in_use"
        );
        // The editor finds it when it opens the page again.
        let open = owner.get(&format!("/pages/{page}")).await.json();
        let worn = open["root"].to_string();
        assert!(worn.contains(r#""classes":""#), "{worn}");
        // A new name changes nothing else.
        let mut renamed = own.clone();
        renamed["classes"][0]["name"] = json!("Box with a frame");
        // Neither does another name for one that every site has.
        renamed["radius"] = json!([{"id": "s", "name": "A little round"}]);
        let after = owner
            .put(PATH, json!({"revision": saved["revision"], "own": renamed}))
            .await
            .expect(200)
            .json();
        let round = find(&after["radius"], "s");
        assert_eq!(round["name"], "A little round");
        assert_eq!(round["value"], find(&saved["radius"], "s")["value"]);
        app.rebuilt(0).await;
        assert_eq!(std::fs::read_to_string(&public).unwrap(), html);
    }

    #[tokio::test]
    async fn dark_mode_brings_its_script_and_policy_only_when_visitors_choose() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let page = app.page("offer").await;
        owner
            .post(&format!("/pages/{page}/publish"), json!({}))
            .await
            .expect(200);
        let look = format!("/sites/{SITE}/appearance");
        let public = app.state.public_dir.join("offer/index.html");
        let headers = || std::fs::read_to_string(app.state.public_dir.join("_headers")).unwrap();
        let mut doc = owner.get(&look).await.json();
        doc["theme"] = json!({"font": "system", "ink": "#101010", "paper": "#fafafa"});
        for (dark, script) in [("device", false), ("choice", true)] {
            doc["own"] = json!({ "dark": dark });
            doc["header"] = json!({ "modes": true });
            doc = owner.put(&look, doc).await.expect(200).json();
            app.rebuilt(0).await;
            let html = std::fs::read_to_string(&public).unwrap();
            assert!(html.contains("light-dark(#101010,"), "{html}");
            assert_eq!(
                html.contains("<script src=\"/media/gesso/modes-"),
                script,
                "{html}"
            );
            assert_eq!(headers().contains("script-src 'self'"), script);
            let path = html.split("src=\"/media/gesso/modes-").nth(1);
            if let Some(name) = path.and_then(|rest| rest.split('"').next()) {
                let file = app
                    .state
                    .public_dir
                    .join(format!("media/gesso/modes-{name}"));
                assert!(std::fs::read_to_string(file)
                    .unwrap()
                    .contains("gesso-mode"));
                assert!(
                    html.contains("class=\"gesso-modes\""),
                    "in the header: {html}"
                );
            }
        }
        doc["own"] = json!({});
        owner.put(&look, doc).await.expect(200);
        app.rebuilt(0).await;
        let html = std::fs::read_to_string(&public).unwrap();
        assert!(
            !html.contains("modes") && !html.contains("light-dark"),
            "{html}"
        );
    }

    #[tokio::test]
    async fn colors_and_names_go_live_together_and_can_be_tried_first() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let writer = app.person("wim", "contributor").await;
        let page = app.page("offer").await;
        let look = format!("/sites/{SITE}/appearance");
        let mut doc = owner.get(&look).await.json();
        doc["theme"] =
            json!({"font": "system", "ink": "#101010", "paper": "#fafafa", "accent": null});
        doc["own"] = json!({
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc"}],
            "buttons": [{"id": "soft", "name": "Soft", "style":
                {"color": "#ffffff", "background-color": "#000000",
                 "hover:background-color": "var(--site-c-sand)"}}],
        });
        // Trying it out stores nothing.
        let path = format!("{PATH}/preview");
        let trial = json!({"page": page, "look": doc});
        writer.post(&path, trial.clone()).await.expect(403);
        let tried = owner.post(&path, trial).await.expect(200).json();
        assert_eq!(find(&tried["design"]["colors"], "sand")["value"], "#eeddcc");
        assert_eq!(tried["design"]["warnings"][0]["state"], "hover");
        assert!(tried["canvas"]
            .to_string()
            .contains("--site-c-sand:#eeddcc"));
        assert_eq!(owner.get(PATH).await.json()["own"], json!({}));
        let other = json!({"page": gesso_core::content::new_id(), "look": doc});
        owner.post(&path, other).await.expect(404);

        let saved = owner.put(&look, doc.clone()).await.expect(200).json();
        assert_eq!(saved["design"], doc["own"]);
        assert_eq!(saved["own"], Value::Null);
        assert_eq!(saved["theme"]["ink"], "#101010");

        // The same rules as for the names alone: nothing used can go, and a
        // bad value stops everything.
        let patch = json!([{"op": "insert", "parent": page, "index": 0, "node":
            {"id": "01HSTVD10BTTN0AAAAAAAAAAAA", "kind": "button", "children": [],
             "props": {"text": "Go", "href": "/x", "look": "soft"}}}]);
        let changes = format!("/sites/{SITE}/pages/{page}/changes");
        let change = json!({"keep": true, "patch": patch});
        owner.post(&changes, change).await.expect(201);
        let mut next = saved.clone();
        next["own"] = json!({});
        let refused = owner.put(&look, next.clone()).await.expect(409).json();
        assert_eq!(refused["error"], "in_use");
        next["own"] = json!({"colors": [{"id": "sand", "name": "Sand", "value": "red;}"}]});
        next["theme"]["ink"] = json!("#222222");
        let refused = owner.put(&look, next).await.expect(422).json();
        assert_eq!(refused["field"], "own");
        assert_eq!(owner.get(&look).await.json()["theme"]["ink"], "#101010");
    }

    #[tokio::test]
    async fn bad_values_are_named_and_weak_contrast_is_only_told() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let writer = app.person("wim", "contributor").await;
        let change = |own: Value| json!({"revision": 0, "own": own});
        let later = json!({"colors": [{"id": "sand", "name": "Sand", "value": "#ffeecc", "print": "#332211"}]});
        let refused = owner.put(PATH, change(later)).await.expect(422).json();
        assert_eq!(refused["field"], "own");
        let pale = json!({"colors": [{"id": "muted", "name": "Quiet text", "value": "#cccccc"}]});
        writer.put(PATH, change(pale.clone())).await.expect(403);
        let saved = owner.put(PATH, change(pale)).await.expect(200).json();
        assert_eq!(saved["warnings"][0]["name"], "Quiet text");
        assert_eq!(find(&saved["colors"], "muted")["changed"], true);
    }
}
