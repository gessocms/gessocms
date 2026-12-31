//! What stands around the pages of a site in its other languages.
//!
//! The menu of a translation follows the one of the main language: the same
//! entries, with the names and addresses that the pages have there, and without
//! those that nobody has translated. Somebody who wants another menu there makes
//! one, and it stays as it is. The button of the header and the text of the
//! footer work the same way.

use super::menu::MENU;
use super::{
    commit, front_frame, is_offline, label, lines_of, load_in, load_site, menu, menu_link,
    page_slug, stale, write_in, Appearance, HeaderButton, MenuEntry, MAX_FOOTER_TEXT, MAX_LINKS,
};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::reviews::{AtOnce, By, Face, On};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::address;
use gesso_core::languages::Languages;
use gesso_core::roles::Permission;
use gesso_db::translations::{self, Place};
use gesso_db::DbError;
use gesso_render::SiteShell;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap, HashSet};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/sites/{site_id}/menu/{lang}", get(read).put(save))
}

/// What a site says itself in one of its languages. What is absent follows the
/// main language.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Saying {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<MenuEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) button: Option<HeaderButton>,
    /// Text of the footer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footer: Option<String>,
}

impl Saying {
    pub(super) fn problem(&self) -> Option<(String, &'static str)> {
        let links = self.links.as_deref().unwrap_or_default();
        if links.len() > MAX_LINKS {
            return Some(("links".into(), "A menu can have at most 40 entries."));
        }
        for (i, link) in links.iter().enumerate() {
            if let Some(why) = link.problem(i == 0) {
                return Some((format!("links.{i}"), why));
            }
        }
        if let Some(button) = &self.button {
            if !label(&button.label) {
                return Some((
                    "button.label".into(),
                    "Give this entry a name of at most 60 characters.",
                ));
            }
            if !(super::address(&button.href) || super::mail_or_phone(&button.href)) {
                return Some((
                    "button.href".into(),
                    "Choose a page, or enter an address that starts with https://.",
                ));
            }
        }
        let footer = self.footer.as_deref().unwrap_or_default();
        (footer.chars().count() > MAX_FOOTER_TEXT)
            .then(|| ("footer".into(), "The text of the footer is too long."))
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The pages of a language by the path that they have in the main one.
#[derive(Debug, Default)]
pub(crate) struct Same(HashMap<String, (String, String)>);

impl Same {
    /// `places` are those of whole groups, in the order of the groups. `waiting`
    /// are the originals that are not among them, by group: the menu leads to a
    /// page in `lang` as soon as visitors can open that page itself.
    pub(crate) fn of(
        languages: &Languages,
        lang: &str,
        places: &[Place],
        waiting: &HashMap<String, String>,
    ) -> Self {
        let mut out = HashMap::new();
        for group in places.chunk_by(|a, b| a.group_id == b.group_id) {
            let find = |lang: &str| group.iter().find(|place| place.lang == lang);
            let Some(own) = find(lang) else {
                continue;
            };
            let main = find(languages.main());
            let waits = || waiting.get(&group.first()?.group_id);
            let path = main.map(|main| &main.path).or_else(waits);
            // The menu says where visitors find a page, not where its draft is.
            let live = main.and_then(|main| main.live.as_ref());
            for path in path.into_iter().chain(live) {
                let to = (own.path.clone(), own.title.clone());
                out.entry(path.clone()).or_insert(to);
            }
        }
        Self(out)
    }

    /// Among the drafts, for these paths of the main language and no others.
    pub(crate) async fn at(
        conn: &mut SqliteConnection,
        (languages, lang): (&Languages, &str),
        site: &str,
        paths: &BTreeSet<String>,
    ) -> Result<Self, DbError> {
        let places = translations::places_at_in(conn, site, true, paths, &[]).await?;
        Ok(Self::of(languages, lang, &places, &HashMap::new()))
    }

    /// Where the same page is, and what it is called there.
    pub(crate) fn find(&self, path: &str) -> Option<(&str, &str)> {
        let (path, title) = self.0.get(path)?;
        Some((path, title))
    }

    /// An entry that leads there. An address of another site stays.
    fn entry(&self, label: &str, href: &str) -> Option<(String, String)> {
        let Some(slug) = page_slug(href) else {
            return Some((label.to_owned(), href.to_owned()));
        };
        let (path, title) = self.find(slug)?;
        let behind = href.find(['#', '?']).map_or("", |at| &href[at..]);
        let label = match MenuEntry::label(title) {
            title if title.is_empty() => label.to_owned(),
            title => title,
        };
        Some((label, format!("{}{behind}", address::url_path(path))))
    }
}

impl Appearance {
    /// Its languages that say something themselves.
    pub(crate) fn saying(&self, lang: &str) -> Option<&Saying> {
        self.languages.as_ref()?.get(lang)
    }

    /// Paths that the menu and the button of the main language lead to.
    pub(crate) fn addresses(&self) -> BTreeSet<String> {
        self.leads_to().map(str::to_owned).collect()
    }

    /// Paths that the menus of the other languages lead to.
    pub(crate) fn others_lead_to(&self) -> impl Iterator<Item = &str> {
        let all = self.languages.iter().flat_map(|all| all.values());
        all.flat_map(|own| {
            let links = own.links.iter().flatten().map(|link| link.href.as_str());
            links.chain(own.button.as_ref().map(|button| button.href.as_str()))
        })
        .filter_map(page_slug)
    }

    /// The menu in `lang`.
    pub(crate) fn links_in(&self, lang: &str, same: &Same) -> Vec<MenuEntry> {
        if let Some(own) = self.saying(lang).and_then(|own| own.links.as_ref()) {
            return own.clone();
        }
        let mut out: Vec<MenuEntry> = Vec::new();
        let mut top = false;
        for link in &self.links {
            let found = same.entry(&link.label, &link.href);
            if link.depth == 0 {
                top = found.is_some();
            }
            if let Some((label, href)) = found {
                // The one above it may be gone.
                let depth = if top { link.depth } else { 0 };
                out.push(MenuEntry { label, href, depth });
            }
        }
        out
    }

    fn button_in(&self, lang: &str, same: &Same) -> Option<HeaderButton> {
        let main = self.header.as_ref()?.button.as_ref()?;
        let own = self.saying(lang).and_then(|own| own.button.clone());
        own.or_else(|| {
            let (label, href) = same.entry(&main.label, &main.href)?;
            Some(HeaderButton { label, href })
        })
    }

    /// [`Appearance::shell`] around the pages in `lang`.
    pub(crate) fn shell_in(&self, lang: &str, same: &Same, offline: &HashSet<String>) -> SiteShell {
        let mut shell = self.shell(offline);
        if !self.is_current() {
            return shell;
        }
        shell.menu = menu(&self.links_in(lang, same), offline);
        if let Some(header) = &mut shell.header {
            header.action = self
                .button_in(lang, same)
                .filter(|button| !is_offline(&button.href, offline))
                .map(|button| menu_link(&button.label, &button.href));
        }
        let own = self.saying(lang).and_then(|own| own.footer.as_ref());
        if let Some((footer, text)) = shell.footer.as_mut().zip(own) {
            footer.text.clone_from(text);
        }
        shell
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    revision: u32,
    #[serde(default)]
    links: Option<Vec<MenuEntry>>,
    #[serde(default)]
    button: Option<HeaderButton>,
    #[serde(default)]
    footer: Option<String>,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 128 * 1024;
    fn validate(&self) -> Res<()> {
        let own = Saying {
            links: self.links.clone(),
            button: self.button.clone(),
            footer: self.footer.clone(),
        };
        match own.problem() {
            Some((field, why)) => Err(Fail::field(field, why)),
            None => Ok(()),
        }
    }
}

/// The language, as the site spells it, if it is not the main one.
async fn other(conn: &mut SqliteConnection, site: &str, lang: &str) -> Res<(Languages, String)> {
    let all = translations::languages_in(conn, site).await?;
    let found = all.find(lang).filter(|found| *found != all.main());
    let found = found.map(str::to_owned);
    Ok((all, found.ok_or_else(ApiError::not_found)?))
}

/// Whether the header leads to the other languages. Absent on a site without a
/// header, or with one that is a shared part: that has blocks for it.
pub(crate) async fn linked_in(conn: &mut SqliteConnection, site: &str) -> Res<Option<bool>> {
    let doc = load_in(conn, site).await?;
    let own = doc.around.as_ref().is_some_and(|at| !at.header.is_empty());
    let header = doc.header.as_ref().filter(|header| header.show);
    let header = header.filter(|_| doc.is_current() && !own);
    Ok(header.map(|header| header.languages))
}

/// Lead to the other languages from the header, if it does not. Visitors see a
/// link once something is online in that language.
pub(crate) async fn link_in(conn: &mut SqliteConnection, actor: Actor<'_>, site: &str) -> Res<()> {
    match linked_in(conn, site).await? {
        Some(true) => return Ok(()),
        Some(false) => {}
        None => {
            let message = "The header of this site has no place for them.";
            return Err(Fail::field("languages", message));
        }
    }
    let mut doc = load_in(conn, site).await?;
    if let Some(header) = &mut doc.header {
        header.languages = true;
    }
    write_in(conn, actor, site, doc).await?;
    Ok(())
}

async fn answer(s: &AppState, doc: &Appearance, site: &str, lang: &str) -> Res<Json<Value>> {
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    let (all, lang) = other(&mut conn, site, lang).await?;
    let same = Same::at(&mut conn, (&all, &lang), site, &doc.addresses()).await?;
    let own = doc.saying(&lang).cloned().unwrap_or_default();
    let footer = doc.footer.as_ref().filter(|footer| footer.show);
    Ok(Json(json!({
        "revision": doc.revision,
        "own": own,
        // What is there while nobody says it otherwise.
        "links": doc.links_in(&lang, &same),
        "button": doc.button_in(&lang, &same),
        "footer": own.footer.clone().or_else(|| footer.map(|footer| footer.text.clone())),
        "original": {
            "links": doc.links,
            "button": doc.header.as_ref().and_then(|header| header.button.as_ref()),
            "footer": footer.map(|footer| &footer.text),
        },
    })))
}

async fn read(
    State(s): State<AppState>,
    Path((site, lang)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let doc = load_site(&s, &site).await?;
    answer(&s, &doc, &site, &lang).await
}

async fn save(
    State(s): State<AppState>,
    Path((site, lang)): Path<(String, String)>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(change): Wire<Change>,
) -> Res<Json<Value>> {
    user.require(MENU)?;
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    let (_, lang) = other(&mut conn, &site, &lang).await?;
    drop(conn);
    let mut doc = load_site(&s, &site).await?;
    if doc.revision != change.revision {
        return Err(stale());
    }
    doc.say(&lang, change);
    let (doc, owed) = commit(&s, &user, ip, Some(&bypass), &site, doc).await?;
    owed.pay().await;
    answer(&s, &doc, &site, &lang).await
}

impl Appearance {
    fn say(&mut self, lang: &str, change: Change) {
        let own = Saying {
            links: change.links,
            button: change.button,
            footer: change.footer,
        };
        let mut all = self.languages.take().unwrap_or_default();
        match own.is_empty() {
            true => drop(all.remove(lang)),
            false => drop(all.insert(lang.to_owned(), own)),
        }
        self.languages = Some(all);
    }
}

/// The menu, the button and the footer in one language, for a request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Words {
    lang: String,
    words: Change,
}

impl WireBody for Words {
    const MAX_BYTES: usize = Change::MAX_BYTES + 256;

    fn validate(&self) -> Res<()> {
        self.words.validate()
    }
}

impl AtOnce for Words {
    const NEEDS: Permission = MENU;

    fn target(&self, site: &str, _: Option<&str>) -> Option<String> {
        Some(site.to_owned())
    }

    fn replaces(&self, other: &Self) -> bool {
        self.lang == other.lang
    }

    /// What visitors read there, also where nobody has said it for this
    /// language. It says nothing about the colors: whoever changes those
    /// meanwhile is not in the way.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let all = translations::languages_in(conn, on.site).await?;
        let lang = all.find(&self.lang).filter(|lang| *lang != all.main());
        let Some(lang) = lang else {
            return Ok(None);
        };
        let doc = load_in(conn, on.site).await?;
        let same = Same::at(conn, (&all, lang), on.site, &doc.addresses()).await?;
        let own = doc.saying(lang).cloned().unwrap_or_default();
        let footer = doc.footer.as_ref().filter(|footer| footer.show);
        let button = doc.button_in(lang, &same);
        let button = button.map(|button| format!("{} ({})", button.label, button.href));
        let title = format!("Change the menu in {}", all.name(lang));
        let shown = json!({
            "links": lines_of(&doc.links_in(lang, &same)),
            "button": button,
            "footer": own.footer.clone().or_else(|| footer.map(|footer| footer.text.clone())),
        });
        Ok(Some(Face::new(title, shown).on(json!(own))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let (_, lang) = other(conn, on.site, &self.lang).await?;
        let mut doc = load_in(conn, on.site).await?;
        doc.say(&lang, self.words);
        write_in(conn, by.actor, on.site, doc).await.map(drop)
    }

    /// A page in that language. Without one online, nobody sees these words yet,
    /// and any other page would look as if nothing changed.
    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let all = translations::languages_in(conn, on.site).await?;
        let folder = all.folder(&self.lang).unwrap_or_default();
        let online: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ? AND page_kind = 'page'
                AND published_at IS NOT NULL AND deleted_at IS NULL AND published_slug = ?)",
        )
        .bind(on.site)
        .bind(&folder)
        .fetch_one(&mut *conn)
        .await
        .map_err(DbError::from)?;
        match online {
            true => Ok(front_frame(conn, on.site, &folder, id).await?),
            false => Ok(Value::Null),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As in the main language, whose button is the start for this one.
    #[test]
    fn the_button_of_a_language_leads_where_a_button_can_lead() {
        let problem = |href: &str| {
            let button = Some(HeaderButton {
                label: "Ligue".into(),
                href: href.into(),
            });
            let own = Saying {
                button,
                ..Saying::default()
            };
            own.problem().map(|(field, _)| field)
        };
        for href in [
            "/pt/contato",
            "https://a.example/",
            "mailto:a@b.example",
            "tel:+351222",
        ] {
            assert_eq!(problem(href), None, "{href}");
        }
        for href in [
            "contato",
            "http://a.example/",
            "javascript:alert(1)",
            "tel:+351 222",
        ] {
            assert_eq!(problem(href).as_deref(), Some("button.href"), "{href}");
        }
    }
}
