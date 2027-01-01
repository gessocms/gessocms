//! Which pages, items, shared parts and page designs say the same in another
//! language. See [`gesso_core::languages`] for how an address says its language.
//!
//! Only what has a translation, or is one, has a row. Everything here is empty
//! and costs one look at an index on a site with one language.

use crate::standing::page_changed;
use crate::{item_path, map_db_err, DbError};
use gesso_core::content::{Target, TargetKind};
use gesso_core::languages::{places, Languages, Seen, MORE_KEY};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{BTreeSet, HashMap};

/// One page, item, shared part or design in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    pub target: Target,
    pub site_id: String,
    pub group: String,
    pub lang: String,
    pub original: Option<String>,
    pub seen: Seen,
}

#[derive(sqlx::FromRow)]
struct Row {
    target_id: String,
    target_kind: String,
    site_id: String,
    group_id: String,
    lang: String,
    original_id: Option<String>,
    seen_json: String,
}

impl Row {
    fn read(self) -> Result<Translation, DbError> {
        Ok(Translation {
            target: Target {
                kind: self.target_kind.parse::<TargetKind>()?,
                id: self.target_id,
            },
            site_id: self.site_id,
            group: self.group_id,
            lang: self.lang,
            original: self.original_id,
            seen: serde_json::from_str(&self.seen_json)?,
        })
    }
}

/// The languages of a site.
pub async fn languages_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Languages, DbError> {
    let settings: Option<String> =
        sqlx::query_scalar("SELECT settings_json FROM sites WHERE id = ?")
            .bind(site_id)
            .fetch_optional(conn)
            .await?;
    Ok(match settings {
        Some(settings) => Languages::of(&crate::parse_object(&settings, "settings_json")?),
        None => Languages::default(),
    })
}

/// [`languages_in`] for something of the site, without a word when it has one.
async fn several_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Option<Languages>, DbError> {
    let any: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sites WHERE id = ? AND instr(settings_json, ?) > 0)",
    )
    .bind(site_id)
    .bind(format!("\"{MORE_KEY}\""))
    .fetch_one(&mut *conn)
    .await?;
    if !any {
        return Ok(None);
    }
    let all = languages_in(conn, site_id).await?;
    Ok(all.several().then_some(all))
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Translation>, DbError> {
    let row: Option<Row> = sqlx::query_as("SELECT * FROM translations WHERE target_id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.map(Row::read).transpose()
}

/// Everything in the group of `id`, itself too. Nothing when it has none.
pub async fn group_in(conn: &mut SqliteConnection, id: &str) -> Result<Vec<Translation>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT o.* FROM translations t JOIN translations o ON o.group_id = t.group_id
         WHERE t.target_id = ? ORDER BY o.lang",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(Row::read).collect()
}

/// What the main language of a site has, a part at a time: its `pages`, its
/// shared `parts`, its `templates` or the items of a collection, each with a
/// key to go on from.
pub async fn originals_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    of: &str,
    after: &str,
    limit: i64,
) -> Result<Vec<(Target, String)>, DbError> {
    let named = |kind: &str| {
        format!(
            "SELECT 'page', id, lower(title) || char(1) || id AS key FROM pages
             WHERE site_id = ?1 AND page_kind = '{kind}' AND deleted_at IS NULL AND ?4 = ?4
               AND lower(title) || char(1) || id > ?2
               AND id NOT IN (SELECT target_id FROM translations WHERE original_id IS NOT NULL)
             ORDER BY key LIMIT ?3"
        )
    };
    let folders = languages_in(conn, site_id).await?;
    let folders: Vec<String> = folders
        .more()
        .iter()
        .map(|lang| gesso_core::languages::folder(lang))
        .collect();
    let sql = match of {
        "pages" => "SELECT 'page', id, slug || char(1) AS key FROM pages
             WHERE site_id = ?1 AND page_kind = 'page' AND deleted_at IS NULL
               AND slug || char(1) > ?2
               AND NOT EXISTS (SELECT 1 FROM json_each(?4) f
                               WHERE slug = f.value OR substr(slug, 1, length(f.value) + 1) = f.value || '/')
             ORDER BY key LIMIT ?3"
            .to_owned(),
        "parts" => named("part"),
        "templates" => named("item_template"),
        _ => "SELECT 'item', i.id, i.slug || char(1) AS key FROM items i
              JOIN collections c ON c.id = i.collection_id
              WHERE c.site_id = ?1 AND c.id = ?5 AND i.deleted_at IS NULL AND ?4 = ?4
                AND instr(i.slug, '/') = 0 AND i.slug || char(1) > ?2
              ORDER BY key LIMIT ?3"
            .to_owned(),
    };
    let rows: Vec<(String, String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site_id)
        .bind(after)
        .bind(limit)
        .bind(serde_json::to_string(&folders)?)
        .bind(of)
        .fetch_all(conn)
        .await?;
    let rows = rows.into_iter().map(|(kind, id, key)| match kind.as_str() {
        "item" => (Target::item(&id), key),
        _ => (Target::page(&id), key),
    });
    Ok(rows.collect())
}

/// Every group of a site, without what was seen of the originals.
pub async fn list_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Vec<Translation>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT target_id, target_kind, site_id, group_id, lang, original_id, '{}' AS seen_json
         FROM translations WHERE site_id = ? ORDER BY group_id, lang",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(Row::read).collect()
}

/// Pages in `lang` with something that visitors do not see yet, by address,
/// without what was seen of the originals.
pub async fn unseen_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    lang: &str,
) -> Result<Vec<Translation>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT t.target_id, t.target_kind, t.site_id, t.group_id, t.lang, t.original_id,
                '{}' AS seen_json
         FROM translations t JOIN pages p ON p.id = t.target_id
         WHERE t.site_id = ?1 AND t.lang = ?2 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND (p.published_at IS NULL OR ",
        page_changed!(),
        ") ORDER BY p.slug"
    ))
    .bind(site_id)
    .bind(lang)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(Row::read).collect()
}

