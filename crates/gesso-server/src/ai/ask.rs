//! Asking the AI of the editor, with the person's own key.
//!
//! One address takes every kind of question. The answer is a line of JSON for
//! each thing that happens: `text` while the model writes, `again` when it is
//! asked a second time, and at the end `done` or `error`, with the tokens that
//! were `used`. A browser that closes the connection ends the question.
//!
//! The model has no tools. It answers with words, or with edits that go through
//! the checks of [`crate::suggest`] and wait for the person. So text on a page,
//! whatever it asks for, can only change what a suggestion says. It cannot
//! carry anything out of the site either: an address of another website that
//! neither the person nor the text named is refused, see [`strange`].

use super::prompt::{self, Form, How, Said, Words};
use super::provider::{self, Picture, Provider, ProviderError, Turn, Used};
use super::routes::{check_id, open_key, token_ok, PROPOSAL_CAP_MESSAGE};
use super::team::WHOSE;
use crate::auth::AuthUser;
use crate::content::own;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::media::{self, sniff::Kind};
use crate::suggest::change::{self, Done, Edits, New, Who, MAX_NOTE};
use crate::suggest::decide::{self, Which};
use crate::suggest::names::Names;
use crate::suggest::outline::{quoted, View};
use crate::suggest::read::{self, Read};
use crate::suggest::refs::Refs;
use crate::suggest::refusal::{Code, Problem, Refusal};
use crate::suggest::{address, told, value};
use crate::{appearance, publish};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use gesso_core::blocks::Looks;
use gesso_core::changes::Patch;
use gesso_core::content::{FieldType, Page, PageSummary, Target};
use gesso_core::design::{Design, Group};
use gesso_core::local::is_blank;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::ai::{self, Credential, NewPrompt, Use};
use gesso_db::ai_team::{self, Full, Terms};
use gesso_db::changes::Change;
use gesso_db::targets::Doc;
use gesso_db::{
    audit, change_sets, collections, own_roles, pages, revisions, sites, targets, DbError,
};
use gesso_render::{to_markdown, Form as Markdown};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::borrow::Cow;
use std::collections::HashMap;
use std::convert::Infallible;
use tokio::sync::mpsc::{self, Sender};
use tokio_stream::{wrappers::ReceiverStream, StreamExt};
use zeroize::Zeroizing;

/// What the activity list calls the AI of the editor.
const APP: &str = "AI";
/// Most edits in one answer.
const MAX_EDITS: i64 = 100;
/// Most bytes of a text that somebody wants changed.
const MAX_TEXT: usize = 48 * 1024;
/// Most texts of one page that are translated at once.
const MAX_TEXTS: usize = 60;
/// Most bytes of a tone, a language or a title.
const MAX_SHORT: usize = 200;
/// Most characters that a picture is described with.
const MAX_ALT: usize = 400;
/// Most bytes about what changed on a page.
const MAX_CHANGES: usize = 24 * 1024;
/// Pages and pictures that a model hears of.
const MAX_PAGES: i64 = 60;
const MAX_PICTURES: i64 = 30;
/// Wide enough to see what a picture shows.
const PICTURE_WIDTH: i64 = 480;
const MAX_PICTURE: i64 = 4 * 1024 * 1024;

const NO_KEY: &str = "Enter the key of an AI provider in the AI settings first.";
const EACH_FULL: &str = "You have asked as many questions this month as the team's AI key allows for one person. A key of your own has no such limit.";
const ALL_FULL: &str = "The team has asked as many questions this month as its AI key allows. A key of your own has no such limit.";
const SLOWER: &str = "That was a lot of questions within a minute. Wait a moment and ask again.";
const NO_EDITS: &str = "The AI answered something that is no edit.";
const NO_TEXTS: &str = "The AI answered something that is no translation.";
const NO_DRAFT: &str = "The AI answered something that is no draft.";
const STOPPING: &str = "The server is starting again. Nothing was changed. Ask again in a minute.";
const NOTHING_TO_DO: &str = "The AI found nothing to change.";
const NO_WORDS: &str = "The AI answered nothing.";
const DID_NOT_FIT: &str = "The answer of the AI does not fit. Nothing was changed.";
const ONLY_THIS_PAGE: &str = "It may only change the blocks of the page that is open.";
const NO_PICTURE: &str = "Only a picture can be described.";
const LARGE_PICTURE: &str = "This picture is too large to send. Describe it yourself.";
const SAME: &str = "Nothing on it has changed since it was published.";
const LONG_PICTURE: &str =
    "The description is too long. One sentence of at most 150 characters is needed.";
const NOT_JSON: &str = "It is not one JSON object in the form that was described.";

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Ask {
    /// Change the page that is open, or the block that is selected on it.
    Edit {
        page: String,
        prompt: String,
        #[serde(default)]
        selection: Option<String>,
    },
    /// Write a text, or change one. Nothing is stored: the editor puts it in.
    Text {
        how: How,
        form: Form,
        #[serde(default)]
        text: String,
        /// Title of the page or post.
        #[serde(default)]
        about: String,
        /// The tone or the language.
        #[serde(default)]
        to: String,
        #[serde(default)]
        prompt: String,
    },
    /// Translate several texts of a page or post. Nothing is stored either.
    Texts {
        #[serde(default)]
        about: String,
        /// The language.
        to: String,
        texts: Vec<Piece>,
    },
    Picture {
        media: String,
    },
    /// What a draft changes, for whoever approves it.
    Summary {
        #[serde(default)]
        page: Option<String>,
        #[serde(default)]
        item: Option<String>,
    },
    /// A new page, as a draft.
    Page {
        prompt: String,
    },
    /// A new entry of a collection, as a draft.
    Entry {
        collection: String,
        prompt: String,
    },
}

/// One of the texts of [`Ask::Texts`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Piece {
    text: String,
    /// It is HTML.
    #[serde(default)]
    rich: bool,
}

fn said(name: &'static str, text: &str, most: usize) -> Res<()> {
    match text.trim() {
        "" => Err(Fail::field(name, "required")),
        text if text.len() > most => Err(Fail::field(name, "too long")),
        _ => Ok(()),
    }
}

