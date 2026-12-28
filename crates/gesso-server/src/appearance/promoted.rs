//! The menu or the design of another installation of this site.

use super::brand::SHARED;
use super::{design, load_in, Appearance};
use crate::promote::MENU;
use gesso_db::DbError;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

impl Appearance {
    /// This document with the menu, the design or both of another installation.
    /// What this one has for itself stays: head code, analytics, and parts that
    /// the other one says nothing about.
    pub(crate) fn with_halves(
        &self,
        menu: Option<&Map<String, Value>>,
        design: Option<&Map<String, Value>>,
    ) -> Result<Self, String> {
        let mut all = json!(self).as_object().cloned().unwrap_or_default();
        for key in SHARED {
            let from = match MENU.contains(key) {
                true => menu,
                false => design,
            };
            let Some(from) = from else { continue };
            let value = from.get(*key).cloned();
            match (*key, value) {
                // Set by whoever may change names and styles.
                ("design", value) => {
                    all.insert("own".to_owned(), value.unwrap_or_else(|| json!({})));
                }
                ("links", None) => drop(all.insert("links".to_owned(), json!([]))),
                ("languages", None) => drop(all.insert("languages".to_owned(), json!({}))),
                ("around", None) if all.contains_key("around") => {
                    let none = json!({ "header": [], "footer": [] });
                    all.insert("around".to_owned(), none);
                }
                ("theme", None) => drop(all.insert("theme".to_owned(), Value::Null)),
                ("favicon" | "webfont_url" | "webfont_family", None) => {
                    all.remove(*key);
                }
                (_, None) => {}
                (key, Some(value)) => drop(all.insert(key.to_owned(), value)),
            }
        }
        // What the web font became here belongs to the one that is here now.
        if all.get("webfont_url") != json!(self).get("webfont_url") {
            all.remove("webfont");
        }
        serde_json::from_value(Value::Object(all)).map_err(|err| format!("{err}."))
    }

    /// Names of the design that something here still uses stay, whatever the
    /// other installation has.
    pub(crate) async fn keep_names_in(
        &mut self,
        conn: &mut SqliteConnection,
        site: &str,
    ) -> Result<(), DbError> {
        let now = load_in(conn, site).await?;
        design::keep_used(conn, site, &now.design, &mut self.design).await
    }
}
