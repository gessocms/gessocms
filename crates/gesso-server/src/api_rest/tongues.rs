//! Languages in the public API, for a site with more than one. The answers of
//! every other site stay as they are.

use gesso_core::content::address::url_path;
use gesso_core::content::Site;
use gesso_core::languages::Languages;
use gesso_db::published::{self, PagesIn};
use gesso_db::{translations, DbError};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;

/// The languages of the site that was asked for.
#[derive(Clone, Default)]
pub(crate) struct Tongues {
    site: String,
    all: Languages,
    /// The folder of each but the main one.
    folders: Vec<String>,
}

impl Tongues {
    pub fn of(site: &Site) -> Self {
        let all = Languages::of(&site.settings);
        let folders = all.more().iter().map(|l| gesso_core::languages::folder(l));
        Self {
            site: site.id.clone(),
            folders: folders.collect(),
            all,
        }
    }

    pub fn several(&self) -> bool {
        self.all.several()
    }

    /// The folder of the language that somebody asked for, empty for the main
    /// one. `None` when all of them are wanted.
    pub fn folder(&self, asked: Option<&str>) -> Result<Option<String>, &'static str> {
        let Some(asked) = asked else {
            return Ok(None);
        };
        let lang = self.all.find(asked);
        let lang = lang.ok_or("language must be one of the languages of the site, such as en")?;
        // With one language there is nothing to leave out.
        let folder = self.several().then(|| self.all.folder(lang));
        Ok(folder.map(Option::unwrap_or_default))
    }

    pub fn pages_in<'a>(&'a self, folder: &'a str) -> PagesIn<'a> {
        match folder {
            "" => PagesIn::None(&self.folders),
            folder => PagesIn::Folder(folder),
        }
    }

    pub fn of_page(&self, slug: &str) -> &str {
        self.all.at(slug)
    }

    pub fn of_item(&self, slug: &str) -> &str {
        self.all.of_item(slug)
    }

    /// Say in which language these items are, and where the same is in others.
    pub async fn items(
        &self,
        pool: &SqlitePool,
        base: &str,
        rows: &mut [Value],
    ) -> Result<(), DbError> {
        if !self.several() || rows.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = rows.iter().map(|row| text(row, "id")).collect();
        let mut twins = self.twins(pool, base, &ids).await?;
        for (row, id) in rows.iter_mut().zip(&ids) {
            row["language"] = json!(self.of_item(&text(row, "slug")));
            row["translations"] = twins.remove(id).unwrap_or_default().into();
        }
        Ok(())
    }

    /// [`Self::items`] for pages.
    pub async fn pages(
        &self,
        pool: &SqlitePool,
        base: &str,
        rows: &mut [Value],
    ) -> Result<(), DbError> {
        if !self.several() || rows.is_empty() {
            return Ok(());
        }
        let slugs: Vec<String> = rows.iter().map(|row| text(row, "slug")).collect();
        let asked: Vec<&str> = slugs.iter().map(String::as_str).collect();
        let mut conn = pool.acquire().await?;
        let ids = published::page_ids_at(&mut conn, &self.site, &asked).await?;
        drop(conn);
        let ids: HashMap<String, String> = ids.into_iter().collect();
        let wanted: Vec<String> = ids.values().cloned().collect();
        let mut twins = self.twins(pool, base, &wanted).await?;
        for (row, slug) in rows.iter_mut().zip(&slugs) {
            row["language"] = json!(self.of_page(slug));
            let own = ids.get(slug).and_then(|id| twins.remove(id));
            row["translations"] = own.unwrap_or_default().into();
        }
        Ok(())
    }

    async fn twins(
        &self,
        pool: &SqlitePool,
        base: &str,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<Value>>, DbError> {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut conn = pool.acquire().await?;
        let found = translations::online_twins_in(&mut conn, &self.site, &ids).await?;
        let mut out: HashMap<String, Vec<Value>> = HashMap::new();
        for twin in found {
            out.entry(twin.of).or_default().push(json!({
                "language": twin.lang,
                "slug": twin.slug,
                "url": twin.path.map(|path| format!("{base}{}", url_path(&path))),
            }));
        }
        Ok(out)
    }
}

fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or_default().to_owned()
}