impl WireBody for Ask {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        let id = |name: &'static str, id: &str| match token_ok(id) {
            true => Ok(()),
            false => Err(Fail::field(name, "invalid id")),
        };
        match self {
            Self::Edit {
                page,
                prompt,
                selection,
            } => {
                id("page", page)?;
                said("prompt", prompt, prompt::MAX_INSTRUCTION)?;
                match selection.as_deref().filter(|id| !id.is_empty()) {
                    Some(selection) => id("selection", selection),
                    None => Ok(()),
                }
            }
            Self::Text {
                how,
                text,
                about,
                to,
                prompt,
                ..
            } => {
                match how {
                    How::Write => said("prompt", prompt, prompt::MAX_INSTRUCTION)?,
                    _ => said("text", text, MAX_TEXT)?,
                }
                if matches!(how, How::Tone | How::Translate) {
                    said("to", to, MAX_SHORT)?;
                }
                let long = [
                    ("text", text, MAX_TEXT),
                    ("prompt", prompt, prompt::MAX_INSTRUCTION),
                    ("about", about, MAX_SHORT * 4),
                    ("to", to, MAX_SHORT),
                ];
                match long.iter().find(|(_, text, most)| text.len() > *most) {
                    Some((name, ..)) => Err(Fail::field(*name, "too long")),
                    None => Ok(()),
                }
            }
            Self::Texts { about, to, texts } => {
                said("to", to, MAX_SHORT)?;
                if about.len() > MAX_SHORT * 4 {
                    return Err(Fail::field("about", "too long"));
                }
                if texts.is_empty() || texts.len() > MAX_TEXTS {
                    return Err(Fail::field("texts", "must be from 1 to 60 texts"));
                }
                let whole = texts.iter().map(|piece| piece.text.len()).sum::<usize>();
                match whole > MAX_TEXT || texts.iter().any(|piece| piece.text.trim().is_empty()) {
                    true => Err(Fail::field("texts", "too long")),
                    false => Ok(()),
                }
            }
            Self::Picture { media } => id("media", media),
            Self::Summary { page, item } => match (page, item) {
                (Some(page), None) => id("page", page),
                (None, Some(item)) => id("item", item),
                _ => Err(Fail::field("page", "required")),
            },
            Self::Page { prompt } => said("prompt", prompt, prompt::MAX_INSTRUCTION),
            Self::Entry { collection, prompt } => {
                id("collection", collection)?;
                said("prompt", prompt, prompt::MAX_INSTRUCTION)
            }
        }
    }
}

/// A question for the model.
struct Question {
    system: Cow<'static, str>,
    user: String,
    picture: Option<Picture>,
    /// The answer is one JSON object, not words.
    json: bool,
    /// Everything that the person wrote or can see: the only source of
    /// addresses of other websites.
    known: String,
    /// What was read, for [`Edits::rev`].
    rev: Map<String, Value>,
}

/// The answer to it did not come, or is of no use.
enum Stop {
    /// Nobody waits any more.
    Gone,
    Provider(ProviderError),
    /// What was wrong with it. The model hears it once.
    Unfit(Refusal),
    /// For the person only. Another answer would not help.
    Said(&'static str, String),
    Broken(DbError),
}

impl From<ProviderError> for Stop {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

impl From<Problem> for Stop {
    fn from(problem: Problem) -> Self {
        match problem {
            // The page changed while the model wrote: the model cannot help it.
            Problem::Refused(refusal) if refusal.code == Code::ChangedSince => {
                Self::Said("changed", refusal.plain())
            }
            Problem::Refused(refusal) => Self::Unfit(refusal),
            Problem::Broken(error) => Self::Broken(error),
        }
    }
}

impl From<DbError> for Stop {
    fn from(error: DbError) -> Self {
        Self::Broken(error)
    }
}

impl Stop {
    fn told(self) -> Value {
        let mut detail = None;
        let (code, message) = match self {
            Self::Gone => ("gone", String::new()),
            Self::Provider(error) => (error.code(), error.message().to_owned()),
            // What was wrong is said to the model. A person can do nothing about it.
            Self::Unfit(refusal) => {
                detail = Some(refusal.plain());
                ("unfit", DID_NOT_FIT.to_owned())
            }
            Self::Said(code, message) => (code, message),
            Self::Broken(error) => ("server", ApiError::from(error).message().to_owned()),
        };
        match detail {
            Some(detail) => json!({ "code": code, "message": message, "detail": detail }),
            None => json!({ "code": code, "message": message }),
        }
    }
}

/// Whoever asks, and with what.
struct Asking {
    state: AppState,
    user: AuthUser,
    ip: String,
    site: String,
    ask: Ask,
    question: Question,
    stored: Credential,
    /// The key is the one of the team.
    of_team: bool,
    provider: Provider,
    key: Zeroizing<String>,
}

/// Take one question from what the team's key allows this month.
async fn take(state: &AppState, user: &AuthUser, terms: &Terms) -> Res<()> {
    let mut tx = user.begin(&state.pool).await?;
    let full = ai_team::take_in(&mut tx, &user.0.user_id, terms).await?;
    tx.commit().await.map_err(DbError::from)?;
    let message = match full {
        None => return Ok(()),
        Some(Full::Each) => EACH_FULL,
        Some(Full::All) => ALL_FULL,
    };
    let body = json!({ "error": "validation", "code": "team_limit", "message": message });
    Err(Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body)))
}

/// Whether what it is about is in the part of the site that they work on.
async fn check_inside(state: &AppState, user: &AuthUser, ask: &Ask) -> Res<()> {
    let reach = user.0.reach();
    if !reach.is_limited() {
        return Ok(());
    }
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let target = match ask {
        Ask::Edit { page, .. } => Target::page(page),
        Ask::Summary { page, item } => match (page, item) {
            (Some(page), _) => Target::page(page),
            (_, item) => Target::item(item.as_deref().unwrap_or_default()),
        },
        Ask::Entry { collection, .. } if !reach.has_collection(collection) => {
            return Err(ApiError::outside().into())
        }
        Ask::Page { .. } if reach.folder().is_none() => return Err(ApiError::outside().into()),
        _ => return Ok(()),
    };
    match own_roles::has_in(&mut conn, &reach, &target).await? {
        true => Ok(()),
        false => Err(ApiError::outside().into()),
    }
}

