//! What a form says in the other languages of its site. It stays one form: the
//! messages come in together, with the labels and the options that the owner
//! chose, whatever language somebody filled it in.

use super::fields::{Field, Kind};
use super::{decode, log, Actor};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::reviews::{AtOnce, By, Face, On};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::languages::{print, Seen};
use gesso_core::roles::Permission;
use gesso_db::{translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

const MAX_LABEL: usize = 80;

/// The words of a form in one language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Words {
    pub title: String,
    pub fields: Vec<Label>,
    /// The form as it was when somebody translated it.
    #[serde(skip_serializing_if = "Seen::is_empty")]
    pub seen: Seen,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Label {
    pub label: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

pub(crate) type Said = BTreeMap<String, Words>;

/// Every text of a form with a key, as the original has it.
fn texts(title: &str, fields: &[Field]) -> Vec<(String, String)> {
    let mut out = vec![("title".to_owned(), title.to_owned())];
    for (nr, field) in fields.iter().enumerate() {
        out.push((format!("{nr}.label"), field.label.clone()));
        let options = field.options.iter().enumerate();
        out.extend(options.map(|(at, option)| (format!("{nr}.{at}"), option.clone())));
    }
    out
}

impl Words {
    fn at(&self, key: &str) -> Option<&str> {
        let said = match key.split_once('.') {
            None => Some(&self.title),
            Some((nr, part)) => {
                let field = self.fields.get(nr.parse::<usize>().ok()?)?;
                match part {
                    "label" => Some(&field.label),
                    at => field.options.get(at.parse::<usize>().ok()?),
                }
            }
        };
        said.map(|said| said.trim()).filter(|said| !said.is_empty())
    }

    /// What the form says. A text that is missing, or that belongs to another
    /// one because the form was changed, is the one of the original.
    pub(crate) fn speak(&self, title: &str, fields: &[Field]) -> (String, Vec<Field>) {
        let say = |key: &str, original: &str| -> String {
            let same = self
                .seen
                .get(key)
                .is_none_or(|then| *then == print(original));
            let said = self.at(key).filter(|_| same);
            said.unwrap_or(original).to_owned()
        };
        let fields = fields.iter().enumerate().map(|(nr, field)| Field {
            label: say(&format!("{nr}.label"), &field.label),
            options: (field.options.iter().enumerate())
                .map(|(at, option)| say(&format!("{nr}.{at}"), option))
                .collect(),
            ..field.clone()
        });
        (say("title", title), fields.collect())
    }
}

/// For whoever translates: what is there in each language, and in `old` the keys
/// of what belongs to an earlier text of the form. Visitors read the original
/// there.
pub(super) fn shown(all: &Said, title: &str, fields: &[Field]) -> Value {
    let now = texts(title, fields);
    let each = all.iter().map(|(lang, words)| {
        let old = now.iter().filter(|(key, text)| {
            words.at(key).is_some() && words.seen.get(key).is_some_and(|then| *then != print(text))
        });
        let old: Vec<&str> = old.map(|(key, _)| key.as_str()).collect();
        let said = json!({ "title": words.title, "fields": words.fields, "old": old });
        (lang.clone(), said)
    });
    Value::Object(each.collect())
}

impl WireBody for Words {
    const MAX_BYTES: usize = 128 * 1024;

    fn validate(&self) -> Res<()> {
        if self.title.trim().chars().count() > 100 {
            return Err(Fail::field(
                "title",
                "Enter a form name of up to 100 characters.",
            ));
        }
        if self.fields.len() > super::fields::MAX_FIELDS {
            return Err(Fail::field("fields", "Add between 1 and 30 fields."));
        }
        let long = |text: &String| text.trim().chars().count() > MAX_LABEL;
        for (i, field) in self.fields.iter().enumerate() {
            if long(&field.label) {
                return Err(Fail::field(
                    format!("fields.{i}.label"),
                    "Each field needs a label of up to 80 characters.",
                ));
            }
            if field.options.len() > super::fields::MAX_SELECT_OPTIONS
                || field.options.iter().any(long)
            {
                return Err(Fail::field(
                    format!("fields.{i}.options"),
                    "Each select option needs a label of up to 80 characters.",
                ));
            }
        }
        Ok(())
    }
}

/// `PUT /sites/{site}/forms/{form}/words/{lang}`. A form without words of its
/// own in a language says there what it says in the main one.
pub(super) async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, form, lang)): Path<(String, String, String)>,
    Wire(words): Wire<Words>,
) -> Res<Json<Value>> {
    user.require(Permission::Publish)?;
    let mut tx = user.begin(&state.pool).await?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let kept = save_in(&mut tx, actor, (&site, &form, &lang), words).await?;
    bypass
        .live(&mut tx, &user, &site, &form, "form.words")
        .await?;
    let owed = crate::publish::owe_if(&state, true);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(json!({ "words": kept })))
}