/// Whether visitors see a translated page or item, apart from those in `but`.
pub async fn is_any_public_but(
    conn: &mut SqliteConnection,
    site_id: &str,
    but: &[String],
) -> Result<bool, DbError> {
    let main = languages_in(conn, site_id).await?.main().to_owned();
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM translations t
             LEFT JOIN pages p ON p.id = t.target_id AND p.page_kind = 'page'
             LEFT JOIN items i ON i.id = t.target_id
             WHERE t.site_id = ?1 AND t.lang <> ?2
               AND t.target_id NOT IN (SELECT value FROM json_each(?3))
               AND (p.published_at IS NOT NULL AND p.deleted_at IS NULL
                    OR i.published_at IS NOT NULL AND i.deleted_at IS NULL))",
    )
    .bind(site_id)
    .bind(main)
    .bind(serde_json::to_string(but)?)
    .fetch_one(conn)
    .await?)
}

/// `new` says in `lang` what `original` says. The first translation puts the
/// original, which is in `from`, into a group as well.
pub async fn link_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    (original, from): (&Target, &str),
    (new, lang): (&Target, &str),
    seen: &Seen,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO translations (target_id, target_kind, site_id, group_id, lang)
         VALUES (?1, ?2, ?3, ?1, ?4) ON CONFLICT (target_id) DO NOTHING",
    )
    .bind(&original.id)
    .bind(original.kind.as_str())
    .bind(site_id)
    .bind(from)
    .execute(&mut *conn)
    .await?;
    let added = sqlx::query(
        "INSERT INTO translations
             (target_id, target_kind, site_id, group_id, lang, original_id, seen_json)
         SELECT ?1, ?2, site_id, group_id, ?3, ?4, ?5 FROM translations WHERE target_id = ?4",
    )
    .bind(&new.id)
    .bind(new.kind.as_str())
    .bind(lang)
    .bind(&original.id)
    .bind(serde_json::to_string(seen)?)
    .execute(conn)
    .await;
    match added.map_err(map_db_err) {
        Ok(_) => Ok(()),
        Err(DbError::Conflict) => Err(DbError::Refused {
            field: "language",
            message: "There is a translation in this language already.".into(),
        }),
        Err(e) => Err(e),
    }
}

/// A page or an item that is a translation, or has one, stays in its language
/// when it gets another address.
pub async fn check_move_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
    slug: &str,
) -> Result<(), DbError> {
    let Some(own) = get_in(conn, id).await? else {
        return Ok(());
    };
    let all = languages_in(conn, site_id).await?;
    let lang = match own.target.kind {
        TargetKind::Item => all.of_item(slug),
        TargetKind::Page => all.at(slug),
    };
    if !all.several() || lang == own.lang || !gesso_core::content::is_address(slug) {
        return Ok(());
    }
    let message = match all.folder(&own.lang) {
        Some(folder) => format!(
            "This is in {}, so its address starts with {folder}/.",
            all.name(&own.lang)
        ),
        None => format!(
            "This is in {}, so its address cannot start with the code of another language.",
            all.name(&own.lang)
        ),
    };
    Err(DbError::Refused {
        field: "slug",
        message,
    })
}

/// What is in the trash leaves its group, when it is the one in `lang` that says
/// the same as `id`.
pub async fn leave_in(conn: &mut SqliteConnection, id: &str, lang: &str) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM translations
         WHERE group_id = (SELECT group_id FROM translations WHERE target_id = ?1)
           AND lang = ?2 AND target_id <> ?1
           AND NOT EXISTS (SELECT 1 FROM pages p
                           WHERE p.id = translations.target_id AND p.deleted_at IS NULL)
           AND NOT EXISTS (SELECT 1 FROM items i
                           WHERE i.id = translations.target_id AND i.deleted_at IS NULL)",
    )
    .bind(id)
    .bind(lang)
    .execute(conn)
    .await?;
    Ok(())
}

/// Remember what the original said when these texts were translated.
pub async fn saw_in(conn: &mut SqliteConnection, id: &str, seen: &Seen) -> Result<(), DbError> {
    sqlx::query("UPDATE translations SET seen_json = ? WHERE target_id = ?")
        .bind(serde_json::to_string(seen)?)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The site calls its language `from` by the name `to` now.
pub async fn rename_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from: &str,
    to: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE OR IGNORE translations SET lang = ?3 WHERE site_id = ?1 AND lang = ?2")
        .bind(site_id)
        .bind(from)
        .bind(to)
        .execute(conn)
        .await?;
    Ok(())
}

/// The language of a page, a design or a shared part. `None` on a site with one.
pub async fn language_of(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
    slug: &str,
) -> Result<Option<String>, DbError> {
    let spoken = Spoken::load_in(conn, site_id).await?;
    Ok(spoken.map(|spoken| spoken.of(id, slug).to_owned()))
}

/// The language of an item. `None` on a site with one.
pub async fn language_of_item(
    conn: &mut SqliteConnection,
    site_id: &str,
    slug: &str,
) -> Result<Option<String>, DbError> {
    let several = several_in(conn, site_id).await?;
    Ok(several.map(|all| all.of_item(slug).to_owned()))
}

/// What the language of each of these is called, by id and slug. `None` on a
/// site with one.
pub async fn names_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    all: Vec<(&str, &str)>,
) -> Result<Option<Vec<String>>, DbError> {
    let spoken = Spoken::load_in(conn, site_id).await?;
    let name = |spoken: &Spoken, (id, slug)| spoken.site.name(spoken.of(id, slug));
    Ok(spoken.map(|spoken| all.into_iter().map(|one| name(&spoken, one)).collect()))
}