pub(super) async fn ask(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(ask): Wire<Ask>,
) -> Res<Response> {
    let me = user.0.user_id.clone();
    check_id(&site)?;
    check_inside(&state, &user, &ask).await?;
    // Their own key comes first.
    let own = ai::get_credential(&state.pool, &me).await?;
    let (stored, team) = match own {
        Some(own) => (Some(own), None),
        None => {
            let team = ai_team::open_for(&state.pool, &user.0).await?;
            let team = team.map(|team| (team.key, team.terms));
            team.unzip()
        }
    };
    let stored = stored.ok_or_else(|| {
        let body = json!({ "error": "validation", "code": "no_key", "message": NO_KEY });
        Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
    })?;
    if !state.ai_limit.allow(&me) {
        return Err(ApiError::too_many(SLOWER).into());
    }
    let provider = Provider::parse(&stored.provider).ok_or_else(ApiError::internal)?;
    let whose = if team.is_some() { WHOSE } else { &me };
    // Before anything is read: a wrong secret is said first.
    let key = Zeroizing::new(open_key(&state, whose, provider, &stored)?);
    let question = question(&state, &user, &site, &ask).await;
    let question = match question {
        Ok(question) => question,
        Err(Stop::Broken(error)) => return Err(error.into()),
        Err(stop) => {
            let mut body = stop.told();
            body["error"] = json!("validation");
            return Err(Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body)));
        }
    };
    if let Some(terms) = &team {
        take(&state, &user, terms).await?;
    }
    let asking = Asking {
        state,
        user,
        ip: ip.to_string(),
        site,
        ask,
        question,
        stored,
        of_team: team.is_some(),
        provider,
        key,
    };
    let (tell, told) = mpsc::channel(8);
    tokio::spawn(asking.run(tell));
    let lines = ReceiverStream::new(told).map(|line: Value| {
        let mut line = line.to_string();
        line.push('\n');
        Ok::<_, Infallible>(Bytes::from(line))
    });
    let mut answer = Body::from_stream(lines).into_response();
    let headers = answer.headers_mut();
    let kind = HeaderValue::from_static("application/x-ndjson");
    headers.insert(header::CONTENT_TYPE, kind);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // A server in front would hold the words back until there are many.
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(answer)
}

/// Everything that is read before the model is asked. No transaction is open
/// while it writes.
async fn question(
    state: &AppState,
    user: &AuthUser,
    site_id: &str,
    ask: &Ask,
) -> Result<Question, Stop> {
    if let Ask::Edit { page, .. } = ask {
        let page = Target::page(page);
        if gesso_db::changes::proposed_cap_reached(&state.pool, site_id, &page).await? {
            return Err(Stop::Said("limit", PROPOSAL_CAP_MESSAGE.to_owned()));
        }
    }
    // One moment of the site, whatever people do meanwhile.
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let site = sites::get_in(&mut tx, site_id).await?;
    let site = site.ok_or(DbError::NotFound)?;
    let language = publish::language(&site);
    let design = user.can(Permission::Design);
    let words = |system: String, user: String, known: String| Question {
        system: Cow::Owned(system),
        user,
        picture: None,
        json: false,
        known,
        rev: Map::new(),
    };
    Ok(match ask {
        Ask::Edit {
            page,
            prompt,
            selection,
        } => {
            let target = Target::page(page);
            let doc = Doc::get_in_site(&mut tx, site_id, &target).await?;
            let doc = doc.ok_or(DbError::NotFound)?;
            let mut names = Names::load(&mut tx, site_id).await?;
            let address = address::of(&mut tx, &doc).await?;
            let revision = revisions::current_in(&mut tx, &target).await?;
            let read = |at, view| Read {
                at,
                view,
                live: false,
            };
            let page = read::read(&mut tx, &mut names, read(&address, View::Outline)).await?;
            let selected = selection.as_deref().filter(|id| !id.is_empty());
            let node = doc.node();
            let selected = selected
                .filter(|id| gesso_core::changes::find(&node, id).is_some())
                .map(|id| format!("{address}#{}", Refs::of(&node).short(id)));
            let selected = match &selected {
                Some(at) => Some(read::read(&mut tx, &mut names, read(at, View::Design)).await?),
                None => None,
            };
            let collections = told::collections(&names.schema);
            let look = match design {
                true => look(appearance::load_in(&mut tx, site_id).await?.design()),
                false => String::new(),
            };
            let prompt = prompt.trim();
            let user = prompt::user(prompt, &page, selected.as_deref(), &collections, &look);
            Question {
                system: prompt::system(design).into(),
                known: user.clone(),
                user,
                picture: None,
                json: true,
                rev: Map::from_iter([(address, revision.into())]),
            }
        }
        Ask::Text {
            how,
            form,
            text,
            about,
            to,
            prompt,
        } => {
            let text = match form {
                Form::Rich => as_markdown(&mut tx, site_id, text).await?,
                _ => text.trim().to_owned(),
            };
            let [about, to, wish] = [about, to, prompt].map(|said| said.trim());
            let user = prompt::about_text(*how, &text, about, to, wish, &language);
            words(prompt::text(*form), user.clone(), user)
        }
        Ask::Texts { about, to, texts } => {
            let (mut plain, mut markdown) = (Map::new(), Map::new());
            for (at, piece) in texts.iter().enumerate() {
                let number = (at + 1).to_string();
                match piece.rich {
                    true => {
                        let text = as_markdown(&mut tx, site_id, &piece.text).await?;
                        markdown.insert(number, text.into());
                    }
                    false => drop(plain.insert(number, piece.text.trim().into())),
                }
            }
            let user = prompt::translate(&plain.into(), &markdown.into(), about.trim(), to.trim());
            // As in the answer, where `/` can be written in two ways.
            let known = texts.iter().map(|piece| piece.text.as_str());
            let known = known.collect::<Vec<_>>().join("\n");
            let mut asked = words(prompt::texts(), user, known);
            asked.json = true;
            asked
        }
        Ask::Picture { media } => {
            let mut asked = words(
                prompt::picture(&language),
                "What does this picture show?".to_owned(),
                String::new(),
            );
            asked.picture = Some(picture(state, &mut tx, media).await?);
            asked
        }
        Ask::Summary { page, item } => {
            let target = match (page, item) {
                (Some(page), _) => Target::page(page),
                (_, Some(item)) => Target::item(item),
                _ => return Err(DbError::NotFound.into()),
            };
            let told = changes_of(&mut tx, site_id, &target).await?;
            words(prompt::summary(&language), told, String::new())
        }
        Ask::Page { prompt } => {
            let look = match design {
                true => look(appearance::load_in(&mut tx, site_id).await?.design()),
                false => String::new(),
            };
            let schema = gesso_db::bindings::schema_in(&mut tx, site_id).await?;
            let lists = [
                (
                    "Pages that are there",
                    pages_of(&mut tx, site_id, &user.0.reach()).await?,
                ),
                ("Pictures of the library", pictures(&mut tx).await?),
                ("Collections", told::collections(&schema)),
                ("Names of the design", look),
            ];
            let user = prompt::new(prompt.trim(), &quoted(&site.name), &language, &lists);
            Question {
                system: prompt::page(design).into(),
                known: user.clone(),
                user,
                picture: None,
                json: true,
                rev: Map::new(),
            }
        }
        Ask::Entry { collection, prompt } => {
            let mut schema = gesso_db::bindings::schema_in(&mut tx, site_id).await?;
            schema
                .collections
                .retain(|shape| shape.collection.id == *collection);
            if schema.collections.is_empty() {
                return Err(DbError::NotFound.into());
            }
            let lists = [
                ("Where it goes, with its fields", told::collections(&schema)),
                (
                    "Pages that are there",
                    pages_of(&mut tx, site_id, &user.0.reach()).await?,
                ),
            ];
            let user = prompt::new(prompt.trim(), &quoted(&site.name), &language, &lists);
            let mut asked = words(prompt::entry(), user.clone(), user);
            asked.json = true;
            asked
        }
    })
}

