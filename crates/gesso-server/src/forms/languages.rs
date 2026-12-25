//! What a form says in the other languages of its site. It stays one form: the
//! messages come in together, with the labels and the options that the owner
//! chose, whatever language somebody filled it in.

use super::fields::{Field, Kind};
use super::{decode, log, Actor};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::languages::{print, Seen};
use gesso_core::roles::Permission;
use gesso_db::{translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
    Wire(mut words): Wire<Words>,
) -> Res<Json<Value>> {
    user.require(Permission::Publish)?;
    let mut tx = user.begin(&state.pool).await?;
    let all = translations::languages_in(&mut tx, &site).await?;
    let lang = all.find(&lang).filter(|lang| *lang != all.main());
    let lang = lang.ok_or_else(ApiError::not_found)?.to_owned();
    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT title, fields, words FROM forms WHERE id = ? AND site_id = ?")
            .bind(&form)
            .bind(&site)
            .fetch_optional(&mut *tx)
            .await
            .map_err(DbError::from)?;
    let (title, stored, said) = row.ok_or_else(ApiError::not_found)?;
    let fields: Vec<Field> = decode(&stored)?;
    let mut said: Said = decode(&said)?;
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
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    sqlx::query("UPDATE forms SET words = ? WHERE id = ?")
        .bind(json!(said).to_string())
        .bind(&form)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    log(&mut tx, "form.words", actor, &form, Some(&lang)).await?;
    bypass
        .live(&mut tx, &user, &site, &form, "form.words")
        .await?;
    let owed = crate::publish::owe_if(&state, true);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(json!({ "words": said.get(&lang) })))
}
