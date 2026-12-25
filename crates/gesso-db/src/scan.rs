//! Going through everything on a site in a fixed order, a piece at a time.
//!
//! For whoever wants every place and not the best ones: see [`crate::search`]
//! for that. The rows only say where something can be. The caller reads those.

use crate::search::{Kind, Status};
use crate::standing::{item_changed, page_changed};
use crate::DbError;
use futures_util::TryStreamExt;
use gesso_core::find::{Query, Room};
use memchr::memmem;
use sqlx::{QueryBuilder, Row as _, Sqlite, SqliteConnection};

/// A part of the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Within<'a> {
    /// The entries of a collection and their design, by its slug.
    Collection(&'a str),
    /// What is at this path or below it, without the outer slashes. An empty
    /// one is everything that has an address.
    Path(&'a str),
}

pub struct Scan<'a> {
    pub site_id: &'a str,
    pub kind: Kind,
    pub within: Option<Within<'a>>,
    pub status: Option<Status>,
    /// Without a description for search engines.
    pub no_description: bool,
    /// In the main language, and not in each of those with these folders.
    pub not_in: &'a [String],
    pub query: Option<&'a Query>,
    /// One of these has to be in it, as it is stored. Empty for everything.
    pub needles: &'a [String],
    /// Go on behind this id.
    pub after: &'a str,
}

/// Something that can have a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    /// Visitors see something else than the draft.
    pub changed: bool,
}

#[derive(Debug, Default)]
pub struct Scanned {
    pub rows: Vec<Row>,
    /// The last id that was looked at, when this stopped before the end.
    pub next: Option<String>,
}