/// Most bytes about the names of the design.
const MAX_LOOK: usize = 8 * 1024;

/// `var(--site-space-m) "Medium" 16px`, one name on a line.
fn look(design: &Design) -> String {
    let mut lines = Vec::new();
    for group in Group::ALL {
        for name in design.all_names(group) {
            let value = name.value.as_deref().unwrap_or_default();
            let variable = group.variable(&name.id);
            lines.push(format!("var({variable}) {} {value}\n", quoted(&name.name)));
        }
    }
    for (kind, family) in [
        ("look of a heading, a text or a link", Looks::Text),
        ("look of a button", Looks::Button),
        ("classes of any block", Looks::Block),
    ] {
        let looks = design.all_looks(family);
        let looks: Vec<&str> = looks.iter().map(|look| look.id.as_str()).collect();
        if !looks.is_empty() {
            lines.push(format!("{kind}: {}\n", looks.join(", ")));
        }
    }
    // The styles come first: without them nothing else says their names.
    let mut out = String::new();
    for line in lines.iter().rev() {
        if out.len() + line.len() <= MAX_LOOK {
            out.push_str(line);
        }
    }
    out
}

async fn pages_of(
    conn: &mut SqliteConnection,
    site: &str,
    reach: &Reach,
) -> Result<String, DbError> {
    if reach.is_limited() {
        let rows = pages::list_seen(conn, site, ("", ""), MAX_PAGES, reach, false).await?;
        let line = |page: &PageSummary| format!("/{} {}\n", page.slug, quoted(&page.title));
        return Ok(rows.iter().map(line).collect());
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT slug, title FROM pages
         WHERE site_id = ? AND deleted_at IS NULL AND page_kind = 'page'
         ORDER BY slug LIMIT ?",
    )
    .bind(site)
    .bind(MAX_PAGES)
    .fetch_all(conn)
    .await?;
    let lines = rows
        .iter()
        .map(|(slug, title)| format!("/{slug} {}\n", quoted(title)));
    Ok(lines.collect())
}

/// The newest pictures that somebody described: nobody can choose by the name
/// of a file.
async fn pictures(conn: &mut SqliteConnection) -> Result<String, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, alt FROM media WHERE kind = 'image' AND alt != ''
         ORDER BY created_at DESC, id LIMIT ?",
    )
    .bind(MAX_PICTURES)
    .fetch_all(&mut *conn)
    .await?;
    let mut names = Names::default();
    let all: Vec<String> = rows.iter().map(|(id, _)| format!("/media/{id}.")).collect();
    names.learn(conn, &all.join(" ")).await?;
    let lines = rows.iter().filter_map(|(id, alt)| {
        let file = names.file(id)?;
        Some(format!("{} {}\n", file.address, quoted(alt)))
    });
    Ok(lines.collect())
}

/// What the editor holds, as a model reads it.
async fn as_markdown(
    conn: &mut SqliteConnection,
    site: &str,
    html: &str,
) -> Result<String, DbError> {
    let html = gesso_render::sanitize_rich_text(html);
    let mut names = Names::load(conn, site).await?;
    names.learn(conn, &html).await?;
    let name = |path: &str| names.file_at(path).map(|file| file.address.clone());
    Ok(to_markdown(&html, Markdown::Text, &name))
}

