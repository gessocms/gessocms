//! A translation that does not have everything its original shows. Somebody
//! wrote its words and forgot the gallery: visitors would never know, and
//! neither would whoever publishes it.

use super::{Finding, Level};
use crate::content::languages;
use gesso_db::targets::Doc;
use gesso_db::DbError;
use serde::Serialize;
use sqlx::SqliteConnection;

/// Code of the finding.
pub(super) const LACKS: &str = "translation_lacks";

/// Where a translation stands beside its original: the language, and the
/// original.
#[derive(Clone, Serialize)]
pub(super) struct Beside {
    lang: String,
    kind: &'static str,
    id: String,
}

/// One for each kind of block, all with the same title. They say a number, so
/// that they need no plural in any language.
pub(super) async fn lacks(conn: &mut SqliteConnection, doc: &Doc) -> Result<Vec<Finding>, DbError> {
    let Some(lacks) = languages::lacks(conn, doc.clone()).await? else {
        return Ok(Vec::new());
    };
    let beside = Beside {
        lang: lacks.lang,
        kind: lacks.original.kind.as_str(),
        id: lacks.original.id,
    };
    let say = |(kind, count): (&str, usize)| {
        let message = match kind {
            "gallery" => format!("Galleries that only the original has: {count}."),
            "picture" => format!("Pictures that only the original has: {count}."),
            "button" => format!("Buttons that only the original has: {count}."),
            "video" => format!("Videos that only the original has: {count}."),
            "audio" => format!("Recordings that only the original has: {count}."),
            "file" => format!("Files that only the original has: {count}."),
            "embed" => format!("Embeds that only the original has: {count}."),
            "table" => format!("Tables that only the original has: {count}."),
            "callout" => format!("Callouts that only the original has: {count}."),
            "fold" => format!("Fold-out texts that only the original has: {count}."),
            "code" => format!("Code blocks that only the original has: {count}."),
            _ => format!("Sections and blocks that only the original has: {count}."),
        };
        let title = "Missing from the translation";
        let mut found = Finding::new(Level::Warn, LACKS, title, message);
        found.translation = Some(beside.clone());
        found
    };
    Ok(lacks.blocks.into_iter().map(say).collect())
}