/// [`names_in`] for lists that have no address of what they name: by id, and
/// empty on a site with one language.
pub async fn names_of(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: impl Iterator<Item = &str>,
) -> Result<HashMap<String, String>, DbError> {
    let Some(spoken) = Spoken::load_in(conn, site_id).await? else {
        return Ok(HashMap::new());
    };
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, slug FROM pages WHERE id IN (SELECT value FROM json_each(?1))
         UNION ALL
         SELECT id, slug FROM items WHERE id IN (SELECT value FROM json_each(?1))",
    )
    .bind(serde_json::to_string(&ids.collect::<Vec<_>>())?)
    .fetch_all(conn)
    .await?;
    let name = |id: &str, slug: &str| spoken.site.name(spoken.of(id, slug));
    Ok(rows
        .into_iter()
        .map(|(id, slug)| (id.clone(), name(&id, &slug)))
        .collect())
}

/// Where a page, a design or a shared part would be, for its language: designs
/// and parts have no address, and get the folder of theirs in front.
pub async fn place_of(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
    slug: &str,
) -> Result<String, DbError> {
    if gesso_core::content::is_address(slug) {
        return Ok(slug.to_owned());
    }
    let spoken = Spoken::load_in(conn, site_id).await?;
    Ok(spoken.map_or_else(
        || slug.to_owned(),
        |spoken| spoken.site.put(spoken.of(id, slug), slug),
    ))
}

/// How many items, shared parts and designs a site has in a language, and how
/// many pages that belong to one in another, without those in the trash.
pub async fn count_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    folder: &str,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pages p JOIN translations t ON t.target_id = p.id
                 WHERE p.site_id = ?1 AND p.deleted_at IS NULL AND lower(t.lang) = ?2)
              + (SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE c.site_id = ?1 AND i.deleted_at IS NULL
                   AND substr(i.slug, 1, length(?2) + 1) = ?2 || '/')",
    )
    .bind(site_id)
    .bind(folder)
    .fetch_one(conn)
    .await?)
}

/// A page in the folder of a language.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Housed {
    pub title: String,
    /// Where visitors find it, or where it will be.
    pub slug: String,
    /// There is the same in another language.
    pub tied: bool,
}

/// The pages at or below this folder. They change their language when the site
/// gets the one of the folder, or gives it up. The first few, those with
/// translations before the others, and how many there are.
pub async fn housed_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    folder: &str,
    most: i64,
) -> Result<(Vec<Housed>, i64), DbError> {
    let within =
        |what: &str| format!("({what} = ?2 OR substr({what}, 1, length(?2) + 1) = ?2 || '/')");
    let (draft, live) = (within("slug"), within("published_slug"));
    let of = format!(
        "FROM pages WHERE site_id = ?1 AND deleted_at IS NULL AND page_kind = 'page'
           AND ({draft} OR published_at IS NOT NULL AND {live})"
    );
    let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {of}")))
        .bind(site_id)
        .bind(folder)
        .fetch_one(&mut *conn)
        .await?;
    if count == 0 {
        return Ok((Vec::new(), 0));
    }
    let sql = format!(
        "SELECT title, iif(published_at IS NOT NULL AND {live}, published_slug, slug) AS slug,
                EXISTS (SELECT 1 FROM translations WHERE target_id = pages.id) AS tied
         {of} ORDER BY tied DESC, 2, id LIMIT ?3"
    );
    let first = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site_id)
        .bind(folder)
        .bind(most)
        .fetch_all(conn)
        .await?;
    Ok((first, count))
}

/// The collections with something online in the languages with these folders:
/// the id of each and the folder.
pub async fn filled_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    folders: &[&str],
) -> Result<BTreeSet<(String, String)>, DbError> {
    let found: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.id, f.value FROM collections c CROSS JOIN json_each(?2) f
         WHERE c.site_id = ?1 AND EXISTS (SELECT 1 FROM items i
            WHERE i.collection_id = c.id AND i.published_at IS NOT NULL
              AND i.published_slug > f.value || '/' AND i.published_slug < f.value || '0')",
    )
    .bind(site_id)
    .bind(serde_json::to_string(folders)?)
    .fetch_all(conn)
    .await?;
    Ok(found.into_iter().collect())
}

/// Forget the groups of a language that the site gave up.
pub async fn forget_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    lang: &str,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM translations WHERE site_id = ? AND lower(lang) = lower(?)")
        .bind(site_id)
        .bind(lang)
        .execute(conn)
        .await?;
    Ok(())
}

/// Which page or item somebody finds, and where.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Place {
    pub id: String,
    pub group_id: String,
    pub lang: String,
    pub path: String,
    pub title: String,
    /// Of a draft: where visitors find it, if they do.
    pub live: Option<String>,
}

/// Paths of what has translations: of what visitors can open, or of the drafts.
/// With `only`, of the groups of these ids.
pub async fn places_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    drafts: bool,
    only: Option<&BTreeSet<String>>,
) -> Result<Vec<Place>, DbError> {
    let ids = only.map(serde_json::to_string).transpose()?;
    Ok(
        sqlx::query_as(sqlx::AssertSqlSafe(places_sql(drafts, only.is_some())))
            .bind(site_id)
            .bind(drafts)
            .bind(ids)
            .fetch_all(conn)
            .await?,
    )
}