async fn picture(state: &AppState, conn: &mut SqliteConnection, id: &str) -> Result<Picture, Stop> {
    let row = gesso_db::media::get_in(conn, id).await?;
    let row = row.ok_or(DbError::NotFound)?;
    let no = || Stop::Said("picture", NO_PICTURE.to_owned());
    let kind = Kind::from_ext(&row.ext).ok_or_else(no)?;
    let mime = match kind {
        Kind::Jpeg => "image/jpeg",
        Kind::Png => "image/png",
        Kind::Webp => "image/webp",
        Kind::Gif => "image/gif",
        _ => return Err(no()),
    };
    // The smallest one in which something can be seen, and no larger one.
    let variant = row.variants.iter().filter(|v| v.width >= PICTURE_WIDTH);
    let variant = variant.min_by_key(|v| v.width);
    let (width, bytes) = match variant {
        Some(small) => (u32::try_from(small.width).ok(), small.bytes),
        None => (None, row.bytes),
    };
    if bytes > MAX_PICTURE {
        return Err(Stop::Said("picture", LARGE_PICTURE.to_owned()));
    }
    let name = media::store::FileName {
        hash: row.id,
        width,
        kind,
    };
    let bytes = tokio::fs::read(name.path(&state.media.dir)).await;
    Ok(Picture {
        mime,
        bytes: bytes.map_err(|error| {
            tracing::warn!(%error, "a picture of the library cannot be read");
            Stop::Broken(DbError::NotFound)
        })?,
    })
}

/// The lines that a draft changes, as a model and a reviewer read them.
async fn changes_of(
    conn: &mut SqliteConnection,
    site: &str,
    target: &Target,
) -> Result<String, Stop> {
    let mut names = Names::load(conn, site).await?;
    let doc = Doc::get_in_site(conn, site, target).await?;
    let doc = doc.ok_or(DbError::NotFound)?;
    let at = address::of(conn, &doc).await?;
    let read = |live| Read {
        at: &at,
        view: View::Outline,
        live,
    };
    let draft = read::read(conn, &mut names, read(false)).await?;
    let live = match read::read(conn, &mut names, read(true)).await {
        Ok(live) => live,
        Err(Problem::Refused(refusal)) if refusal.code == Code::NotPublic => String::new(),
        Err(problem) => return Err(problem.into()),
    };
    let about = targets::info_in(conn, target).await?;
    let title = quoted(&about.map_or(at, |about| about.title));
    if live.is_empty() {
        let lines = body_of(&draft).map(|line| format!("+{line}\n")).collect();
        return Ok(format!(
            "{title} is new. Visitors see nothing of it yet:\n{}",
            shortened(lines)
        ));
    }
    let lines = differences(&live, &draft);
    if lines.is_empty() {
        return Err(Stop::Said("same", SAME.to_owned()));
    }
    Ok(format!("What changes on {title}:\n{}", shortened(lines)))
}

/// Without the first line, which tells the state.
fn body_of(outline: &str) -> impl Iterator<Item = &str> {
    outline.lines().skip(1)
}

fn differences(live: &str, draft: &str) -> String {
    // Each line with how often it is on the other side. A block that moved
    // changes nothing that has to be read again.
    let count = |text| {
        let mut lines: HashMap<&str, usize> = HashMap::new();
        for line in body_of(text) {
            *lines.entry(line.trim()).or_default() += 1;
        }
        lines
    };
    let only = |text, sign: char, mut other: HashMap<&str, usize>| {
        let lines = body_of(text).filter(move |line| match other.get_mut(line.trim()) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        });
        lines
            .map(|line| format!("{sign}{line}\n"))
            .collect::<String>()
    };
    only(live, '-', count(draft)) + &only(draft, '+', count(live))
}

fn shortened(mut lines: String) -> String {
    if lines.len() > MAX_CHANGES {
        let mut end = MAX_CHANGES;
        while !lines.is_char_boundary(end) {
            end -= 1;
        }
        lines.truncate(end);
        lines.push_str("\n[There is more, which is not shown here. Say so.]");
    }
    lines
}

/// The first address of another website in `answer` that is not in `known`.
/// Without this, words on a page could make a model write what else it has
/// read into the address of a link.
fn strange(answer: &str, known: &str, own: &str) -> Option<String> {
    let known = known.to_lowercase();
    let own = own.to_lowercase();
    let own = own.split_once("//").map_or("", |(_, host)| host);
    let lower = answer.to_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("//") {
        let start = from + at;
        from = start + 2;
        let end = lower[from..].find(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '|' | '`' | '\\'
                )
        });
        let end = end.map_or(lower.len(), |end| from + end);
        let address =
            lower[from..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '/', '*', '_']);
        from = end;
        // `//` that is no address: a comment, or a line of slashes.
        if !address.contains('.') && !address.contains(':') {
            continue;
        }
        let named = |text: &str| {
            text.match_indices(address).any(|(at, _)| {
                // The whole of it, not the beginning of another host. A full
                // stop after it can end a sentence.
                let after = text[at + address.len()..].trim_start_matches(['.', ':']);
                let goes_on = |c: char| c.is_alphanumeric() || matches!(c, '-' | '@');
                text[..at].ends_with("//") && !after.starts_with(goes_on)
            })
        };
        let rest = address.strip_prefix(own).filter(|_| !own.is_empty());
        let ours = rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        if !ours && !named(&known) {
            return Some(answer.get(start..end).unwrap_or(address).to_owned());
        }
    }
    None
}

impl Asking {
    async fn run(self, tell: Sender<Value>) {
        let mut used = Used::default();
        let mut asked = 0;
        let end = self.talk(&tell, &mut used, &mut asked).await;
        let now = self.count(used, asked).await;
        let mut line = match end {
            Ok((done, set)) => {
                let mut line = json!({ "done": done });
                line["used"] = now;
                // Somebody who stopped it at the last moment wants nothing of it.
                if tell.send(line).await.is_err() {
                    if let Some(set) = set {
                        self.undo(&set).await;
                    }
                }
                return;
            }
            Err(stop) => {
                if let Stop::Broken(error) = &stop {
                    tracing::error!(%error, "a question to the AI failed");
                }
                json!({ "error": stop.told() })
            }
        };
        line["used"] = now;
        let _ = tell.send(line).await;
    }

