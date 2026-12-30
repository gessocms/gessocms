//! What things are called: files, forms, shared parts and items by the short
//! addresses that an app reads and writes, instead of the ids that are stored.
//!
//! Only what a page or a call mentions is looked up.

use super::own::Part;
use gesso_core::content::Schema;
use gesso_db::{change_files, DbError};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Fewest characters of the id of a file in its address.
const FILE: usize = 6;
/// Fewest characters of any other id.
pub(crate) const SHORT: usize = 4;

#[derive(Debug, Clone)]
pub(crate) struct File {
    pub id: String,
    /// `media/4k2p6x`.
    pub address: String,
    pub path: String,
    pub kind: String,
    pub name: String,
    pub alt: String,
    pub size: Option<(u32, u32)>,
    /// The change that brings it, while it is not here.
    pub waits: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Names {
    pub site: String,
    pub schema: Schema,
    files: HashMap<String, File>,
    /// What short addresses stand for. `None` for one that no file or more than
    /// one has.
    short: HashMap<String, Option<String>>,
    /// Forms and shared parts by id: their short address and their name.
    others: HashMap<String, (String, String)>,
    items: HashMap<String, String>,
    /// Shared parts by id, of which a page says more than that they stand there.
    parts: HashMap<String, Arc<Part>>,
    /// Whose files that are not here yet can be named: those of this
    /// connection, or of the AI of the editor.
    app: Option<String>,
    /// The change that they have to belong to.
    pub change: Option<String>,
}

/// The last characters of an id, as many as it takes to tell it from `all`.
pub(crate) fn tail<'a>(id: &str, all: impl Iterator<Item = &'a str> + Clone) -> String {
    let id = id.to_ascii_lowercase();
    let mut length = SHORT.min(id.len());
    while length < id.len() {
        let same = |other: &str| {
            let end = other.len().checked_sub(length);
            let end = end.and_then(|at| other.get(at..));
            end.is_some_and(|end| end.eq_ignore_ascii_case(&id[id.len() - length..]))
        };
        if !id.is_char_boundary(id.len() - length) || all.clone().filter(|o| same(o)).count() > 1 {
            length += 1;
        } else {
            break;
        }
    }
    id[id.len() - length..].to_owned()
}

/// Runs of hexadecimal digits that a file could be meant by: whole ids
/// anywhere, and what stands behind `media/`.
fn mentioned(text: &str, whole: &mut BTreeSet<String>, short: &mut BTreeSet<String>) {
    let mut from = 0;
    let bytes = text.as_bytes();
    while from < bytes.len() {
        if !bytes[from].is_ascii_hexdigit() {
            from += 1;
            continue;
        }
        let end = (from..bytes.len())
            .find(|at| !bytes[*at].is_ascii_hexdigit())
            .unwrap_or(bytes.len());
        let run = &text[from..end];
        if run.len() == 64 {
            whole.insert(run.to_ascii_lowercase());
        } else if run.len() < 64 && text[..from].ends_with("media/") {
            short.insert(run.to_ascii_lowercase());
        }
        from = end;
    }
}

impl Names {
    pub(crate) async fn load(conn: &mut SqliteConnection, site: &str) -> Result<Self, DbError> {
        Ok(Self {
            site: site.to_owned(),
            schema: gesso_db::bindings::schema_in(conn, site).await?,
            ..Self::default()
        })
    }

    /// For what this app reads or writes, in this change.
    pub(crate) fn of(self, app: Option<&str>, change: Option<&str>) -> Self {
        Self {
            app: app.map(str::to_owned),
            change: change.map(str::to_owned),
            ..self
        }
    }

    /// Look up every file that `text` mentions, in whatever way.
    pub(crate) async fn learn(
        &mut self,
        conn: &mut SqliteConnection,
        text: &str,
    ) -> Result<(), DbError> {
        let (mut whole, mut short) = (BTreeSet::new(), BTreeSet::new());
        mentioned(text, &mut whole, &mut short);
        for short in short {
            if self.short.contains_key(&short) {
                continue;
            }
            let mut found: Vec<String> = Vec::new();
            if short.len() >= FILE {
                let sql = "SELECT id FROM media WHERE id >= ?1 AND id < ?1 || 'g' LIMIT 2";
                let here = sqlx::query_scalar(sql).bind(&short);
                found = here.fetch_all(&mut *conn).await?;
                if found.is_empty() {
                    let of = (self.site.as_str(), self.app.as_deref());
                    found = change_files::with_start_in(conn, of, &short).await?;
                }
            }
            let one = (found.len() == 1).then(|| found[0].clone());
            whole.extend(one.clone());
            self.short.insert(short, one);
        }
        whole.retain(|id| !self.files.contains_key(id));
        self.fetch(conn, &whole).await?;
        whole.retain(|id| !self.files.contains_key(id));
        if whole.is_empty() {
            return Ok(());
        }
        // Not in the library: a change may bring it.
        let ids: Vec<&String> = whole.iter().collect();
        let coming = change_files::of_ids_in(conn, &ids).await?;
        let arrived = coming.iter().filter_map(|file| file.media_id.clone());
        self.fetch(conn, &arrived.collect()).await?;
        for file in coming {
            let known = match &file.media_id {
                Some(media) => self.files.get(media).cloned(),
                None => Some(File {
                    address: format!("media/{}", &file.id[..FILE]),
                    path: change_files::path(&file.id),
                    kind: file.kind,
                    name: file.name,
                    alt: file.alt,
                    size: None,
                    waits: Some(file.set_id),
                    id: file.id.clone(),
                }),
            };
            if let Some(known) = known {
                self.files.insert(file.id, known);
            }
        }
        Ok(())
    }