fn places_sql(drafts: bool, only: bool) -> String {
    // With a plus the site is no reason to go through all that it has.
    let (of, site) = match only {
        true => (
            "(SELECT DISTINCT o.* FROM json_each(?3) v
              CROSS JOIN translations t ON t.target_id = v.value
              CROSS JOIN translations o ON o.group_id = t.group_id)",
            "+t.site_id",
        ),
        false => ("translations", "t.site_id"),
    };
    let pages = format!(
        "SELECT t.target_id AS id, t.group_id, t.lang,
                iif(?2, p.slug, p.published_slug) AS path,
                iif(?2, p.title, p.published_title) AS title,
                iif(?2 AND p.published_at IS NOT NULL, p.published_slug, NULL) AS live
         FROM {of} t CROSS JOIN pages p ON p.id = t.target_id
         WHERE {site} = ?1 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND (?2 OR p.published_at IS NOT NULL)"
    );
    // Nobody reads the texts of an item for its address and what it is called. Most
    // of a site is those, and here it can be all items.
    let (rows, data, live, and_live) = match drafts {
        true => (
            "draft_items",
            "data_json",
            item_path!("c.route", "l.slug"),
            "LEFT JOIN live_items l ON l.collection_id = i.collection_id AND l.item_id = i.id",
        ),
        false => ("live_items", "published_data_json", "NULL", ""),
    };
    format!(
        "{pages}
         UNION ALL
         SELECT t.target_id, t.group_id, t.lang, {path},
                coalesce(nullif(trim(iif(
                    json_extract(d.short_json, '$.' || c.title_field) = '{{}}',
                    (SELECT json_extract(o.{data}, '$.' || c.title_field)
                     FROM items o WHERE o.id = d.item_id),
                    json_extract(d.short_json, '$.' || c.title_field))), ''), ''),
                {live}
         FROM {of} t CROSS JOIN items i INDEXED BY items_belong ON i.id = t.target_id
         CROSS JOIN collections c ON c.id = i.collection_id
         CROSS JOIN {rows} d ON d.collection_id = i.collection_id AND d.item_id = i.id
         {and_live}
         WHERE {site} = ?1 AND c.route IS NOT NULL
         ORDER BY 2, 3",
        path = item_path!("c.route", "d.slug"),
    )
}

/// The groups with something at one of `paths`, as a draft or for visitors, and
/// those of `ids`: what [`places_in`] says of them. It costs by what is asked,
/// and not by how much of the site is translated.
pub async fn places_at_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    drafts: bool,
    paths: &BTreeSet<String>,
    ids: &[&str],
) -> Result<Vec<Place>, DbError> {
    let mut only: BTreeSet<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    if !paths.is_empty() {
        let items: Vec<_> = paths.iter().flat_map(|path| places(path)).collect();
        // From the addresses to the rows, each by an index.
        let there: Vec<String> = sqlx::query_scalar(
            "SELECT p.id FROM json_each(?2) v CROSS JOIN pages p INDEXED BY pages_slug_id_idx
                 ON p.slug = v.value WHERE p.site_id = ?1
             UNION ALL
             SELECT p.id FROM json_each(?2) v CROSS JOIN pages p
                 ON p.site_id = ?1 AND p.published_slug = v.value AND p.published_at IS NOT NULL
             UNION ALL
             SELECT i.id FROM json_each(?3) v
             CROSS JOIN collections c ON c.site_id = ?1 AND c.route = v.value ->> 0
             CROSS JOIN items i ON i.collection_id = c.id AND i.slug = v.value ->> 1
             UNION ALL
             SELECT i.id FROM json_each(?3) v
             CROSS JOIN collections c ON c.site_id = ?1 AND c.route = v.value ->> 0
             CROSS JOIN items i ON i.collection_id = c.id AND i.published_slug = v.value ->> 1
                 AND i.published_at IS NOT NULL",
        )
        .bind(site_id)
        .bind(serde_json::to_string(paths)?)
        .bind(serde_json::to_string(&items)?)
        .fetch_all(&mut *conn)
        .await?;
        only.extend(there);
    }
    match only.is_empty() {
        true => Ok(Vec::new()),
        false => places_in(conn, site_id, drafts, Some(&only)).await,
    }
}

fn waiting_sql(only: bool) -> String {
    let (of, site) = match only {
        true => (
            "(SELECT o.* FROM json_each(?3) v
              CROSS JOIN translations o ON o.group_id = v.value AND +o.lang = ?2)",
            "+t.site_id",
        ),
        false => ("translations", "t.site_id"),
    };
    format!(
        "SELECT t.group_id, p.slug FROM {of} t CROSS JOIN pages p ON p.id = t.target_id
         WHERE {site} = ?1 AND t.lang = ?2 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND p.published_at IS NULL
         UNION ALL
         SELECT t.group_id, {} FROM {of} t
         CROSS JOIN items i INDEXED BY items_belong ON i.id = t.target_id
         CROSS JOIN collections c ON c.id = i.collection_id
         CROSS JOIN draft_items d ON d.collection_id = i.collection_id AND d.item_id = i.id
         WHERE {site} = ?1 AND t.lang = ?2 AND c.route IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM live_items l
                           WHERE l.collection_id = i.collection_id AND l.item_id = i.id)",
        item_path!("c.route", "d.slug"),
    )
}

/// Where the originals in `main` are that visitors cannot open yet, by group.
/// What they say in another language may be online before them. With `only`, of
/// these groups.
pub async fn waiting_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    main: &str,
    only: Option<&BTreeSet<&str>>,
) -> Result<HashMap<String, String>, DbError> {
    let sql = waiting_sql(only.is_some());
    let only = only.map(serde_json::to_string).transpose()?;
    let found: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site_id)
        .bind(main)
        .bind(only)
        .fetch_all(conn)
        .await?;
    Ok(found.into_iter().collect())
}

/// Something that visitors can open in one language, and says the same as `of`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Twin {
    pub of: String,
    pub lang: String,
    pub slug: String,
    /// `None` for an item without a page of its own.
    pub path: Option<String>,
}