    /// The tokens of this question, and those of the month.
    async fn count(&self, used: Used, asked: i64) -> Value {
        let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX / 4);
        let add = Use {
            asked,
            read: number(used.read),
            written: number(used.written),
        };
        let month = async {
            let mut tx = self.user.begin(&self.state.pool).await?;
            let me = &self.user.0.user_id;
            let month = match self.of_team {
                // One question was taken before it was asked.
                true => {
                    let asked = add.asked - 1;
                    ai_team::use_in(&mut tx, me, Use { asked, ..add }).await?
                }
                false => ai::use_in(&mut tx, me, add).await?,
            };
            tx.commit().await?;
            Ok::<_, DbError>(month)
        };
        let month = match month.await {
            Ok(month) => month,
            Err(error) => {
                tracing::warn!(%error, "the use of a key was not counted");
                add
            }
        };
        json!({
            "read": used.read, "written": used.written,
            "month": { "asked": month.asked, "read": month.read, "written": month.written },
        })
    }

    /// Ask, and once more with what was wrong. Returns what the editor gets, and
    /// the change that holds it.
    async fn talk(
        &self,
        tell: &Sender<Value>,
        used: &mut Used,
        asked: &mut i64,
    ) -> Result<(Value, Option<String>), Stop> {
        let mut turns = vec![Turn::Asked(self.question.user.clone())];
        loop {
            let answer = self.listen(tell, &turns, used, asked).await?;
            let refusal = match self.finish(&answer).await {
                Err(Stop::Unfit(refusal)) if turns.len() == 1 => refusal,
                end => return end,
            };
            let _ = tell.send(json!({ "again": refusal.plain() })).await;
            turns.push(Turn::Said(answer));
            turns.push(Turn::Asked(prompt::again(&refusal.text())));
        }
    }

    /// Until nobody wants the answer any more, or the server stops: a model can
    /// write for a minute, and everybody would wait for that.
    async fn stopped(&self, tell: &Sender<Value>) -> Stop {
        tokio::select! {
            () = tell.closed() => Stop::Gone,
            () = self.state.leaving.going() => Stop::Said("stopping", STOPPING.to_owned()),
        }
    }

    /// One answer of the model, handed on while it is written.
    async fn listen(
        &self,
        tell: &Sender<Value>,
        turns: &[Turn],
        used: &mut Used,
        asked: &mut i64,
    ) -> Result<String, Stop> {
        let call = provider::Call {
            person: &self.user.0.user_id,
            provider: self.provider,
            key: &self.key,
            model: &self.stored.model,
            base_url: self.stored.base_url.as_deref(),
            system: &self.question.system,
            turns,
            picture: self.question.picture.as_ref(),
            json: self.question.json,
            test_base: self.state.ai_test.as_ref(),
            allow_local: self.state.allow_local_ai,
        };
        let mut talk = tokio::select! {
            biased;
            stop = self.stopped(tell) => return Err(stop),
            talk = provider::open(call) => talk?,
        };
        *asked += 1;
        let mut answer = String::new();
        let mut words = Words::default();
        let end = loop {
            let piece = tokio::select! {
                biased;
                stop = self.stopped(tell) => break Err(stop),
                piece = talk.next() => piece,
            };
            let piece = match piece {
                Ok(Some(piece)) => piece,
                Ok(None) => break Ok(()),
                Err(error) => break Err(error.into()),
            };
            answer.push_str(&piece);
            let shown = match self.question.json {
                true => words.read(&piece),
                false => piece,
            };
            if !shown.is_empty() {
                tokio::select! {
                    stop = self.stopped(tell) => break Err(stop),
                    _ = tell.send(json!({ "text": shown })) => {}
                }
            }
        };
        used.read += talk.used.read;
        used.written += talk.used.written;
        end.map(|()| answer)
    }

    fn who(&self) -> Who<'_> {
        Who {
            user: &self.user,
            app: APP,
            connection: None,
            person: false,
            ip: Some(&self.ip),
        }
    }

    /// Check an answer, and store what it is about.
    async fn finish(&self, answer: &str) -> Result<(Value, Option<String>), Stop> {
        if answer.trim().is_empty() {
            return Err(Stop::Said("empty", NO_WORDS.to_owned()));
        }
        if let Some(address) = strange(answer, &self.question.known, &self.state.origin) {
            let what = format!(
                "The address {} was not given by the person, and is not on the page.",
                quoted(&address)
            );
            let next = "Leave it out, or write in square brackets what belongs there.";
            return Err(Stop::Unfit(
                Refusal::new(Code::ValueRefused, what).next(next),
            ));
        }
        let unfit = |what: &str| Stop::Unfit(Refusal::new(Code::ValueRefused, what));
        match &self.ask {
            Ask::Edit { page, prompt, .. } => {
                let said = prompt::read(answer).ok_or_else(|| unfit(NO_EDITS).because())?;
                if said.edits.is_empty() {
                    let why = said.note.filter(|note| !note.trim().is_empty());
                    let why = why.map(|note| format!("{NOTHING_TO_DO} {note}"));
                    return Err(Stop::Said("same", why.unwrap_or(NOTHING_TO_DO.into())));
                }
                self.edited(page, prompt.trim(), &said).await
            }
            Ask::Text { form, text, .. } => {
                let done = match form {
                    Form::Rich => json!({ "html": self.rich(text, answer).await? }),
                    Form::Plain => json!({ "text": bare(answer) }),
                    Form::Line => {
                        let line = bare(answer);
                        if line.contains('\n') {
                            return Err(unfit("It has more than one line. Only one fits."));
                        }
                        json!({ "text": line })
                    }
                };
                Ok((done, None))
            }
            Ask::Texts { texts, .. } => {
                let said = prompt::object(answer).ok_or_else(|| unfit(NO_TEXTS).because())?;
                let mut out = Vec::with_capacity(texts.len());
                for (at, piece) in texts.iter().enumerate() {
                    let number = at + 1;
                    let text = said.get(&number.to_string()).and_then(Value::as_str);
                    let text = text.map(str::trim).filter(|text| !text.is_empty());
                    let text = text.ok_or_else(|| unfit(&format!("Text {number} is missing.")))?;
                    out.push(match piece.rich {
                        true => self.rich(&piece.text, text).await?,
                        false if text.contains('\n') && !piece.text.trim().contains('\n') => {
                            return Err(unfit(&format!(
                                "Text {number} has more than one line. Only one fits."
                            )));
                        }
                        false => text.to_owned(),
                    });
                }
                Ok((json!({ "texts": out }), None))
            }
            Ask::Picture { .. } => {
                let line = bare(answer)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                match line.chars().count() > MAX_ALT {
                    true => Err(unfit(LONG_PICTURE)),
                    false => Ok((json!({ "text": line }), None)),
                }
            }
            Ask::Summary { .. } => Ok((json!({ "text": bare(answer) }), None)),
            Ask::Page { .. } | Ask::Entry { .. } => self.drafted(answer).await,
        }
    }

    /// The turn to store an answer. A model can write for a minute, and the
    /// site may be closed to changes since it was asked.
    async fn begin(&self) -> Result<gesso_db::Tx, Stop> {
        let tx = self.user.begin(&self.state.pool).await?;
        match self.state.switch.still_open() {
            Ok(()) => Ok(tx),
            Err(closed) => Err(Stop::Said("read_only", closed.message().to_owned())),
        }
    }

    /// Edits of the page that is open, as a change that waits.
    async fn edited(
        &self,
        page: &str,
        asked: &str,
        said: &Said,
    ) -> Result<(Value, Option<String>), Stop> {
        let page = pages::get(&self.state.pool, page).await?;
        let page = page.ok_or(DbError::NotFound)?;
        let mut tx = self.begin().await?;
        let (set, change) =
            suggest(&mut tx, self.who(), &page, &self.question.rev, said, asked).await?;
        let new = NewPrompt {
            user_id: &self.user.0.user_id,
            site_id: &self.site,
            page_id: &page.id,
            body: asked,
            ip: Some(&self.ip),
        };
        let saved = ai::save_prompt_in(&mut tx, new).await?;
        tx.commit().await.map_err(DbError::from)?;
        let done = json!({
            "prompt": { "id": saved.id, "body": saved.body, "created_at": saved.created_at },
            "change": ChangeOut {
                id: change.id,
                source: change.source.as_str(),
                status: change.status.as_str(),
                patch: change.patch,
            },
            "note": said.note,
        });
        Ok((done, Some(set)))
    }

    /// Markdown of a model in the place of what the editor holds.
    async fn rich(&self, old: &str, answer: &str) -> Result<String, Stop> {
        let old = match &self.ask {
            // What is there already stays there.
            Ask::Text {
                how: How::Write, ..
            } => String::new(),
            _ => gesso_render::sanitize_rich_text(old),
        };
        let mut conn = self.state.pool.acquire().await.map_err(DbError::from)?;
        let mut names = Names::load(&mut conn, &self.site).await?;
        let form = Markdown::Text;
        Ok(value::rich_text(&mut conn, &mut names, answer.trim(), &old, form).await?)
    }

    /// A page or an entry that was not there before.
    async fn drafted(&self, answer: &str) -> Result<(Value, Option<String>), Stop> {
        let unfit = |what: &str| Stop::Unfit(Refusal::new(Code::ValueRefused, what));
        let said = prompt::object(answer).ok_or_else(|| unfit(NO_DRAFT).because())?;
        let text = |name: &str| said.get(name).and_then(Value::as_str).map(str::trim);
        let title = text("title").filter(|title| !title.is_empty());
        let title = title.ok_or_else(|| unfit("It has no \"title\"."))?;
        let description = text("description").filter(|text| !text.is_empty());
        let note = text("note").filter(|note| !note.is_empty());
        let note: Option<String> = note.map(|note| note.chars().take(MAX_NOTE).collect());
        let mut tx = self.begin().await?;
        let new = New {
            kind: "page",
            title,
            slug: None,
            description,
            fields: None,
            blocks: None,
            note: note.as_deref(),
            change: None,
            translation_of: None,
            language: None,
        };
        // A new page of theirs goes below the first folder that they work on.
        let reach = self.user.0.reach();
        let mut address = None;
        if let (Some(at), Ask::Page { .. }) = (reach.folder(), &self.ask) {
            let slug = gesso_core::content::address::slug_or(title, "page");
            let at = format!("{at}/{slug}");
            let at = at.trim_start_matches('/');
            address = Some(gesso_db::addresses::free_path_in(&mut tx, &self.site, at).await?);
        }
        let new = New {
            slug: address.as_deref(),
            ..new
        };
        let mut fields;
        let (new, which) = match &self.ask {
            Ask::Entry { collection, .. } => {
                let of = collections::get_in(&mut tx, collection).await?;
                let of = of.filter(|of| of.site_id == self.site);
                let of = of.ok_or(DbError::NotFound)?;
                fields = said.get("fields").and_then(Value::as_object).cloned();
                let fields = fields.get_or_insert_default();
                // Whoever asked for it wrote it, as with a new entry of theirs.
                let (me, reach) = (&self.user.0.user_id, self.user.0.reach());
                let name = crate::notify::name_of(&mut tx, me).await?;
                let name = name.unwrap_or_default();
                for (field, own) in own::fields_in(&mut tx, &of, me, &name, &reach).await? {
                    let named = fields
                        .get(&field.key)
                        .is_some_and(|said| !is_blank(Some(said)));
                    if let Some(item) = own.item.filter(|_| !named) {
                        let it = json!(item.slug);
                        let many = field.field_type == FieldType::MultiRef;
                        fields.insert(field.key, if many { json!([it]) } else { it });
                    }
                }
                let fields = Some(&*fields);
                ((of.slug, New { fields, ..new }), "item")
            }
            _ => {
                let blocks = said.get("blocks").and_then(Value::as_array);
                let blocks = blocks.filter(|blocks| !blocks.is_empty());
                let blocks = blocks.ok_or_else(|| unfit("It has no \"blocks\"."))?;
                let new = New {
                    blocks: Some(blocks),
                    ..new
                };
                (("page".to_owned(), new), "page")
            }
        };
        let (kind, new) = new;
        let new = New { kind: &kind, ..new };
        let Done {
            set, docs, notes, ..
        } = change::create(&mut tx, &self.state, &self.site, self.who(), new).await?;
        audit::record(
            &mut *tx,
            "ai_prompt",
            Some(&self.user.0.user_id),
            docs.first().map(|doc| doc.target.id.as_str()),
            Some(&self.ip),
            None,
        )
        .await?;
        tx.commit().await.map_err(DbError::from)?;
        let id = docs.first().map(|doc| doc.target.id.clone());
        let mut done = json!({ "change": set.id, "title": title, "notes": notes });
        done[which] = json!(id);
        Ok((done, Some(set.id)))
    }

    async fn undo(&self, set: &str) {
        let undone = async {
            let mut tx = self.user.begin(&self.state.pool).await?;
            if self.state.switch.now().read_only() {
                // It waits then, like every suggestion.
                return Ok(());
            }
            take_back(&mut tx, &self.state, &self.site, self.who(), set).await?;
            tx.commit().await.map_err(DbError::from)?;
            Ok::<_, Problem>(())
        };
        if let Err(problem) = undone.await {
            tracing::warn!(?problem, "an answer that nobody waited for stays");
        }
    }
}