    /// Files of the library, by their ids.
    async fn fetch(
        &mut self,
        conn: &mut SqliteConnection,
        ids: &BTreeSet<String>,
    ) -> Result<(), DbError> {
        if ids.is_empty() {
            return Ok(());
        }
        #[derive(sqlx::FromRow)]
        struct Row {
            id: String,
            ext: String,
            kind: String,
            name: String,
            alt: String,
            width: i64,
            height: i64,
            before: Option<String>,
            after: Option<String>,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT m.id, m.ext, m.kind, m.original_name AS name, m.alt, m.width, m.height,
                    (SELECT max(id) FROM media WHERE id < m.id) AS before,
                    (SELECT min(id) FROM media WHERE id > m.id) AS after
             FROM json_each(?) v JOIN media m ON m.id = v.value",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(conn)
        .await?;
        for row in rows {
            let shared = |other: &Option<String>| {
                let other = other.as_deref().unwrap_or_default().bytes();
                row.id
                    .bytes()
                    .zip(other)
                    .take_while(|(a, b)| a == b)
                    .count()
                    + 1
            };
            let length = FILE.max(shared(&row.before)).max(shared(&row.after));
            let size = |n: i64| u32::try_from(n).ok().filter(|n| *n > 0);
            let file = File {
                address: format!("media/{}", &row.id[..length.min(row.id.len())]),
                path: format!("/media/{}.{}", row.id, row.ext),
                kind: row.kind,
                name: row.name,
                alt: row.alt,
                size: size(row.width).zip(size(row.height)),
                waits: None,
                id: row.id.clone(),
            };
            self.files.insert(row.id, file);
        }
        Ok(())
    }

    /// Look up the forms, shared parts and items behind these ids.
    pub(crate) async fn learn_ids(
        &mut self,
        conn: &mut SqliteConnection,
        ids: &BTreeSet<String>,
    ) -> Result<(), DbError> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids = serde_json::to_string(ids)?;
        let others: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT 'form', id, title FROM forms
             WHERE site_id = ?1 AND id IN (SELECT value FROM json_each(?2))
             UNION ALL
             SELECT 'part', id, title FROM pages
             WHERE site_id = ?1 AND page_kind = 'part' AND id IN (SELECT value FROM json_each(?2))",
        )
        .bind(&self.site)
        .bind(&ids)
        .fetch_all(&mut *conn)
        .await?;
        let mut all: HashMap<&str, Vec<String>> = HashMap::new();
        for (kind, sql) in [
            ("form", "SELECT id FROM forms WHERE site_id = ?"),
            (
                "part",
                "SELECT id FROM pages WHERE site_id = ? AND page_kind = 'part'",
            ),
        ] {
            if others.iter().any(|(of, ..)| of == kind) {
                let ids = sqlx::query_scalar(sql).bind(&self.site);
                all.insert(kind, ids.fetch_all(&mut *conn).await?);
            }
        }
        for (kind, id, name) in others {
            let siblings = all.get(kind.as_str()).into_iter().flatten();
            let short = tail(&id, siblings.map(String::as_str));
            self.others.insert(id, (format!("{kind}/{short}"), name));
        }
        let items: Vec<(String, String)> = sqlx::query_as(
            // The CROSS: from the ids. SQLite would go through every item of the site.
            "SELECT i.id, c.slug || '/' || i.slug
             FROM json_each(?) v CROSS JOIN items i ON i.id = v.value
             JOIN collections c ON c.id = i.collection_id
             WHERE c.site_id = ?",
        )
        .bind(&ids)
        .bind(&self.site)
        .fetch_all(conn)
        .await?;
        self.items.extend(items);
        Ok(())
    }

    /// Look up what a page can say differently in these parts: those that have
    /// other looks, and those that it says more about than which they are.
    pub(crate) async fn learn_parts(
        &mut self,
        conn: &mut SqliteConnection,
        used: BTreeMap<String, bool>,
    ) -> Result<(), DbError> {
        if used.is_empty() {
            return Ok(());
        }
        let with_looks: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM pages WHERE id IN (SELECT value FROM json_each(?)) AND site_id = ?
               AND page_kind = 'part' AND instr(seo_json, '\"variants\"') > 0",
        )
        .bind(serde_json::to_string(&used.keys().collect::<Vec<_>>())?)
        .bind(&self.site)
        .fetch_all(&mut *conn)
        .await?;
        let said = used.into_iter().filter_map(|(id, more)| more.then_some(id));
        let mut wanted: BTreeSet<String> = said.chain(with_looks).collect();
        wanted.retain(|id| !self.parts.contains_key(id));
        if !wanted.is_empty() {
            let new = Part::load(conn, &self.site, wanted).await?;
            let new = new.into_iter().map(|(id, part)| (id, Arc::new(part)));
            self.parts.extend(new);
        }
        Ok(())
    }

    pub(crate) async fn learn_part(
        &mut self,
        conn: &mut SqliteConnection,
        id: &str,
    ) -> Result<Arc<Part>, DbError> {
        self.learn_parts(conn, [(id.to_owned(), true)].into())
            .await?;
        Ok(self.part(id).cloned().unwrap_or_default())
    }

    /// The looks of all shared parts that were looked up, by id, with their names.
    pub(crate) fn looks(&self) -> BTreeMap<&str, &str> {
        let all = self.parts.values().flat_map(|part| &part.looks);
        all.map(|(id, name)| (id.as_str(), name.as_str())).collect()
    }

    pub(crate) fn part(&self, id: &str) -> Option<&Arc<Part>> {
        self.parts.get(id)
    }

    pub(crate) fn file(&self, id: &str) -> Option<&File> {
        self.files.get(id)
    }

    /// The file at a path such as `/media/<id>-800.webp`, or with this id.
    pub(crate) fn file_at(&self, path: &str) -> Option<&File> {
        let rest = path.rsplit("media/").next().unwrap_or(path);
        self.files.get(rest.get(..64)?)
    }

    /// The file that somebody names by its short address. What is written behind
    /// it, such as an extension, does not matter.
    pub(crate) fn named(&self, address: &str) -> Option<&File> {
        let rest = address.trim().strip_prefix('/').unwrap_or(address.trim());
        let rest = rest.strip_prefix("media/")?.to_ascii_lowercase();
        let end = rest
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(rest.len());
        let id = match end {
            64 => &rest[..end],
            _ => self.short.get(&rest[..end])?.as_deref()?,
        };
        self.files.get(id)
    }

    /// `media/4k2p6x` for the path of a file, or the path as it is.
    pub(crate) fn shown<'a>(&'a self, path: &'a str) -> &'a str {
        let own = path.starts_with("/media/") || path.len() == 64;
        let file = own.then(|| self.file_at(path)).flatten();
        file.map_or(path, |file| &file.address)
    }

    /// Short address and name of a form or a shared part.
    pub(crate) fn other(&self, id: &str) -> Option<(&str, &str)> {
        let (address, name) = self.others.get(id)?;
        Some((address, name))
    }

    /// `posts/my-post`.
    pub(crate) fn item(&self, id: &str) -> Option<&str> {
        self.items.get(id).map(String::as_str)
    }
}

