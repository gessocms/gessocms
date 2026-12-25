//! Which pages, items, shared parts and page designs say the same in another
//! language. See [`gesso_core::languages`] for how an address says its language.
//!
//! Only what has a translation, or is one, has a row. Everything here is empty
//! and costs one look at an index on a site with one language.

use crate::{item_path, map_db_err, DbError};
use gesso_core::content::{Target, TargetKind};
use gesso_core::languages::{Languages, Seen, MORE_KEY};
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

pub async fn get_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Translation>, DbError> {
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

/// How many pages, items, shared parts and designs a site has in a language
/// with this folder, without those in the trash.
pub async fn count_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    folder: &str,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pages WHERE site_id = ?1 AND deleted_at IS NULL
                   AND (page_kind = 'page' AND (slug = ?2 OR substr(slug, 1, length(?2) + 1) = ?2 || '/')
                        OR page_kind <> 'page' AND id IN (SELECT target_id FROM translations
                            WHERE site_id = ?1 AND lower(lang) = ?2)))
              + (SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE c.site_id = ?1 AND i.deleted_at IS NULL
                   AND substr(i.slug, 1, length(?2) + 1) = ?2 || '/')",
    )
    .bind(site_id)
    .bind(folder)
    .fetch_one(conn)
    .await?)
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
}

/// Paths of what has translations: of what visitors can open, or of the drafts.
/// With `only`, of the groups of these ids.
pub async fn places_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    drafts: bool,
    only: Option<&BTreeSet<String>>,
) -> Result<Vec<Place>, DbError> {
    let of = match only {
        Some(_) => {
            "(SELECT DISTINCT o.* FROM json_each(?3) v
              CROSS JOIN translations t ON t.target_id = v.value
              CROSS JOIN translations o ON o.group_id = t.group_id)"
        }
        None => "translations",
    };
    let sql = format!(
        "SELECT t.target_id AS id, t.group_id, t.lang,
                iif(?2, p.slug, p.published_slug) AS path,
                iif(?2, p.title, p.published_title) AS title
         FROM {of} t CROSS JOIN pages p ON p.id = t.target_id
         WHERE t.site_id = ?1 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND (?2 OR p.published_at IS NOT NULL)
         UNION ALL
         SELECT t.target_id, t.group_id, t.lang, iif(?2, {}, {}),
                coalesce(nullif(trim(json_extract(
                    iif(?2, i.data_json, i.published_data_json), '$.' || c.title_field)), ''), '')
         FROM {of} t CROSS JOIN items i ON i.id = t.target_id
         JOIN collections c ON c.id = i.collection_id
         WHERE t.site_id = ?1 AND c.route IS NOT NULL AND i.deleted_at IS NULL
           AND (?2 OR i.published_at IS NOT NULL)
         ORDER BY 2, 3",
        item_path!("c.route", "i.slug"),
        item_path!("c.route", "i.published_slug"),
    );
    let ids = only.map(serde_json::to_string).transpose()?;
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site_id)
        .bind(drafts)
        .bind(ids)
        .fetch_all(conn)
        .await?)
}

/// For each language, what stands in it for something else: the id of each
/// target, and the id of the same in that language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Twins(HashMap<String, HashMap<String, String>>);

impl Twins {
    /// The same as `id` in `lang`. `None` when nobody made it.
    #[must_use]
    pub fn of(&self, lang: &str, id: &str) -> Option<&str> {
        self.0.get(lang)?.get(id).map(String::as_str)
    }

    #[must_use]
    pub fn all(&self, lang: &str) -> Option<&HashMap<String, String>> {
        self.0.get(lang)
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
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT group_id, lang, target_id FROM translations WHERE site_id = ?
             ORDER BY group_id",
        )
        .bind(site_id)
        .fetch_all(conn)
        .await?;
        let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            for (_, lang, same) in group {
                let here = out.entry(lang.clone()).or_default();
                let others = group.iter().filter(|(_, _, id)| id != same);
                here.extend(others.map(|(_, _, id)| (id.clone(), same.clone())));
            }
        }
        Ok(Self(out))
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
        assert_eq!((found.original.as_deref(), found.seen), (Some(&*hello.id), seen));
        let places = places_in(&mut conn, &site, false, None).await.unwrap();
        let places: Vec<_> = places.iter().map(|p| (&*p.lang, &*p.path, &*p.title)).collect();
        assert_eq!(places, [("en", "blog/hello", "Hello"), ("pt", "pt/blog/hello", "Olá")]);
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
            items::live_path_in(&mut conn, &to).await.unwrap().as_deref(),
            Some("pt/blog/hello")
        );
        assert_eq!(count_in(&mut conn, &site, "pt").await.unwrap(), 1);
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
        assert!(matches!(twice, Err(DbError::Refused { field: "language", .. })));
        sqlx::query("DELETE FROM pages WHERE id = ?")
            .bind(&about.id)
            .execute(&mut *conn)
            .await
            .unwrap();
        let left = group_in(&mut conn, &sobre.id).await.unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|t| t.original.is_none()));
    }

    #[tokio::test]
    async fn a_site_with_one_language_has_no_twins() {
        let posts = posts(vec![]).await;
        let twins = Twins::load(&posts.pool, &posts.collection.site_id).await;
        assert_eq!(twins.unwrap(), Twins::default());
    }
}