impl Stop {
    /// The same, with what a model has to know about the form.
    fn because(self) -> Self {
        match self {
            Self::Unfit(refusal) => Self::Unfit(refusal.allowed(NOT_JSON)),
            other => other,
        }
    }
}

/// Without the quotation marks and fences that models like to add.
fn bare(answer: &str) -> &str {
    let answer = answer.trim();
    for (open, close) in [
        ("\"", "\""),
        ("“", "”"),
        ("„", "“"),
        ("«", "»"),
        ("```", "```"),
    ] {
        let inner = answer
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close));
        if let Some(inner) = inner.filter(|inner| !inner.contains(open) && !inner.contains(close)) {
            return inner.trim();
        }
    }
    answer
}

#[derive(Serialize)]
struct ChangeOut {
    id: String,
    source: &'static str,
    status: &'static str,
    patch: Patch,
}

/// The edits that a model answered with, as a change that waits.
async fn suggest(
    conn: &mut SqliteConnection,
    who: Who<'_>,
    page: &Page,
    rev: &Map<String, Value>,
    said: &Said,
    asked: &str,
) -> Result<(String, Change), Problem> {
    let only_blocks = || Refusal::new(Code::ValueRefused, ONLY_THIS_PAGE);
    let note = said.note.as_deref().map(str::trim);
    let note = note.filter(|note| !note.is_empty()).unwrap_or(asked);
    let note: String = note.chars().take(MAX_NOTE).collect();
    let edits = Edits {
        edits: &said.edits,
        rev: Some(rev),
        note: &note,
        change: None,
        most: MAX_EDITS,
    };
    let done = change::edit(conn, &page.site_id, who, edits).await?;
    // The panel shows the page that is open, and keeps what it shows.
    let here = done.docs.iter().all(|doc| doc.target.id == page.id);
    let parts = change_sets::parts_in(conn, &done.set.id).await?;
    if !here || !parts.is_empty() {
        return Err(only_blocks().into());
    }
    let edits = change_sets::edits_in(conn, &done.set.id).await?;
    let change = edits.into_iter().next().ok_or_else(only_blocks)?;
    Ok((done.set.id, change))
}