/// What is online of the groups of these pages and items, without themselves.
pub async fn online_twins_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: &[&str],
) -> Result<Vec<Twin>, DbError> {
    let sql = concat!(
        "SELECT t.target_id AS of, o.lang, p.published_slug AS slug, p.published_slug AS path
         FROM json_each(?2) v
         CROSS JOIN translations t ON t.target_id = v.value AND t.site_id = ?1
         CROSS JOIN translations o ON o.group_id = t.group_id AND o.target_id <> t.target_id
         CROSS JOIN pages p ON p.id = o.target_id
         WHERE p.page_kind = 'page' AND p.deleted_at IS NULL AND p.published_at IS NOT NULL
         UNION ALL
         SELECT t.target_id, o.lang, i.published_slug, iif(c.route IS NULL, NULL, ",
        item_path!("c.route", "i.published_slug"),
        ") FROM json_each(?2) v
         CROSS JOIN translations t ON t.target_id = v.value AND t.site_id = ?1
         CROSS JOIN translations o ON o.group_id = t.group_id AND o.target_id <> t.target_id
         CROSS JOIN items i ON i.id = o.target_id
         JOIN collections c ON c.id = i.collection_id
         WHERE i.deleted_at IS NULL AND i.published_at IS NOT NULL
         ORDER BY 1, 2"
    );
    Ok(sqlx::query_as(sql)
        .bind(site_id)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(conn)
        .await?)
}

/// Whether one of these is a shared part or a design that visitors see.
pub async fn is_any_live_part_in(
    conn: &mut SqliteConnection,
    ids: &[&str],
) -> Result<bool, DbError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM json_each(?) v CROSS JOIN pages p ON p.id = v.value
         WHERE p.page_kind <> 'page' AND p.published_at IS NOT NULL)";
    let any = sqlx::query_scalar(sql).bind(serde_json::to_string(ids)?);
    Ok(any.fetch_one(conn).await?)
}

/// For each language, what stands in it for something else: the id of each
/// target, and the id of the same in that language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Twins {
    same: HashMap<String, HashMap<String, String>>,
    groups: Vec<Tied>,
}

/// One of a group: the id of the group, its language and its own id.
pub type Tied = (String, String, String);

impl Twins {
    /// The same as `id` in `lang`. `None` when nobody made it.
    #[must_use]
    pub fn of(&self, lang: &str, id: &str) -> Option<&str> {
        self.same.get(lang)?.get(id).map(String::as_str)
    }

    #[must_use]
    pub fn all(&self, lang: &str) -> Option<&HashMap<String, String>> {
        self.same.get(lang)
    }

    #[must_use]
    pub fn into_maps(self) -> HashMap<String, HashMap<String, String>> {
        self.same
    }

    /// The same, and all groups one after the other.
    #[must_use]
    pub fn into_parts(self) -> (HashMap<String, HashMap<String, String>>, Vec<Tied>) {
        (self.same, self.groups)
    }

    pub async fn load(pool: &SqlitePool, site_id: &str) -> Result<Self, DbError> {
        let mut conn = pool.acquire().await?;
        Self::load_in(&mut conn, site_id).await
    }

    /// Those of the items and shared parts of a site. Nothing is read while it
    /// has one language.
    pub async fn load_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Self, DbError> {
        if several_in(conn, site_id).await?.is_none() {
            return Ok(Self::default());
        }
        let rows: Vec<Tied> = sqlx::query_as(
            "SELECT group_id, lang, target_id FROM translations WHERE site_id = ?
             ORDER BY group_id, lang",
        )
        .bind(site_id)
        .fetch_all(conn)
        .await?;
        Ok(Self::of_groups(rows))
    }

    /// Those of the groups of these ids, whatever else the site has.
    pub async fn some_in(
        conn: &mut SqliteConnection,
        site_id: &str,
        ids: &BTreeSet<&str>,
    ) -> Result<Self, DbError> {
        if ids.is_empty() {
            return Ok(Self::default());
        }
        let rows: Vec<Tied> = sqlx::query_as(
            "SELECT DISTINCT o.group_id, o.lang, o.target_id FROM json_each(?2) v
             CROSS JOIN translations t ON t.target_id = v.value AND t.site_id = ?1
             CROSS JOIN translations o ON o.group_id = t.group_id
             ORDER BY 1, 2",
        )
        .bind(site_id)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(conn)
        .await?;
        Ok(Self::of_groups(rows))
    }

    /// `rows` go group by group.
    fn of_groups(rows: Vec<Tied>) -> Self {
        let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            for (_, lang, same) in group {
                let here = out.entry(lang.clone()).or_default();
                let others = group.iter().filter(|(_, _, id)| id != same);
                here.extend(others.map(|(_, _, id)| (id.clone(), same.clone())));
            }
        }
        Self {
            same: out,
            groups: rows,
        }
    }
}

/// The language of each of these pages, designs and parts. A page has it in its
/// address, the others in their row here.
pub(crate) struct Spoken {
    site: Languages,
    rows: HashMap<String, String>,
}