/// Up to `most` rows by id. Reads no more than about `room` bytes of content,
/// and takes off what it read.
pub async fn scan_in(
    conn: &mut SqliteConnection,
    scan: &Scan<'_>,
    most: usize,
    room: &mut usize,
) -> Result<Scanned, DbError> {
    let mut out = Scanned::default();
    let mut qb = QueryBuilder::new("");
    match scan.kind {
        Kind::Menu => return Ok(out),
        Kind::Item => {
            qb.push(concat!(
                "SELECT i.id, ",
                item_changed!(),
                ", i.slug, i.data_json, i.seo_json, i.published_data_json, i.published_seo_json
                 FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE c.site_id = "
            ));
            qb.push_bind(scan.site_id);
            qb.push(" AND i.deleted_at IS NULL AND i.id > ");
            qb.push_bind(scan.after);
            match scan.within {
                None => {}
                Some(Within::Collection(slug)) => {
                    qb.push(" AND c.slug = ").push_bind(slug);
                }
                Some(Within::Path("")) => {
                    qb.push(" AND c.route IS NOT NULL");
                }
                Some(Within::Path(path)) => {
                    qb.push(concat!(
                        " AND substr(",
                        crate::item_path!("c.route", "i.slug"),
                        " || '/', 1, length("
                    ));
                    qb.push_bind(path).push(") + 1) = ").push_bind(path);
                    qb.push(" || '/'");
                }
            }
            if scan.no_description {
                qb.push(
                    " AND c.route IS NOT NULL
                      AND coalesce(json_extract(i.seo_json, '$.description'), '') = ''",
                );
            }
            if !scan.not_in.is_empty() {
                qb.push(" AND instr(i.slug, '/') = 0");
                push_not_in(&mut qb, "i.id", scan.not_in);
            }
        }
        Kind::Media => {
            // Files have no path, state or description for search engines.
            if scan.within.is_some()
                || scan.status.is_some()
                || scan.no_description
                || !scan.not_in.is_empty()
            {
                return Ok(out);
            }
            qb.push(
                "SELECT m.id, 0, '', m.original_name || char(10) || m.alt, '', '', '' FROM media m
                 WHERE m.id > ",
            );
            qb.push_bind(scan.after);
        }
        kind => {
            qb.push(concat!(
                "SELECT p.id, ",
                page_changed!(),
                ", p.slug || char(10) || p.title, p.seo_json, p.tree_json,
                   p.published_seo_json, p.published_tree_json
                 FROM pages p WHERE p.site_id = "
            ));
            qb.push_bind(scan.site_id);
            qb.push(" AND p.deleted_at IS NULL AND p.page_kind = ");
            qb.push_bind(kind.page_kind());
            qb.push(" AND p.id > ").push_bind(scan.after);
            match scan.within {
                None => {}
                Some(Within::Collection(slug)) => {
                    qb.push(
                        " AND p.id IN (SELECT template_page_id FROM collections WHERE site_id = ",
                    );
                    qb.push_bind(scan.site_id).push(" AND slug = ");
                    qb.push_bind(slug).push(")");
                }
                Some(Within::Path(_)) if kind != Kind::Page => return Ok(out),
                Some(Within::Path("")) => {}
                Some(Within::Path(path)) => {
                    qb.push(" AND substr(p.slug || '/', 1, length(");
                    qb.push_bind(path).push(") + 1) = ").push_bind(path);
                    qb.push(" || '/'");
                }
            }
            if scan.no_description {
                if kind != Kind::Page {
                    return Ok(out);
                }
                qb.push(" AND coalesce(json_extract(p.seo_json, '$.description'), '') = ''");
            }
            if !scan.not_in.is_empty() {
                for folder in scan.not_in {
                    qb.push(" AND p.slug <> ").push_bind(folder.clone());
                    qb.push(" AND instr(p.slug, ")
                        .push_bind(format!("{folder}/"));
                    qb.push(") <> 1");
                }
                push_not_in(&mut qb, "p.id", scan.not_in);
            }
        }
    }
    if let Some(status) = scan.status {
        qb.push(status.sql(scan.kind));
    }
    qb.push(" ORDER BY 1");
    let needles: Vec<memmem::Finder> = (scan.needles.iter())
        .map(|needle| memmem::Finder::new(needle.as_bytes()))
        .collect();
    let mut words = Room::default();
    let mut last = scan.after.to_owned();
    let mut rows = qb.build().fetch(conn);
    while let Some(stored) = rows.try_next().await? {
        // There is at least one more, and no room for it.
        if out.rows.len() >= most || *room == 0 {
            out.next = Some(last);
            return Ok(out);
        }
        let changed: bool = stored.try_get(1)?;
        let mut texts: Vec<&str> = Vec::with_capacity(5);
        for at in 2..if changed { 7 } else { 5 } {
            texts.extend(stored.try_get::<Option<&str>, _>(at)?);
        }
        let size: usize = texts.iter().map(|text| text.len()).sum();
        *room = room.saturating_sub(size.max(1));
        let id: &str = stored.try_get(0)?;
        id.clone_into(&mut last);
        let named = needles.is_empty()
            || (texts.iter()).any(|text| {
                let has = |needle: &memmem::Finder| needle.find(text.as_bytes()).is_some();
                needles.iter().any(has)
            });
        let said = named
            && scan.query.is_none_or(|query| {
                words.clear();
                for text in &texts {
                    match text.starts_with('{') {
                        true => words.json(text, None),
                        false => words.title(text),
                    }
                }
                query.look(&words).is_some()
            });
        if said {
            let id = last.clone();
            out.rows.push(Row { id, changed });
        }
    }
    Ok(out)
}

/// Only originals that are not in as many languages as there are `folders`.
fn push_not_in(qb: &mut QueryBuilder<Sqlite>, id: &str, folders: &[String]) {
    qb.push(" AND ").push(id).push(
        " NOT IN (SELECT target_id FROM translations WHERE original_id IS NOT NULL)
          AND (SELECT count(*) FROM translations t
               JOIN translations o ON o.group_id = t.group_id AND o.target_id <> t.target_id
               WHERE t.target_id = ",
    );
    qb.push(id).push(") < ").push_bind(folders.len() as i64);
}