/// Ids of a site that end like this, of `form` or `part`.
pub(crate) async fn with_tail(
    conn: &mut SqliteConnection,
    site: &str,
    kind: &str,
    tail: &str,
) -> Result<Vec<String>, DbError> {
    let sql = match kind {
        "form" => {
            "SELECT id FROM forms WHERE site_id = ?1 AND substr(id, -length(?2)) = ?2 LIMIT 2"
        }
        _ => {
            "SELECT id FROM pages WHERE site_id = ?1 AND page_kind = 'part' AND deleted_at IS NULL
               AND substr(id, -length(?2)) = ?2 LIMIT 2"
        }
    };
    if tail.len() < SHORT {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar(sql)
        .bind(site)
        .bind(tail.to_ascii_uppercase())
        .fetch_all(conn)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_name_is_as_long_as_it_takes() {
        let ids = [
            "01HSTVD10AAAAAAAAAAAAAW27E",
            "01HSTVD10AAAAAAAAAAAABW27E",
            "x",
        ];
        let all = || ids.iter().copied();
        assert_eq!(tail(ids[0], all()), "aw27e");
        assert_eq!(tail(ids[2], all()), "x");
        assert_eq!(tail("01HSTVD10AAAAAAAAAAAAADTEE", all()), "dtee");
        assert_eq!(tail("über-ü", ["über-ü"].into_iter()), "r-ü");
    }

    #[test]
    fn files_are_found_by_id_and_by_short_address() {
        let id = "ab".repeat(32);
        let (mut whole, mut short) = (BTreeSet::new(), BTreeSet::new());
        let text = format!("![x](media/abc123) /media/{id}-800.webp \"{id}\" beef");
        mentioned(&text, &mut whole, &mut short);
        assert_eq!(whole.into_iter().collect::<Vec<_>>(), [id]);
        assert_eq!(short.into_iter().collect::<Vec<_>>(), ["abc123"]);
    }
}