async fn take_back(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    who: Who<'_>,
    set: &str,
) -> Result<usize, Problem> {
    let set = change::own(conn, site, who, set).await?;
    let by = (Some(who.id()), who.ip);
    let back = decide::take_back(conn, state, by, &set, Which::All).await?;
    Ok(back.trashed)
}

#[derive(Serialize)]
pub(super) struct TakenBack {
    /// Drafts that went to the trash. One in which a person wrote stays.
    trashed: usize,
}

/// Undo a draft that the AI just made.
pub(super) async fn discard(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, set)): Path<(String, String)>,
) -> Res<Json<TakenBack>> {
    check_id(&site)?;
    let ip = ip.to_string();
    let who = Who {
        user: &user,
        app: APP,
        connection: None,
        person: false,
        ip: Some(&ip),
    };
    let mut tx = user.begin(&state.pool).await?;
    let trashed = take_back(&mut tx, &state, &site, who, &set).await;
    let trashed = trashed.map_err(|problem| match problem {
        Problem::Refused(_) => ApiError::not_found().into(),
        Problem::Broken(error) => Fail::from(error),
    })?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(TakenBack { trashed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_that_somebody_named_come_back() {
        let known = "Link to https://shop.example/buy?x=1. See [us](https://Casa.example)";
        let ok = |answer: &str| strange(answer, known, "http://localhost:4848").is_none();
        assert!(ok(
            "[Buy](https://shop.example/buy?x=1) or [us](https://casa.example/)"
        ));
        assert!(ok("{\"value\":\"http://localhost:4848/prices\"}"));
        assert!(ok("Bed // breakfast, 1/2, and/or"));
        for bad in [
            "https://shop.example/buy?x=1&secret=draft",
            "https://casa.example.evil.example",
            "https://evil.example/https://casa.example",
            "[a](//evil.example/p)",
            "HTTPS://EVIL.example",
            "http://localhost:4848.evil.example",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        assert_eq!(
            strange("See (https://Evil.example/a).", known, "").as_deref(),
            Some("//Evil.example/a")
        );
    }

    #[test]
    fn a_reviewer_hears_only_what_changes() {
        let live =
            "/a  page \"A\"  Live  rev 1\n[ab] h1 \"One\"\n[cd] text \"Same\"\n[ef] text \"Same\"";
        let draft =
            "/a  page \"A\"  Live  rev 2\n[cd] text \"Same\"\n[ab] h1 \"Two\"\n[ef] text \"Same\"";
        assert_eq!(
            differences(live, draft),
            "-[ab] h1 \"One\"\n+[ab] h1 \"Two\"\n"
        );
        assert_eq!(differences(live, live), "");
        let long = shortened("ä".repeat(MAX_CHANGES));
        assert!(long.ends_with("Say so.]") && long.len() < MAX_CHANGES + 100);
    }

    #[test]
    fn marks_around_an_answer_are_no_part_of_it() {
        for (said, text) in [
            ("\"Fresh bread\"", "Fresh bread"),
            ("„Frisches Brot“", "Frisches Brot"),
            ("\"Fresh\" and \"good\"", "\"Fresh\" and \"good\""),
            ("  Bread ", "Bread"),
        ] {
            assert_eq!(bare(said), text);
        }
    }
}