struct Stored {
    title: String,
    fields: Vec<Field>,
    said: Said,
    /// As the site spells it.
    lang: String,
}

async fn stored_in(
    conn: &mut SqliteConnection,
    (site, form, lang): (&str, &str, &str),
) -> Res<Option<Stored>> {
    let all = translations::languages_in(conn, site).await?;
    let lang = all.find(lang).filter(|lang| *lang != all.main());
    let Some(lang) = lang.map(str::to_owned) else {
        return Ok(None);
    };
    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT title, fields, words FROM forms WHERE id = ? AND site_id = ?")
            .bind(form)
            .bind(site)
            .fetch_optional(conn)
            .await
            .map_err(DbError::from)?;
    let Some((title, fields, said)) = row else {
        return Ok(None);
    };
    Ok(Some(Stored {
        title,
        fields: decode(&fields)?,
        said: decode(&said)?,
        lang,
    }))
}

async fn save_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    (site, form, lang): (&str, &str, &str),
    mut words: Words,
) -> Res<Option<Words>> {
    let stored = stored_in(conn, (site, form, lang)).await?;
    let Stored {
        title,
        fields,
        mut said,
        lang,
    } = stored.ok_or_else(ApiError::not_found)?;
    words.title = words.title.trim().to_owned();
    words.fields.truncate(fields.len());
    for (own, field) in words.fields.iter_mut().zip(&fields) {
        own.label = own.label.trim().to_owned();
        own.options.truncate(field.options.len());
        for option in &mut own.options {
            *option = option.trim().to_owned();
        }
        if field.kind != Kind::Select {
            own.options.clear();
        }
    }
    // A text that was already there and that nobody looked at again stays old.
    words.seen = texts(&title, &fields)
        .into_iter()
        .filter(|(key, _)| words.at(key).is_some())
        .map(|(key, text)| (key, print(&text)))
        .collect();
    match words.seen.is_empty() {
        true => drop(said.remove(&lang)),
        false => drop(said.insert(lang.clone(), words)),
    }
    sqlx::query("UPDATE forms SET words = ? WHERE id = ?")
        .bind(json!(said).to_string())
        .bind(form)
        .execute(&mut *conn)
        .await
        .map_err(DbError::from)?;
    log(conn, "form.words", actor, form, Some(&lang)).await?;
    Ok(said.remove(&lang))
}

/// The words of a form and in which language they are, for a request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InLanguage {
    lang: String,
    words: Words,
}

impl WireBody for InLanguage {
    const MAX_BYTES: usize = Words::MAX_BYTES + 256;

    fn validate(&self) -> Res<()> {
        self.words.validate()
    }
}

impl AtOnce for InLanguage {
    const NEEDS: Permission = Permission::Publish;

    fn replaces(&self, other: &Self) -> bool {
        self.lang == other.lang
    }

    /// Each text of the form with what stands there in that language. It is
    /// about the form as it is now: a new question needs new words.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let stored = stored_in(conn, (on.site, on.target, &self.lang)).await?;
        Ok(stored.map(|stored| {
            let own = stored.said.get(&stored.lang);
            let texts = texts(&stored.title, &stored.fields);
            let says = |(key, text): &(String, String)| {
                (text.clone(), json!(own.and_then(|own| own.at(key))))
            };
            let shown: serde_json::Map<String, Value> = texts.iter().map(says).collect();
            let title = format!(
                "Change the form \"{}\" in {}",
                stored.title,
                gesso_core::languages::name_of(&stored.lang)
            );
            Face::new(title, json!({ "says": shown })).on(json!(texts))
        }))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let at = (on.site, on.target, self.lang.as_str());
        save_in(conn, by.actor, at, self.words).await.map(drop)
    }
}