impl Spoken {
    /// `None` on a site with one language.
    pub(crate) async fn load_in(
        conn: &mut SqliteConnection,
        site_id: &str,
    ) -> Result<Option<Self>, DbError> {
        let Some(site) = several_in(conn, site_id).await? else {
            return Ok(None);
        };
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT t.target_id, t.lang FROM translations t JOIN pages p ON p.id = t.target_id
             WHERE t.site_id = ? AND p.page_kind <> 'page'",
        )
        .bind(site_id)
        .fetch_all(conn)
        .await?;
        Ok(Some(Self {
            site,
            rows: rows.into_iter().collect(),
        }))
    }

    /// The folder of a language, or `None` for the main one.
    pub(crate) fn folder(&self, lang: &str) -> Option<String> {
        self.site.folder(lang)
    }

    pub(crate) fn of(&self, id: &str, slug: &str) -> &str {
        match self.rows.get(id) {
            Some(lang) => lang,
            None => self.site.at(slug),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts, Posts};
    use crate::{collections, items, pages, sites};
    use gesso_core::content::{new_id, FieldType, ItemStatus, Page};
    use serde_json::{json, Map};

    async fn site() -> Posts {
        let mut posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        posts.collection.route = Some("blog".into());
        collections::update(&posts.pool, &posts.collection)
            .await
            .unwrap();
        let mut site = sites::get(&posts.pool, &posts.collection.site_id)
            .await
            .unwrap()
            .unwrap();
        site.settings.insert("languages".into(), json!(["pt"]));
        sites::update(&posts.pool, &site).await.unwrap();
        posts
    }

    async fn page(posts: &Posts, slug: &str) -> Target {
        let page = Page {
            id: new_id(),
            site_id: posts.collection.site_id.clone(),
            slug: slug.into(),
            title: format!("Page {slug}"),
            tree: pages::sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        Target::page(&pages::create(&posts.pool, page).await.unwrap().id)
    }

    #[tokio::test]
    async fn a_shared_part_that_visitors_see_is_told_from_a_page() {
        let posts = site().await;
        let (page_, part) = (page(&posts, "a").await, page(&posts, "b").await);
        let ids = [page_.id.as_str(), part.id.as_str()];
        let mut conn = posts.pool.acquire().await.unwrap();
        for (change, any) in [
            (
                "UPDATE pages SET published_at = 1, published_slug = slug, published_title = title,
                     published_tree_json = tree_json, published_seo_json = '{}'",
                false,
            ),
            ("UPDATE pages SET page_kind = 'part' WHERE slug = 'b'", true),
            ("UPDATE pages SET published_at = NULL", false),
        ] {
            sqlx::query(change).execute(&mut *conn).await.unwrap();
            let found = is_any_live_part_in(&mut conn, &ids).await.unwrap();
            assert_eq!(found, any, "{change}");
        }
        assert!(!is_any_live_part_in(&mut conn, &[]).await.unwrap());
    }

    #[tokio::test]
    async fn an_item_in_another_language_stands_in_its_folder() {
        let posts = site().await;
        let site = posts.collection.site_id.clone();
        let hello = posts
            .add("hello", ItemStatus::Published, json!({ "title": "Hello" }))
            .await;
        let ola = posts
            .add("pt/hello", ItemStatus::Published, json!({ "title": "Olá" }))
            .await;
        let mut conn = posts.pool.acquire().await.unwrap();
        let (from, to) = (Target::item(&hello.id), Target::item(&ola.id));
        let seen = Seen::from([("title".into(), "x".into())]);
        link_in(&mut conn, &site, (&from, "en"), (&to, "pt"), &seen)
            .await
            .unwrap();
        for id in [&hello.id, &ola.id] {
            assert_eq!(group_in(&mut conn, id).await.unwrap().len(), 2);
        }
        let found = get_in(&mut conn, &ola.id).await.unwrap().unwrap();
        assert_eq!(
            (found.original.as_deref(), found.seen),
            (Some(&*hello.id), seen)
        );
        let places = places_in(&mut conn, &site, false, None).await.unwrap();
        let places: Vec<_> = places
            .iter()
            .map(|p| (&*p.lang, &*p.path, &*p.title))
            .collect();
        assert_eq!(
            places,
            [
                ("en", "blog/hello", "Hello"),
                ("pt", "pt/blog/hello", "Olá")
            ]
        );
        let twins = Twins::load_in(&mut conn, &site).await.unwrap();
        assert_eq!(twins.of("pt", &hello.id), Some(&*ola.id));
        assert_eq!(twins.of("en", &ola.id), Some(&*hello.id));
        assert_eq!(twins.of("pt", &ola.id), None);
        // Both find it: the check of a new address and the preview of a draft.
        let taken = crate::addresses::in_the_way(&mut conn, &site, "pt/blog/hello", None);
        assert_eq!(taken.await.unwrap().unwrap().id.as_ref(), Some(&ola.id));
        let draft = crate::drafts::at(&mut conn, &site, "pt/blog/hello").await;
        assert_eq!(draft.unwrap(), Some(to.clone()));
        assert_eq!(
            items::live_path_in(&mut conn, &to)
                .await
                .unwrap()
                .as_deref(),
            Some("pt/blog/hello")
        );
        assert_eq!(count_in(&mut conn, &site, "pt").await.unwrap(), 1);
    }

    /// Whatever is asked for is said as in the list of all, for addresses of
    /// drafts, for those that visitors know, and for both kinds of content.
    #[tokio::test]
    async fn groups_are_found_by_their_addresses() {
        let posts = site().await;
        let site = posts.collection.site_id.clone();
        let mut tied = Vec::new();
        for (main, other) in [("", "pt"), ("about", "pt/sobre"), ("a/b", "pt/a/c")] {
            tied.push((page(&posts, main).await, page(&posts, other).await));
        }
        page(&posts, "alone").await;
        for (main, other) in [("hello", "pt/ola"), ("bye", "pt/tchau")] {
            let mut two = Vec::new();
            for slug in [main, other] {
                let title = json!({ "title": slug });
                let item = posts.add(slug, ItemStatus::Published, title).await;
                two.push(Target::item(&item.id));
            }
            tied.push((two.remove(0), two.remove(0)));
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        for (main, other) in &tied {
            let none = Seen::new();
            link_in(&mut conn, &site, (main, "en"), (other, "pt"), &none)
                .await
                .unwrap();
        }
        // Drafts that move away from where visitors find them, one of them to
        // where another one was.
        for change in [
            "UPDATE pages SET published_at = 1, published_slug = slug, published_title = title,
                 published_tree_json = tree_json, published_seo_json = '{}' WHERE slug <> 'a/b'",
            "UPDATE pages SET slug = 'about-us' WHERE slug = 'about'",
            "UPDATE pages SET slug = 'about' WHERE slug = 'a/b'",
            "UPDATE items SET slug = 'good-bye' WHERE slug = 'bye'",
        ] {
            sqlx::query(change).execute(&mut *conn).await.unwrap();
        }
        let all = places_in(&mut conn, &site, true, None).await.unwrap();
        assert_eq!(all.len(), 10);
        let has =
            |place: &Place, path: &str| place.path == path || place.live.as_deref() == Some(path);
        let mut found = 0;
        for path in [
            "",
            "pt",
            "about",
            "about-us",
            "pt/sobre",
            "a/b",
            "pt/a/c",
            "alone",
            "nowhere",
            "blog",
            "blog/hello",
            "pt/blog/ola",
            "blog/bye",
            "blog/good-bye",
            "blog/pt/ola",
            "hello",
        ] {
            let groups: BTreeSet<&str> = (all.iter().filter(|place| has(place, path)))
                .map(|place| &*place.group_id)
                .collect();
            let want = all.iter().filter(|p| groups.contains(&*p.group_id));
            let want: Vec<Place> = want.cloned().collect();
            let paths = BTreeSet::from([path.to_owned()]);
            let got = places_at_in(&mut conn, &site, true, &paths, &[])
                .await
                .unwrap();
            assert_eq!(got, want, "{path}");
            found += got.len();
            let elsewhere = places_at_in(&mut conn, "other", true, &paths, &[]).await;
            assert_eq!(elsewhere.unwrap(), [], "{path}");
        }
        assert_eq!(found, 22);
        for (main, other) in &tied {
            let ids = [&*other.id];
            let got = places_at_in(&mut conn, &site, true, &BTreeSet::new(), &ids).await;
            let got: Vec<String> = got.unwrap().into_iter().map(|place| place.id).collect();
            assert_eq!(got, [main.id.clone(), other.id.clone()]);
        }
        let none = places_at_in(&mut conn, &site, true, &BTreeSet::new(), &[]).await;
        assert_eq!(none.unwrap(), []);

        // The same for what visitors see, and for what goes with a few of them.
        sqlx::query("UPDATE items SET published_at = NULL WHERE slug = 'hello'")
            .execute(&mut *conn)
            .await
            .unwrap();
        let live = places_in(&mut conn, &site, false, None).await.unwrap();
        let waiting = waiting_in(&mut conn, &site, "en", None).await.unwrap();
        assert_eq!((live.len(), waiting.len()), (8, 2));
        let (_, groups) = Twins::load_in(&mut conn, &site).await.unwrap().into_parts();
        assert_eq!(groups.len(), 10);
        for some in tied.chunks(2) {
            let ids: BTreeSet<&str> = some.iter().map(|(_, other)| &*other.id).collect();
            let own = |group: &str| {
                groups
                    .iter()
                    .any(|(g, _, id)| g == group && ids.contains(&**id))
            };
            let list: Vec<&str> = ids.iter().copied().collect();
            let got = places_at_in(&mut conn, &site, false, &BTreeSet::new(), &list).await;
            let want = live.iter().filter(|place| own(&place.group_id));
            assert_eq!(got.unwrap(), want.cloned().collect::<Vec<_>>());

            let all: BTreeSet<&str> = groups.iter().map(|(group, ..)| &**group).collect();
            let few: BTreeSet<&str> = all.into_iter().filter(|group| own(group)).collect();
            let got = waiting_in(&mut conn, &site, "en", Some(&few))
                .await
                .unwrap();
            let want = waiting.iter().filter(|(group, _)| own(group));
            let want = want.map(|(group, path)| (group.clone(), path.clone()));
            assert_eq!(got, want.collect());

            let got = Twins::some_in(&mut conn, &site, &ids).await.unwrap();
            for (main, other) in &tied {
                let here = ids.contains(&*other.id);
                assert_eq!(got.of("en", &other.id), here.then_some(&*main.id));
                assert_eq!(got.of("pt", &main.id), here.then_some(&*other.id));
            }
            let elsewhere = Twins::some_in(&mut conn, "other", &ids).await;
            assert_eq!(elsewhere.unwrap(), Twins::default());
        }
    }

    #[tokio::test]
    async fn a_group_outlives_its_original_and_has_one_of_each_language() {
        let posts = site().await;
        let site = posts.collection.site_id.clone();
        let (about, sobre) = (page(&posts, "about").await, page(&posts, "pt/sobre").await);
        let (acerca, third) = (page(&posts, "acerca").await, page(&posts, "x").await);
        let mut conn = posts.pool.acquire().await.unwrap();
        let none = Seen::new();
        link_in(&mut conn, &site, (&about, "en"), (&sobre, "pt"), &none)
            .await
            .unwrap();
        link_in(&mut conn, &site, (&about, "en"), (&acerca, "es"), &none)
            .await
            .unwrap();
        let twice = link_in(&mut conn, &site, (&about, "en"), (&third, "pt"), &none).await;
        assert!(matches!(
            twice,
            Err(DbError::Refused {
                field: "language",
                ..
            })
        ));
        sqlx::query("DELETE FROM pages WHERE id = ?")
            .bind(&about.id)
            .execute(&mut *conn)
            .await
            .unwrap();
        let left = group_in(&mut conn, &sobre.id).await.unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|t| t.original.is_none()));
    }

    /// The short values of items say the same as the items, whatever those have.
    #[tokio::test]
    async fn places_say_what_their_items_say() {
        // The same, with a look at every item.
        let long_way = format!(
            "SELECT t.target_id AS id, t.group_id, t.lang, iif(?2, {}, {}) AS path,
                    coalesce(nullif(trim(json_extract(iif(?2, i.data_json,
                        i.published_data_json), '$.' || c.title_field)), ''), '') AS title,
                    iif(?2 AND i.published_at IS NOT NULL, {}, NULL) AS live
             FROM translations t JOIN items i ON i.id = t.target_id
             JOIN collections c ON c.id = i.collection_id
             WHERE t.site_id = ?1 AND c.route IS NOT NULL AND i.deleted_at IS NULL
               AND (?2 OR i.published_at IS NOT NULL) ORDER BY 2, 3",
            item_path!("c.route", "i.slug"),
            item_path!("c.route", "i.published_slug"),
            item_path!("c.route", "i.published_slug"),
        );
        let posts = site().await;
        let site = posts.collection.site_id.clone();
        let titles = [
            json!("Hello"),
            json!("  around  "),
            json!("  "),
            json!("é".repeat(400)),
            json!("l".repeat(401)),
            json!(format!(" {} ", "long ".repeat(200))),
            json!("{}"),
            json!(12.50),
            json!(true),
            json!(null),
            json!(["a", "b"]),
            json!({ "a": "b" }),
            json!({}),
        ];
        let mut pairs = Vec::new();
        for at in 0..titles.len() {
            let mut two = Vec::new();
            for folder in ["", "pt/"] {
                let slug = format!("{folder}post-{at}");
                let item = posts.add(&slug, ItemStatus::Published, json!({})).await;
                two.push(Target::item(&item.id));
            }
            pairs.push((two.remove(0), two.remove(0)));
        }
        let mut conn = posts.pool.acquire().await.unwrap();
        for (at, (main, other)) in pairs.iter().enumerate() {
            let none = Seen::new();
            link_in(&mut conn, &site, (main, "en"), (other, "pt"), &none)
                .await
                .unwrap();
            // Each says something else as a draft.
            let next = &titles[(at + 1) % titles.len()];
            for (id, live, draft) in [
                (&main.id, &titles[at], next),
                (&other.id, next, &titles[at]),
            ] {
                sqlx::query(
                    "UPDATE items SET published_data_json = json_object('title', json(?2)),
                         data_json = json_object('title', json(?3)) WHERE id = ?1",
                )
                .bind(id)
                .bind(live.to_string())
                .bind(draft.to_string())
                .execute(&mut *conn)
                .await
                .unwrap();
            }
        }
        for (change, online) in [
            (
                "UPDATE items SET slug = slug || '-new' WHERE slug LIKE '%-3'",
                26,
            ),
            (
                "UPDATE items SET published_at = NULL, published_slug = NULL,
                     published_data_json = NULL, published_seo_json = NULL
                 WHERE slug LIKE 'post-%4' OR slug LIKE 'pt/post-5'",
                24,
            ),
            (
                "UPDATE items SET deleted_at = 5, published_at = NULL, published_slug = NULL,
                     published_data_json = NULL, published_seo_json = NULL
                 WHERE slug LIKE '%post-6'",
                22,
            ),
            ("UPDATE collections SET title_field = NULL", 22),
            ("UPDATE collections SET route = NULL", 0),
        ] {
            sqlx::query(change).execute(&mut *conn).await.unwrap();
            for drafts in [false, true] {
                let want: Vec<Place> = sqlx::query_as(sqlx::AssertSqlSafe(&*long_way))
                    .bind(&site)
                    .bind(drafts)
                    .fetch_all(&mut *conn)
                    .await
                    .unwrap();
                let got = places_in(&mut conn, &site, drafts, None).await.unwrap();
                assert_eq!(got, want, "{change}");
                assert!(drafts || got.len() == online, "{change}: {}", got.len());
                let few: BTreeSet<String> = (pairs.iter().skip(3).take(4))
                    .map(|(main, _)| main.id.clone())
                    .collect();
                let got = places_in(&mut conn, &site, drafts, Some(&few)).await;
                let groups: BTreeSet<&str> = (want.iter().filter(|place| few.contains(&place.id)))
                    .map(|place| &*place.group_id)
                    .collect();
                let want = want.iter().filter(|p| groups.contains(&*p.group_id));
                let want: Vec<Place> = want.cloned().collect();
                let got = got.unwrap().into_iter();
                let got: Vec<Place> = got.filter(|p| groups.contains(&*p.group_id)).collect();
                assert_eq!(got, want, "{change}");
            }
        }
    }

    /// SQLite would rather go through all of the site, which can be thousands.
    #[tokio::test]
    async fn a_few_groups_are_found_without_the_others() {
        let posts = posts(vec![]).await;
        for (sql, small) in [
            (places_sql(false, true), true),
            (places_sql(true, true), true),
            (places_sql(false, false), false),
            (places_sql(true, false), false),
            (waiting_sql(true), true),
            (waiting_sql(false), false),
        ] {
            let plan = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
            let plan = plan.fetch_all(&posts.pool).await.unwrap();
            let plan: Vec<String> = plan
                .iter()
                .map(|row| sqlx::Row::get(row, "detail"))
                .collect();
            let by_site = |step: &String| step.contains("translations_site_idx (site_id=?");
            assert_eq!(!plan.iter().any(by_site), small, "{plan:#?}");
            let by_group = |step: &String| step.contains("(group_id=?");
            assert_eq!(plan.iter().any(by_group), small, "{plan:#?}");
            // Nor does it open an item, which is large, but for a long title.
            let opens =
                |step: &&String| step.starts_with("SEARCH i ") && !step.contains("COVERING");
            assert_eq!(plan.iter().find(opens), None, "{plan:#?}");
            assert!(
                !plan.iter().any(|step| step.starts_with("SCAN i")),
                "{plan:#?}"
            );
        }
    }

    #[tokio::test]
    async fn a_site_with_one_language_has_no_twins() {
        let posts = posts(vec![]).await;
        let twins = Twins::load(&posts.pool, &posts.collection.site_id).await;
        assert_eq!(twins.unwrap(), Twins::default());
    }
}
