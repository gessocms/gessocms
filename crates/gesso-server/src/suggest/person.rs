//! Another text for one block or field, typed by a person. It is made with the
//! same steps as the edits of an app, and waits in the same review.

use super::address;
use super::change::{self, Edits, Who};
use super::names::Names;
use super::outline;
use super::read::learn;
use super::refusal::{Code, Problem};
use crate::auth::AuthUser;
use crate::collaboration::check_body;
use crate::http::wire::{Fail, Res, WireBody};
use crate::http::{ApiError, AppState};
use crate::subject::{Facts, Subject};
use axum::extract::{Query, State};
use axum::{Extension, Json};
use gesso_core::blocks;
use gesso_core::changes::find;
use gesso_core::content::value::plain_text;
use gesso_core::content::{FieldType, TargetKind};
use gesso_core::roles::Permission;
use gesso_db::targets::Doc;
use gesso_db::{change_sets, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// Suggestions of one person that wait at a time.
const MAX_OPEN: i64 = 50;
/// Characters of a suggested text.
const MAX_TEXT: usize = 20_000;

const NO_WORDS: &str = "There is no text here that somebody could suggest something for.";
const SAME: &str = "This is the text that is there already.";
const NOT_HERE: &str = "This text does not fit here. Try it without formatting or links.";
const NOT_YOURS: &str = "Only somebody who may change the design can change this.";
const MANY: &str =
    "You have 50 suggestions that wait. Somebody has to decide about them, or you take some back.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Suggestion {
    /// The element of a page, or the key of the field of an item.
    pub node_id: String,
    /// What it should say, as [`words`] showed it.
    text: String,
    /// The comment that goes with it.
    pub body: String,
}

impl WireBody for Suggestion {
    const MAX_BYTES: usize = 128 * 1024;

    fn validate(&self) -> Res<()> {
        check_body(&self.body)?;
        if self.text.chars().count() > MAX_TEXT || self.text.contains('\0') {
            return Err(Fail::field("text", "Use at most 20000 characters."));
        }
        Ok(())
    }
}

/// What a block or a field says now, as people read and write it. `None` for
/// one that is no text, or holds more than one can type.
async fn says(
    conn: &mut SqliteConnection,
    doc: &Doc,
    part: &str,
) -> Result<Option<String>, DbError> {
    let said = text_of(conn, doc, part).await?;
    // Stands for a table or something else that is not words.
    Ok(said.filter(|said| !said.contains("{{keep ")))
}

async fn text_of(
    conn: &mut SqliteConnection,
    doc: &Doc,
    part: &str,
) -> Result<Option<String>, DbError> {
    let node = doc.node();
    let mut names = Names::load(conn, doc.site_id()).await?;
    learn(conn, &mut names, doc, &node).await?;
    if let Doc::Item { .. } = doc {
        let fields = super::read::fields_of(&names, doc);
        let field = fields.iter().find(|field| field.key == part);
        let said = node
            .props
            .get(part)
            .and_then(Value::as_str)
            .unwrap_or_default();
        return Ok(field.and_then(|field| match field.field_type {
            FieldType::Text | FieldType::LongText => Some(said.to_owned()),
            FieldType::RichText => Some(outline::markdown(said, outline::form_of("text"), &names)),
            _ => None,
        }));
    }
    let node = find(&node, part);
    let texts = |kind: &str| blocks::block(kind).is_some_and(|block| block.text.is_some());
    let node = node.filter(|node| texts(&node.kind) && node.binding.is_none());
    Ok(node.map(|node| outline::words(node, &names)))
}

#[derive(Deserialize)]
pub(crate) struct Where {
    part: String,
}

/// The words of a block or a field, to begin with.
pub(crate) async fn words(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
    Query(at): Query<Where>,
) -> Res<Json<Value>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let (doc, _) = Facts::draft(&mut conn, &target).await?;
    Ok(Json(
        json!({ "text": says(&mut conn, &doc, &at.part).await? }),
    ))
}

/// Write the suggestion, and return the id of the change it is in.
pub(crate) async fn suggest(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    ip: &str,
    about: &Facts,
    ask: &Suggestion,
) -> Res<String> {
    let me = &user.0.user_id;
    if change_sets::open_of_in(conn, me).await? >= MAX_OPEN {
        return Err(ApiError::conflict(MANY).into());
    }
    let doc = Doc::get_in(conn, &about.target).await?;
    let doc = doc.ok_or(DbError::NotFound)?;
    let now = says(conn, &doc, &ask.node_id).await?;
    let now = now.ok_or_else(|| Fail::field("nodeId", NO_WORDS))?;
    if now.trim() == ask.text.trim() {
        return Err(Fail::field("text", SAME));
    }
    let name = crate::notify::name_of(conn, me).await?.unwrap_or_default();
    let who = Who {
        user,
        app: &name,
        connection: None,
        person: true,
        ip: Some(ip),
    };
    let at = format!("{}#{}", address::of(conn, &doc).await?, ask.node_id);
    let edits = [json!({ "at": at, "do": "set", "value": ask.text })];
    let note: String = ask.body.trim().chars().take(change::MAX_NOTE).collect();
    let edits = Edits {
        edits: &edits,
        rev: None,
        note: &note,
        change: None,
        most: 1,
    };
    let done = change::edit(conn, &about.site, who, edits).await;
    let done = done.map_err(|problem| match problem {
        Problem::Refused(refusal) if refusal.code == Code::NeedsDesign => {
            Fail::field("text", NOT_YOURS)
        }
        Problem::Refused(_) => Fail::field("text", NOT_HERE),
        Problem::Broken(error) => error.into(),
    })?;
    Ok(done.set.id)
}

/// The block or field in which somebody without an account read these words.
pub(crate) async fn place_of(
    conn: &mut SqliteConnection,
    doc: &Doc,
    quote: &str,
) -> Result<Option<String>, DbError> {
    let plain = |text: &str| -> String {
        let html = text.contains("</").then(|| plain_text(text));
        let text = html.as_deref().unwrap_or(text);
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let wanted = plain(quote);
    if wanted.is_empty() {
        return Ok(None);
    }
    let node = doc.node();
    let mut all: Vec<(String, String)> = Vec::new();
    if doc.target().kind == TargetKind::Item {
        let Doc::Item { item, .. } = doc else {
            return Ok(None);
        };
        for field in gesso_db::collections::list_fields_on(conn, &item.collection_id).await? {
            if let Some(text) = node.props.get(&field.key).and_then(Value::as_str) {
                all.push((field.key, plain(text)));
            }
        }
    } else {
        let mut left = vec![&node];
        while let Some(one) = left.pop() {
            left.extend(one.children.iter().rev());
            if let Some(text) = gesso_core::changes::node_text(one) {
                all.push((one.id.clone(), plain(&text)));
            }
        }
    }
    let same = all.iter().find(|(_, text)| *text == wanted);
    // One paragraph of a longer text. A short word stands in many places.
    let within = || {
        let mut found = all.iter().filter(|(_, text)| text.contains(&wanted));
        found.next().filter(|_| found.next().is_none())
    };
    Ok(same.or_else(within).map(|(id, _)| id.clone()))
}
