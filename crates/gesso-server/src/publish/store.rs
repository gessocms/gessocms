//! What a publish remembers for the next one, in a small SQLite file beside the
//! folder of the site.
//!
//! A build of the whole site reads all of it and writes back what it changed. A
//! small publish ([`super::short`]) asks for a few pages: which ones show an item,
//! and what each list had. The file follows from the site, so losing it costs a
//! full build and nothing else. It is written after the folder is complete, and
//! says for which build it is.

use super::build::{Cache, PageEntry, Whole};
use super::lookup::Kept;
use super::media::{Copied, Copies};
use super::out_dir::{self, Stamp};
use super::site::Uses;
use super::PublishError;
use gesso_core::content::address::Source as Address;
use gesso_db::DbError;
use gesso_render::{ListRead, Outside, PageMeta};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteRow, SqliteSynchronous};
use sqlx::{ConnectOptions, Connection, FromRow, SqliteConnection};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Deref;
use std::path::Path;
use tokio_stream::StreamExt;

/// Another number is another file: what is there is thrown away.
const VERSION: i64 = 6;
/// Files from before `uses`, from before `links` and from before `ties` can be taken
/// along.
const BEFORE_USES: i64 = 3;
const BEFORE_LINKS: i64 = 4;
const BEFORE_TIES: i64 = 5;
/// Rows that go to SQLite in one piece.
const PART: usize = 256;
/// Rows whose text is in memory together while they are read.
const AT_ONCE: usize = 1024;

const TABLES: &str = "
CREATE TABLE meta (k TEXT PRIMARY KEY, v TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE pages (
    path    TEXT PRIMARY KEY,
    first   TEXT NOT NULL,
    nr      INTEGER NOT NULL,
    owner   TEXT NOT NULL,
    title   TEXT,
    outside TEXT,
    entry   TEXT NOT NULL
);
CREATE INDEX pages_first ON pages (first, nr);
CREATE INDEX pages_owner ON pages (owner, nr, first);
CREATE INDEX pages_outside ON pages (outside) WHERE outside IS NOT NULL;
CREATE TABLE maps (place TEXT NOT NULL, path TEXT NOT NULL, map TEXT NOT NULL,
    PRIMARY KEY (place, path)) WITHOUT ROWID;
CREATE INDEX maps_path ON maps (path);
CREATE TABLE shows (path TEXT NOT NULL, item TEXT NOT NULL, PRIMARY KEY (path, item)) WITHOUT ROWID;
CREATE INDEX shows_item ON shows (item, path);
CREATE TABLE families (id INTEGER PRIMARY KEY, collection TEXT NOT NULL, read TEXT NOT NULL);
CREATE TABLE questions (
    id      INTEGER PRIMARY KEY,
    family  INTEGER NOT NULL,
    page    INTEGER NOT NULL,
    current TEXT,
    got     TEXT NOT NULL
);
CREATE INDEX questions_of ON questions (family, current);
CREATE TABLE asks (path TEXT NOT NULL, question INTEGER NOT NULL, PRIMARY KEY (path, question)) WITHOUT ROWID;
CREATE INDEX asks_question ON asks (question, path);
CREATE TABLE brings (item TEXT NOT NULL, media TEXT NOT NULL, PRIMARY KEY (item, media)) WITHOUT ROWID;
CREATE INDEX brings_media ON brings (media, item);
CREATE TABLE moved (source TEXT PRIMARY KEY, leads TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE others (rel TEXT PRIMARY KEY, hash TEXT NOT NULL, stamp TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE packed (rel TEXT PRIMARY KEY, stamp TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE media (name TEXT PRIMARY KEY, copied TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE rooms (folder TEXT NOT NULL, nr INTEGER NOT NULL, kept TEXT NOT NULL, PRIMARY KEY (folder, nr));
";

/// Which files of the library are placed on which pages, by the hash that names
/// them. Those that items bring along are in `brings`.
const USES: &str = "
CREATE TABLE uses (path TEXT NOT NULL, media TEXT NOT NULL, PRIMARY KEY (path, media)) WITHOUT ROWID;
CREATE INDEX uses_media ON uses (media, path);
";

/// `uses` of the pages that are there.
const FILL_USES: &str = "
INSERT OR IGNORE INTO uses (path, media)
    SELECT p.path, substr(i.value, 8, 64) FROM pages p, json_each(p.entry, '$.uses.images') i
    WHERE i.value LIKE '/media/%';
";

/// Which pages have a link to which address of the site, written as in `moved`.
const LINKS: &str = "
CREATE TABLE links (path TEXT NOT NULL, link TEXT NOT NULL, PRIMARY KEY (path, link)) WITHOUT ROWID;
CREATE INDEX links_link ON links (link, path);
";

/// Links are written in many ways, so SQL cannot fill the table. The next build is
/// one of everything and makes each page again, which another program does anyway.
/// Files that come out the same stay.
const FILL_LINKS: &str = "
UPDATE meta SET v = json_set(v, '$.plain', json('false')) WHERE k = 'whole';
UPDATE pages SET entry = json_set(entry, '$.key', '');
";

/// What the site says of each group that is the same in several languages, see
/// `Voices::ties`, and the language of each list, by its folder.
const TIES: &str = "
CREATE TABLE ties (grp TEXT PRIMARY KEY, said TEXT NOT NULL) WITHOUT ROWID;
ALTER TABLE families ADD COLUMN folder TEXT NOT NULL DEFAULT '';
";

/// A map that knows which of its entries are not in the file yet.
#[derive(Debug)]
pub(super) struct Table<V> {
    all: HashMap<String, V>,
    touched: HashSet<String>,
}

impl<V> Default for Table<V> {
    fn default() -> Self {
        Self {
            all: HashMap::new(),
            touched: HashSet::new(),
        }
    }
}

impl<V> Deref for Table<V> {
    type Target = HashMap<String, V>;

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

impl<V> Table<V> {
    /// As it is in the file.
    pub(super) fn stored(all: HashMap<String, V>) -> Self {
        Self {
            all,
            touched: HashSet::new(),
        }
    }

    pub(super) fn take(self) -> HashMap<String, V> {
        self.all
    }

    /// These are in the file too.
    pub(super) fn know(&mut self, more: HashMap<String, V>) {
        self.all.extend(more);
    }

    pub(super) fn insert(&mut self, key: String, value: V) {
        self.touched.insert(key.clone());
        self.all.insert(key, value);
    }

    pub(super) fn remove(&mut self, key: &str) -> Option<V> {
        let gone = self.all.remove(key)?;
        self.touched.insert(key.to_owned());
        Some(gone)
    }

    pub(super) fn retain(&mut self, mut keep: impl FnMut(&str, &V) -> bool) {
        let touched = &mut self.touched;
        self.all.retain(|key, value| {
            let keep = keep(key, value);
            if !keep {
                touched.insert(key.clone());
            }
            keep
        });
    }

    pub(super) fn extend(&mut self, more: impl IntoIterator<Item = (String, V)>) {
        for (key, value) in more {
            self.insert(key, value);
        }
    }

    /// What is new or different, and the keys of what is gone.
    fn news(&self) -> (Vec<(&str, &V)>, Vec<&str>) {
        let mut new = Vec::new();
        let mut gone = Vec::new();
        for key in &self.touched {
            match self.all.get(key) {
                Some(value) => new.push((key.as_str(), value)),
                None => gone.push(key.as_str()),
            }
        }
        (new, gone)
    }
}

/// The file of one site, open.
pub(super) struct Store(pub(super) SqliteConnection);

fn text<T: Serialize>(value: &T) -> Result<String, PublishError> {
    Ok(serde_json::to_string(value).map_err(DbError::from)?)
}

fn value<T: DeserializeOwned>(text: &str) -> Result<T, PublishError> {
    serde_json::from_str(text).map_err(|error| PublishError::Store(error.to_string()))
}

/// Says whether the file itself is broken, or something else is in the way, such
/// as a full disk.
fn failed(error: sqlx::Error) -> PublishError {
    /// `SQLITE_CORRUPT` and `SQLITE_NOTADB`, the lowest byte of the code.
    const BROKEN: [i32; 2] = [11, 26];
    let is_broken = match &error {
        sqlx::Error::Database(error) => {
            let code = error.code().and_then(|code| code.parse::<i32>().ok());
            code.is_some_and(|code| BROKEN.contains(&(code & 0xff)))
        }
        sqlx::Error::ColumnDecode { .. } | sqlx::Error::Decode(_) => true,
        _ => false,
    };
    match is_broken {
        true => PublishError::Store(error.to_string()),
        false => PublishError::Db(DbError::from(error)),
    }
}

impl Store {
    /// The file at `path`, when there is one that this version wrote.
    pub(super) async fn open(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let mut store = Self(Self::options(path).connect().await.ok()?);
        let version = sqlx::query_scalar::<_, i64>("PRAGMA user_version");
        let fits = match version.fetch_one(&mut store.0).await {
            Ok(VERSION) => true,
            Ok(before @ (BEFORE_USES | BEFORE_LINKS | BEFORE_TIES)) => {
                let uses = match before {
                    BEFORE_USES => format!("{USES} {FILL_USES}"),
                    _ => String::new(),
                };
                let links = match before {
                    BEFORE_TIES => String::new(),
                    _ => format!(
                        "{LINKS} {FILL_LINKS} DROP INDEX pages_owner;
                         CREATE INDEX pages_owner ON pages (owner, nr, first);"
                    ),
                };
                let more = format!(
                    "BEGIN IMMEDIATE; {uses} {links} {TIES}
                     PRAGMA user_version = {VERSION}; COMMIT;"
                );
                store.raw(more).await.is_ok()
            }
            _ => false,
        };
        if !fits {
            store.close().await;
            return None;
        }
        Some(store)
    }

    fn options(path: &Path) -> SqliteConnectOptions {
        SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // Whole after a power cut, but maybe from before the last publish.
            // That is noticed by its build.
            .synchronous(SqliteSynchronous::Normal)
    }

    /// Take a broken one away. The next build is one of everything.
    pub(super) fn remove(path: &Path) -> std::io::Result<()> {
        for behind in ["", "-wal", "-shm"] {
            let mut name = path.as_os_str().to_owned();
            name.push(behind);
            match std::fs::remove_file(name) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// An empty one, in the place of what is there.
    async fn new(path: &Path) -> Result<Self, PublishError> {
        Self::remove(path)?;
        let mut store = Self(Self::options(path).connect().await.map_err(failed)?);
        let made = format!(
            "BEGIN; {TABLES} {USES} {LINKS} {TIES} PRAGMA user_version = {VERSION}; COMMIT;"
        );
        store.raw(made).await?;
        Ok(store)
    }

    async fn raw(&mut self, sql: String) -> Result<(), PublishError> {
        let done = sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(&mut self.0);
        done.await.map(drop).map_err(failed)
    }

    /// From here on nothing counts until [`Self::finish`].
    pub(super) async fn begin(&mut self) -> Result<(), PublishError> {
        self.raw("BEGIN IMMEDIATE".into()).await
    }

    /// All of it is about this build.
    pub(super) async fn finish(&mut self, build: &str, whole: &Whole) -> Result<(), PublishError> {
        let meta = json!([["build", text(&build)?], ["whole", text(whole)?]]);
        let sql = "INSERT OR REPLACE INTO meta (k, v)
             SELECT value ->> 0, value ->> 1 FROM json_each(?)";
        run(&mut self.0, sql, &text(&meta)?).await?;
        self.raw("COMMIT".into()).await
    }

    pub(super) async fn close(self) {
        let _ = self.0.close().await;
    }

    async fn meta<T: DeserializeOwned>(&mut self, key: &str) -> Result<Option<T>, PublishError> {
        let found = sqlx::query_scalar::<_, String>("SELECT v FROM meta WHERE k = ?");
        let found = found.bind(key).fetch_optional(&mut self.0).await;
        found.map_err(failed)?.as_deref().map(value).transpose()
    }

    /// The build that it describes. Empty when there is none.
    pub(super) async fn build(&mut self) -> Result<String, PublishError> {
        Ok(self.meta("build").await?.unwrap_or_default())
    }

    pub(super) async fn whole(&mut self) -> Result<Whole, PublishError> {
        Ok(self.meta("whole").await?.unwrap_or_default())
    }

    /// Two columns of text. `args` go to `?1` as a list.
    async fn pairs<V: DeserializeOwned + Send>(
        &mut self,
        sql: &'static str,
        args: &[impl Serialize],
    ) -> Result<HashMap<String, V>, PublishError> {
        let mut rows = sqlx::query_as::<_, (String, String)>(sql)
            .bind(text(&args)?)
            .fetch(&mut self.0);
        let mut out = HashMap::new();
        // The text of a large site is many times what is kept of it.
        let mut part = Vec::new();
        loop {
            let row = rows.next().await.transpose().map_err(failed)?;
            let is_last = row.is_none();
            part.extend(row);
            if part.len() < AT_ONCE && !is_last {
                continue;
            }
            let found = super::parallel(&part, |(_, found)| value(found));
            for ((key, _), found) in part.drain(..).zip(found) {
                out.insert(key, found?);
            }
            if is_last {
                return Ok(out);
            }
        }
    }

    /// One column of text.
    async fn words(&mut self, sql: &'static str, arg: String) -> Result<Vec<String>, PublishError> {
        let rows = sqlx::query_scalar(sql).bind(arg);
        rows.fetch_all(&mut self.0).await.map_err(failed)
    }

    async fn all(&mut self) -> Result<Cache, PublishError> {
        let build = self.build().await?;
        let whole = self.whole().await?;
        let nothing: [&str; 0] = [];
        let pages = "SELECT path, entry FROM pages WHERE ?1 IS NOT NULL";
        let pages: HashMap<String, PageEntry> = self.pairs(pages, &nothing).await?;
        let media = "SELECT name, copied FROM media WHERE ?1 IS NOT NULL";
        let media: HashMap<String, Copied> = self.pairs(media, &nothing).await?;
        let packed = "SELECT rel, stamp FROM packed WHERE ?1 IS NOT NULL";
        let packed: HashMap<String, Stamp> = self.pairs(packed, &nothing).await?;
        let others = "SELECT rel, json_array(hash, json(stamp)) FROM others WHERE ?1 IS NOT NULL";
        let others: HashMap<String, (String, Stamp)> = self.pairs(others, &nothing).await?;
        let rooms = "SELECT folder, kept FROM rooms ORDER BY folder, nr";
        let rooms = sqlx::query_as::<_, (String, String)>(rooms);
        let mut lookup: BTreeMap<String, Vec<Kept>> = BTreeMap::new();
        for (folder, kept) in rooms.fetch_all(&mut self.0).await.map_err(failed)? {
            lookup.entry(folder).or_default().push(value(&kept)?);
        }
        Ok(Cache {
            build,
            pages: Table::stored(pages),
            media: media.into_iter().collect(),
            others: Table::stored(others),
            packed: Table::stored(packed),
            lookup,
            whole,
            brings: HashMap::new(),
            moved: Vec::new(),
            ties: Vec::new(),
            stored: true,
            part: false,
        })
    }

    /// Everything, when it is about the site in `root`.
    pub(super) async fn load(path: &Path, root: &Path) -> Option<Cache> {
        let mut store = Self::open(path).await?;
        let build = store.build().await.unwrap_or_default();
        let fits = !build.is_empty()
            && out_dir::live_build(root)
                .is_some_and(|live| live == build || out_dir::is_unfinished(root));
        let cache = match fits {
            true => store.all().await.ok(),
            false => None,
        };
        store.close().await;
        cache
    }

    /// Write what `cache` has that the file has not.
    pub(super) async fn save(path: &Path, cache: &Cache) -> Result<(), PublishError> {
        let mut store = match cache.stored {
            true => Self::open(path).await,
            false => None,
        };
        let mut store = match store.take() {
            Some(store) => store,
            // It was there a moment ago. The next publish makes another one.
            None if cache.stored => return Ok(()),
            None => Self::new(path).await?,
        };
        let saved = async {
            let before = store.whole().await?;
            store.begin().await?;
            store.write(cache, &before).await?;
            store.finish(&cache.build, &cache.whole).await
        };
        let saved = saved.await;
        store.close().await;
        saved
    }

    /// No page and no file is different. What the site was compared with can be,
    /// and what items bring that no page shows.
    pub(super) async fn note(path: &Path, cache: &Cache) -> Result<(), PublishError> {
        let Some(mut store) = Self::open(path).await else {
            return Ok(());
        };
        let noted = async {
            let before = store.whole().await?;
            if before == cache.whole || store.build().await? != cache.build {
                return Ok(());
            }
            store.begin().await?;
            store.write_outside(cache, &before).await?;
            store.finish(&cache.build, &cache.whole).await
        };
        let noted = noted.await;
        store.close().await;
        noted
    }

    /// Everything of `cache` but the build. `before` is what the file says of
    /// the whole site.
    pub(super) async fn write(
        &mut self,
        cache: &Cache,
        before: &Whole,
    ) -> Result<(), PublishError> {
        let conn = &mut self.0;
        write_pages(conn, cache).await?;
        write_files(conn, cache).await?;
        self.write_outside(cache, before).await?;
        let conn = &mut self.0;
        let rooms = cache.lookup.iter().flat_map(|(folder, rooms)| {
            let rooms = rooms.iter().enumerate();
            rooms.map(move |(nr, kept)| Ok(json!([folder, nr, text(kept)?])))
        });
        let rooms: Vec<Value> = rooms.collect::<Result<_, PublishError>>()?;
        run(conn, "DELETE FROM rooms WHERE ? IS NOT NULL", "").await?;
        let sql = "INSERT INTO rooms (folder, nr, kept)
             SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?)";
        run(conn, sql, &text(&rooms)?).await
    }

    /// What is not of one page or file: the hashes of it are in [`Whole`].
    async fn write_outside(&mut self, cache: &Cache, before: &Whole) -> Result<(), PublishError> {
        let conn = &mut self.0;
        if cache.whole.brings != before.brings {
            run(conn, "DELETE FROM brings WHERE ? IS NOT NULL", "").await?;
            insert_brings(conn, cache.brings.iter()).await?;
        }
        if cache.whole.moved != before.moved {
            run(conn, "DELETE FROM moved WHERE ? IS NOT NULL", "").await?;
            let sql = "INSERT INTO moved (source, leads)
                 SELECT value ->> 0, value ->> 1 FROM json_each(?)";
            run(conn, sql, &text(&cache.moved)?).await?;
        }
        if cache.whole.ties != before.ties {
            run(conn, "DELETE FROM ties WHERE ? IS NOT NULL", "").await?;
            for part in cache.ties.chunks(AT_ONCE) {
                insert_ties(conn, part).await?;
            }
        }
        Ok(())
    }

    /// The pages of `cache` that are new or different, and those that went.
    pub(super) async fn write_pages(&mut self, cache: &Cache) -> Result<(), PublishError> {
        write_pages(&mut self.0, cache).await
    }

    /// Its other files.
    pub(super) async fn write_files(&mut self, cache: &Cache) -> Result<(), PublishError> {
        write_files(&mut self.0, cache).await
    }

    /// What these items ask for in the place of what they did.
    pub(super) async fn write_brings(
        &mut self,
        brings: &HashMap<String, Vec<String>>,
        items: &[&String],
    ) -> Result<(), PublishError> {
        let sql = "DELETE FROM brings WHERE item IN (SELECT value FROM json_each(?))";
        run(&mut self.0, sql, &text(&items)?).await?;
        let brings = items.iter().filter_map(|item| brings.get_key_value(*item));
        insert_brings(&mut self.0, brings).await
    }
}

async fn insert_ties(
    conn: &mut SqliteConnection,
    ties: &[impl Serialize],
) -> Result<(), PublishError> {
    let sql = "INSERT INTO ties (grp, said) SELECT value ->> 0, value ->> 1 FROM json_each(?)";
    run(conn, sql, &text(&ties)?).await
}

async fn insert_brings(
    conn: &mut SqliteConnection,
    brings: impl Iterator<Item = (&String, &Vec<String>)>,
) -> Result<(), PublishError> {
    let brings: Vec<(&String, &String)> = brings
        .flat_map(|(item, media)| media.iter().map(move |id| (item, id)))
        .collect();
    let sql = "INSERT OR IGNORE INTO brings (item, media)
         SELECT value ->> 0, value ->> 1 FROM json_each(?)";
    run(conn, sql, &text(&brings)?).await
}

/// A page that is in the store.
#[derive(Debug, FromRow)]
pub(super) struct There {
    pub first: String,
    pub nr: u32,
    pub owner: String,
    /// Of a page that is not of an item.
    pub title: Option<String>,
}

/// A list that a page asked for, see [`super::build::Asked`].
#[derive(Debug, FromRow)]
pub(super) struct Known {
    pub id: i64,
    pub page: u32,
    pub current: Option<String>,
    pub got: String,
}

/// What files that list all pages say of one, see `Site::list_files`.
#[derive(Debug)]
pub(super) struct Listed {
    pub is_item: bool,
    pub meta: PageMeta,
}

/// That part of a [`PageEntry`].
#[derive(Deserialize)]
struct Entry {
    meta: PageMeta,
}

/// What a small publish asks. Nearly everything goes by an index.
impl Store {
    async fn rows<T>(&mut self, sql: &'static str, arg: String) -> Result<Vec<T>, PublishError>
    where
        T: for<'r> FromRow<'r, SqliteRow> + Send + Unpin,
    {
        let rows = sqlx::query_as(sql).bind(arg).fetch_all(&mut self.0);
        rows.await.map_err(failed)
    }

    pub(super) async fn entries(
        &mut self,
        paths: &[impl Serialize],
    ) -> Result<HashMap<String, PageEntry>, PublishError> {
        let sql = "SELECT path, entry FROM pages WHERE path IN (SELECT value FROM json_each(?1))";
        self.pairs(sql, paths).await
    }

    pub(super) async fn there(
        &mut self,
        paths: &[impl Serialize],
    ) -> Result<Vec<There>, PublishError> {
        let sql = "SELECT first, nr, owner, title FROM pages
             WHERE path IN (SELECT value FROM json_each(?1))";
        self.rows(sql, text(&paths)?).await
    }

    /// All pages of these items.
    pub(super) async fn there_of(
        &mut self,
        owners: &[impl Serialize],
    ) -> Result<Vec<There>, PublishError> {
        let sql = "SELECT first, nr, owner, title FROM pages
             WHERE owner IN (SELECT value FROM json_each(?1)) ORDER BY first, nr";
        self.rows(sql, text(&owners)?).await
    }

    /// Paths of the pages that have one of these items on them, or would have if
    /// it was there. One more than `most` when there are more.
    pub(super) async fn showing(
        &mut self,
        items: &[impl Serialize],
        most: usize,
    ) -> Result<BTreeSet<String>, PublishError> {
        let sql = "SELECT DISTINCT path FROM shows
             WHERE item IN (SELECT value FROM json_each(?1 ->> 0)) LIMIT ?1 ->> 1";
        let arg = text(&(text(&items)?, most + 1))?;
        Ok(self.words(sql, arg).await?.into_iter().collect())
    }

    /// Paths of the pages that name one of these items in another way than now, by the
    /// id and `Hashes::name_of`. No more than `most`.
    pub(super) async fn naming(
        &mut self,
        items: &[(&String, String)],
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        // `!` is the letter after the space.
        let sql = "SELECT DISTINCT s.path FROM json_each(?1 ->> 0) v CROSS JOIN shows s
                 ON s.item > '~' || (v.value ->> 0) || ' ' AND s.item < '~' || (v.value ->> 0) || '!'
             WHERE s.item <> '~' || (v.value ->> 0) || ' ' || (v.value ->> 1) || '.'
             LIMIT ?1 ->> 1";
        self.words(sql, text(&(text(&items)?, most))?).await
    }

    /// Whether pages name this item, and all of them in this way.
    pub(super) async fn is_named(&mut self, id: &String, name: &str) -> Result<bool, PublishError> {
        let sql = "SELECT path FROM shows WHERE item = ?1 LIMIT 1";
        let there = self.words(sql, name_as(id, name)).await?;
        Ok(!there.is_empty() && self.naming(&[(id, name.to_owned())], 1).await?.is_empty())
    }

    /// [`Self::showing`] of the pages in one language only, by its folder. `folders`
    /// are those of all languages but the main one, which has none. `names`: also of
    /// those that only name one.
    pub(super) async fn showing_in(
        &mut self,
        folder: &str,
        folders: &[&str],
        items: &[impl Serialize],
        names: bool,
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT path
             FROM (SELECT s.path, iif(instr(s.path, '/') = 0, s.path,
                                      substr(s.path, 1, instr(s.path, '/') - 1)) AS first
                   FROM json_each(?1 ->> 0) v CROSS JOIN shows s
                     ON s.item = v.value
                     OR (?1 ->> 4 AND s.item > '~' || v.value || ' '
                                  AND s.item < '~' || v.value || '!'))
             WHERE iif(first IN (SELECT value FROM json_each(?1 ->> 1)), first, '') = ?1 ->> 2
             LIMIT ?1 ->> 3";
        let arg = text(&(text(&items)?, text(&folders)?, folder, most, names))?;
        self.words(sql, arg).await
    }

    /// Paths of the pages with one of these lists.
    pub(super) async fn asking(&mut self, questions: &[i64]) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT path FROM asks
             WHERE question IN (SELECT value FROM json_each(?1))";
        self.words(sql, text(&questions)?).await
    }

    /// Every list of the site, once for all its pages and items around it, with the
    /// folder of its language.
    pub(super) async fn families(&mut self) -> Result<Vec<(i64, String, ListRead)>, PublishError> {
        let all =
            sqlx::query_as::<_, (i64, String, String)>("SELECT id, folder, read FROM families");
        let all = all.fetch_all(&mut self.0).await.map_err(failed)?;
        let all = all.into_iter();
        all.map(|(id, folder, read)| Ok((id, folder, value(&read)?)))
            .collect()
    }

    /// Every group that is the same in several languages, and what the site said of it.
    pub(super) async fn all_ties(&mut self) -> Result<BTreeMap<String, String>, PublishError> {
        let rows = "SELECT grp, said FROM ties WHERE ?1 IS NOT NULL";
        let rows: Vec<(String, String)> = self.rows(rows, String::new()).await?;
        Ok(rows.into_iter().collect())
    }

    /// The same of these groups.
    pub(super) async fn ties_of(
        &mut self,
        groups: &[&String],
    ) -> Result<HashMap<String, String>, PublishError> {
        let sql = "SELECT grp, said FROM ties WHERE grp IN (SELECT value FROM json_each(?1))";
        let rows: Vec<(String, String)> = self.rows(sql, text(&groups)?).await?;
        Ok(rows.into_iter().collect())
    }

    /// Put what the site says of these groups in the place of what it did, and forget
    /// those that are gone.
    pub(super) async fn write_ties(
        &mut self,
        ties: &BTreeMap<String, Option<String>>,
    ) -> Result<(), PublishError> {
        let all: Vec<&String> = ties.keys().collect();
        let sql = "DELETE FROM ties WHERE grp IN (SELECT value FROM json_each(?))";
        run(&mut self.0, sql, &text(&all)?).await?;
        let there = ties.iter();
        let there = there.filter_map(|(group, said)| Some((group, said.as_ref()?)));
        insert_ties(&mut self.0, &there.collect::<Vec<_>>()).await
    }

    /// The old addresses that lead to one of these.
    pub(super) async fn leading(&mut self, to: &[&String]) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT source FROM moved WHERE leads IN (SELECT value FROM json_each(?1))";
        self.words(sql, text(&to)?).await
    }

    /// All lists of a family, but no more than `most`.
    pub(super) async fn all_questions(
        &mut self,
        family: i64,
        most: usize,
    ) -> Result<Vec<Known>, PublishError> {
        let sql = "SELECT id, page, current, got FROM questions WHERE family = ?1 ->> 0
             LIMIT ?1 ->> 1";
        self.rows(sql, text(&(family, most))?).await
    }

    /// The lists of a family that are not like most of it, and those around `items` or
    /// around none. And one of the others, that is not around one of `but`.
    pub(super) async fn questions_apart(
        &mut self,
        family: i64,
        items: &[impl Serialize],
        but: &[impl Serialize],
    ) -> Result<(Vec<Known>, Option<Known>), PublishError> {
        let most = "SELECT got FROM questions WHERE family = ?1 ->> 0
             GROUP BY got ORDER BY count(*) DESC, got LIMIT 1";
        let most = self.words(most, text(&(family,))?).await?;
        let arg = text(&(family, most.first(), text(&items)?, text(&but)?))?;
        let apart = "SELECT id, page, current, got FROM questions
             WHERE family = ?1 ->> 0
               AND (got <> ?1 ->> 1 OR current IS NULL
                    OR current IN (SELECT value FROM json_each(?1 ->> 2)))";
        let apart = self.rows(apart, arg.clone()).await?;
        let one = "SELECT id, page, current, got FROM questions
             WHERE family = ?1 ->> 0 AND got = ?1 ->> 1
               AND current NOT IN (SELECT value FROM json_each(?1 ->> 2))
               AND current NOT IN (SELECT value FROM json_each(?1 ->> 3)) LIMIT 1";
        let mut one: Vec<Known> = self.rows(one, arg).await?;
        Ok((apart, one.pop()))
    }

    /// The lists of a family around these items, and those around none.
    pub(super) async fn questions(
        &mut self,
        family: i64,
        around: &BTreeSet<String>,
    ) -> Result<Vec<Known>, PublishError> {
        let sql = "SELECT id, page, current, got FROM questions
             WHERE family = ?1 ->> 0 AND current IN (SELECT value FROM json_each(?1 ->> 1))
             UNION ALL
             SELECT id, page, current, got FROM questions
             WHERE family = ?1 ->> 0 AND current IS NULL";
        self.rows(sql, text(&(family, text(around)?))?).await
    }

    pub(super) async fn questions_by_id(
        &mut self,
        ids: &[i64],
    ) -> Result<Vec<Known>, PublishError> {
        let sql = "SELECT id, page, current, got FROM questions
             WHERE id IN (SELECT value FROM json_each(?1))";
        self.rows(sql, text(&ids)?).await
    }

    /// Ids of the items with a list of this family that had one of `items` in it. No
    /// more than `most`.
    pub(super) async fn currents_showing(
        &mut self,
        family: i64,
        items: &BTreeSet<String>,
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT q.current FROM json_each(?1 ->> 1) v
             CROSS JOIN shows s ON s.item = v.value
             CROSS JOIN asks a ON a.path = s.path
             CROSS JOIN questions q ON q.id = a.question
             WHERE q.family = ?1 ->> 0 AND q.current IS NOT NULL LIMIT ?1 ->> 2";
        self.words(sql, text(&(family, text(items)?, most))?).await
    }

    /// Titles of the pages at these paths. Not of items.
    pub(super) async fn titles(
        &mut self,
        paths: &BTreeSet<String>,
    ) -> Result<Vec<(String, String)>, PublishError> {
        let sql = "SELECT path, title FROM pages
             WHERE path IN (SELECT value FROM json_each(?1)) AND nr = 1 AND title IS NOT NULL";
        self.rows(sql, text(paths)?).await
    }

    /// Where these old addresses lead.
    pub(super) async fn moved(
        &mut self,
        sources: &[String],
    ) -> Result<HashMap<String, String>, PublishError> {
        let sql = "SELECT source, leads FROM moved
             WHERE source IN (SELECT value FROM json_each(?1))";
        let rows: Vec<(String, String)> = self.rows(sql, text(&sources)?).await?;
        Ok(rows.into_iter().collect())
    }

    /// Every old address, and where it leads.
    pub(super) async fn all_moved(&mut self) -> Result<HashMap<String, String>, PublishError> {
        let sql = "SELECT source, leads FROM moved WHERE ?1 IS NOT NULL";
        let rows: Vec<(String, String)> = self.rows(sql, String::new()).await?;
        Ok(rows.into_iter().collect())
    }

    /// Put these old addresses in the place of what they were, and forget those
    /// that lead nowhere now.
    pub(super) async fn write_moved(
        &mut self,
        moved: &BTreeMap<String, Option<String>>,
    ) -> Result<(), PublishError> {
        let all: Vec<&String> = moved.keys().collect();
        let sql = "DELETE FROM moved WHERE source IN (SELECT value FROM json_each(?))";
        run(&mut self.0, sql, &text(&all)?).await?;
        let led = moved
            .iter()
            .filter_map(|(from, to)| Some((from, to.as_ref()?)));
        let led: Vec<(&String, &String)> = led.collect();
        let sql = "INSERT INTO moved (source, leads)
             SELECT value ->> 0, value ->> 1 FROM json_each(?)";
        run(&mut self.0, sql, &text(&led)?).await
    }

    /// Paths of the pages with a link to one of these addresses, which are written
    /// as in `moved`. No more than `most`.
    pub(super) async fn linking(
        &mut self,
        links: &[&String],
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT path FROM links
             WHERE link IN (SELECT value FROM json_each(?1 ->> 0)) LIMIT ?1 ->> 1";
        self.words(sql, text(&(text(&links)?, most))?).await
    }

    /// Where every page and item is, by its id.
    pub(super) async fn addresses(&mut self) -> Result<HashMap<String, String>, PublishError> {
        let sql = "SELECT owner, first FROM pages INDEXED BY pages_owner
             WHERE nr = 1 AND ?1 IS NOT NULL";
        let rows: Vec<(String, String)> = self.rows(sql, String::new()).await?;
        Ok(rows.into_iter().collect())
    }

    /// The paths of all pages.
    pub(super) async fn paths(&mut self) -> Result<HashSet<String>, PublishError> {
        let all = self.words("SELECT path FROM pages WHERE ?1 IS NOT NULL", String::new());
        Ok(all.await?.into_iter().collect())
    }

    /// The files besides pages and media, and the hash of each.
    pub(super) async fn all_others(&mut self) -> Result<HashMap<String, String>, PublishError> {
        let sql = "SELECT rel, hash FROM others WHERE ?1 IS NOT NULL";
        let rows: Vec<(String, String)> = self.rows(sql, String::new()).await?;
        Ok(rows.into_iter().collect())
    }

    /// Whether an old address leads to one of these paths.
    pub(super) async fn is_led_to(&mut self, paths: &[&String]) -> Result<bool, PublishError> {
        let sql = "SELECT source FROM moved
             WHERE leads IN (SELECT value FROM json_each(?1)) LIMIT 1";
        Ok(!self.words(sql, text(&paths)?).await?.is_empty())
    }

    /// What the pages need from elsewhere, without these pages: each once for a language,
    /// with its folder. `folders` are those of all languages but the main one.
    pub(super) async fn outside(
        &mut self,
        but: impl Iterator<Item = &String>,
        folders: &[&str],
    ) -> Result<Vec<(String, Outside)>, PublishError> {
        let but: Vec<&String> = but.collect();
        let sql =
            "SELECT DISTINCT iif(first IN (SELECT value FROM json_each(?1 ->> 1)), first, ''),
                    outside
             FROM (SELECT path, outside,
                          iif(instr(path, '/') = 0, path, substr(path, 1, instr(path, '/') - 1))
                              AS first
                   FROM pages)
             WHERE outside IS NOT NULL
               AND path NOT IN (SELECT value FROM json_each(?1 ->> 0))";
        let arg = text(&(text(&but)?, text(&folders)?))?;
        let all: Vec<(String, String)> = self.rows(sql, arg).await?;
        let all = all.into_iter();
        all.map(|(folder, own)| Ok((folder, value(&own)?)))
            .collect()
    }

    pub(super) async fn media(&mut self, names: &[&str]) -> Result<Copies, PublishError> {
        let sql = "SELECT name, copied FROM media
             WHERE name IN (SELECT value FROM json_each(?1))";
        Ok(self.pairs(sql, names).await?.into_iter().collect())
    }

    pub(super) async fn others(
        &mut self,
        names: &[String],
    ) -> Result<HashMap<String, (String, Stamp)>, PublishError> {
        let sql = "SELECT rel, json_array(hash, json(stamp)) FROM others
             WHERE rel IN (SELECT value FROM json_each(?1))";
        self.pairs(sql, names).await
    }

    pub(super) async fn packed(
        &mut self,
        names: &[String],
    ) -> Result<HashMap<String, Stamp>, PublishError> {
        let sql = "SELECT rel, stamp FROM packed
             WHERE rel IN (SELECT value FROM json_each(?1))";
        self.pairs(sql, names).await
    }

    /// Files of the library that these items ask for, and no other item.
    pub(super) async fn brought_only_by(
        &mut self,
        items: &[impl Serialize],
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT media FROM brings b
             WHERE item IN (SELECT value FROM json_each(?1))
               AND NOT EXISTS (SELECT 1 FROM brings o WHERE o.media = b.media
                               AND o.item NOT IN (SELECT value FROM json_each(?1)))";
        self.words(sql, text(&items)?).await
    }

    /// Whether an item asks for one of these files, or a page has it on it.
    pub(super) async fn has_file(
        &mut self,
        files: &BTreeSet<String>,
    ) -> Result<bool, PublishError> {
        Ok(!self.bringing(files, 1).await?.is_empty() || !self.using(files, 1).await?.is_empty())
    }

    /// Ids of the items that ask for one of these files. No more than `most`.
    pub(super) async fn bringing(
        &mut self,
        files: &BTreeSet<String>,
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT item FROM brings
             WHERE media IN (SELECT value FROM json_each(?1 ->> 0)) LIMIT ?1 ->> 1";
        self.words(sql, text(&(text(files)?, most))?).await
    }

    /// Those of these files that no item but these asks for.
    pub(super) async fn brought_by_none_but(
        &mut self,
        items: &[impl Serialize],
        files: &[impl Serialize],
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT value FROM json_each(?1 ->> 0) v
             WHERE NOT EXISTS (SELECT 1 FROM brings o WHERE o.media = v.value
                               AND o.item NOT IN (SELECT value FROM json_each(?1 ->> 1)))";
        self.words(sql, text(&(text(&files)?, text(&items)?))?)
            .await
    }

    /// Those of these files that a page has on it. The pages with these ids do not
    /// count.
    pub(super) async fn placed(
        &mut self,
        files: &[String],
        but: &[impl Serialize],
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT media FROM uses
             WHERE media IN (SELECT value FROM json_each(?1 ->> 0))
               AND path NOT IN (SELECT path FROM pages
                                WHERE owner IN (SELECT value FROM json_each(?1 ->> 1)))";
        self.words(sql, text(&(text(&files)?, text(&but)?))?).await
    }

    /// What all pages use that are not of items, but for the files, without the pages
    /// with these ids.
    pub(super) async fn uses_but(
        &mut self,
        but: &[impl Serialize],
    ) -> Result<Vec<Uses>, PublishError> {
        let sql = "SELECT DISTINCT json_remove(entry -> '$.uses', '$.images', '$.aliases')
             FROM pages WHERE title IS NOT NULL AND nr = 1
               AND owner NOT IN (SELECT value FROM json_each(?1))";
        let all = self.words(sql, text(&but)?).await?;
        all.iter().map(|uses| value(uses)).collect()
    }

    /// Paths of the pages below these ones, but for their own further pages. No more
    /// than `most` for each.
    pub(super) async fn below(
        &mut self,
        paths: &BTreeSet<&String>,
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let mut all = Vec::new();
        for path in paths {
            // `0` is the letter after `/`.
            let sql = "SELECT path FROM pages
                 WHERE path > ?1 ->> 0 || '/' AND path < ?1 ->> 0 || '0' AND first <> ?1 ->> 0
                 LIMIT ?1 ->> 1";
            all.extend(self.words(sql, text(&(path, most))?).await?);
        }
        Ok(all)
    }

    /// Paths of the pages with one of these files on them, but for what their
    /// items bring along. No more than `most`.
    pub(super) async fn using(
        &mut self,
        files: &BTreeSet<String>,
        most: usize,
    ) -> Result<Vec<String>, PublishError> {
        let sql = "SELECT DISTINCT path FROM uses
             WHERE media IN (SELECT value FROM json_each(?1 ->> 0)) LIMIT ?1 ->> 1";
        self.words(sql, text(&(text(files)?, most))?).await
    }

    /// Names of the copies that the site has of these files, in all sizes.
    pub(super) async fn copies_of(
        &mut self,
        files: &[String],
    ) -> Result<Vec<String>, PublishError> {
        // Behind the hash comes `.` or `-`, and `/` is the letter after both.
        let sql = "SELECT m.name FROM json_each(?1) v CROSS JOIN media m
             ON m.name > v.value AND m.name < v.value || '/'";
        self.words(sql, text(&files)?).await
    }

    /// The site does not have these copies any more.
    pub(super) async fn drop_copies(&mut self, names: &[String]) -> Result<(), PublishError> {
        let sql = "DELETE FROM media WHERE name IN (SELECT value FROM json_each(?))";
        run(&mut self.0, sql, &text(&names)?).await
    }

    /// The folder of each room of the search box, its number, and how many pages it has.
    pub(super) async fn room_sizes(&mut self) -> Result<Vec<(String, i64, i64)>, PublishError> {
        let sql = "SELECT folder, nr, json_array_length(kept, '$.pages') FROM rooms
             WHERE ?1 IS NOT NULL ORDER BY folder, nr";
        self.rows(sql, String::new()).await
    }

    /// These rooms of one language.
    pub(super) async fn rooms(
        &mut self,
        folder: &str,
        numbers: &BTreeSet<usize>,
    ) -> Result<BTreeMap<usize, Kept>, PublishError> {
        let sql = "SELECT nr, kept FROM rooms
             WHERE folder = ?1 ->> 0 AND nr IN (SELECT value FROM json_each(?1 ->> 1))";
        let rows: Vec<(i64, String)> = self.rows(sql, text(&(folder, text(numbers)?))?).await?;
        let rows = rows.into_iter();
        rows.map(|(nr, kept)| Ok((usize::try_from(nr).unwrap_or(usize::MAX), value(&kept)?)))
            .collect()
    }

    /// The files of every room, in their order, by the folder of the language.
    pub(super) async fn room_files(
        &mut self,
    ) -> Result<BTreeMap<String, Vec<gesso_render::Room>>, PublishError> {
        let sql = "SELECT folder, kept ->> '$.files' FROM rooms WHERE ?1 IS NOT NULL
             ORDER BY folder, nr";
        let rows: Vec<(String, String)> = self.rows(sql, String::new()).await?;
        let mut all: BTreeMap<String, Vec<gesso_render::Room>> = BTreeMap::new();
        for (folder, files) in rows {
            all.entry(folder).or_default().push(value(&files)?);
        }
        Ok(all)
    }

    pub(super) async fn write_rooms(
        &mut self,
        rooms: &[(String, usize, Kept)],
    ) -> Result<(), PublishError> {
        for (folder, nr, kept) in rooms {
            let sql = "UPDATE rooms SET kept = ?1 ->> 2
                 WHERE folder = ?1 ->> 0 AND nr = ?1 ->> 1";
            run(&mut self.0, sql, &text(&(folder, nr, text(kept)?))?).await?;
        }
        Ok(())
    }

    /// How many pages the sitemap has.
    pub(super) async fn mapped(&mut self) -> Result<usize, PublishError> {
        let all = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM maps");
        let all = all.fetch_one(&mut self.0).await.map_err(failed)?;
        Ok(usize::try_from(all).unwrap_or(usize::MAX))
    }

    /// The path of each page in the sitemap and what that says of it, those of these
    /// collections one after the other.
    pub(super) async fn mapped_pages(
        &mut self,
        places: &[String],
    ) -> Result<Vec<(String, String)>, PublishError> {
        let mut all = Vec::new();
        for place in places {
            let own = "SELECT path, map FROM maps WHERE place = ?1 ORDER BY path";
            let own: Vec<(String, String)> = self.rows(own, place.clone()).await?;
            all.extend(own);
        }
        Ok(all)
    }

    /// The first page of every source, in no order.
    pub(super) async fn listed(&mut self) -> Result<Vec<Listed>, PublishError> {
        let sql = "SELECT title IS NULL, entry FROM pages WHERE nr = CAST(? AS INTEGER)";
        let all: Vec<(bool, String)> = self.rows(sql, "1".into()).await?;
        let all = super::parallel(&all, |(is_item, entry)| {
            let Entry { meta } = value(entry)?;
            let is_item = *is_item;
            Ok(Listed { is_item, meta })
        });
        all.into_iter().collect()
    }

    /// What the sitemap says of all pages, those of these collections one after
    /// the other.
    pub(super) async fn sitemap(&mut self, places: &[String]) -> Result<String, PublishError> {
        let mut all = String::new();
        for place in places {
            let own = "SELECT group_concat(map, '' ORDER BY path) FROM maps WHERE place = ?";
            let own = sqlx::query_scalar::<_, Option<String>>(own).bind(place);
            let own = own.fetch_one(&mut self.0).await.map_err(failed)?;
            all.push_str(&own.unwrap_or_default());
        }
        Ok(all)
    }
}

/// How `shows` has an item that a page only names. `name` is `Hashes::name_of`.
pub(super) fn name_as(id: &str, name: &str) -> String {
    format!("~{id} {name}.")
}

/// How an old address would be written that this link of a page follows.
fn named(link: &str) -> Option<String> {
    Address::parse(link).ok().map(|source| source.text())
}

/// Which file of the library an address on a page is.
pub(super) fn hash_in(src: &str) -> Option<&str> {
    src.strip_prefix("/media/")?.get(..64)
}

/// Pages that are new or different, with what they show, and those that went.
async fn write_pages(conn: &mut SqliteConnection, cache: &Cache) -> Result<(), PublishError> {
    let (mut pages, gone) = cache.pages.news();
    if pages.is_empty() && gone.is_empty() {
        return Ok(());
    }
    pages.sort_unstable_by_key(|(path, _)| *path);
    if cache.stored {
        let away: Vec<&str> = pages.iter().map(|(path, _)| *path).chain(gone).collect();
        for part in away.chunks(PART) {
            let part = text(&part)?;
            for sql in [
                "DELETE FROM shows WHERE path IN (SELECT value FROM json_each(?))",
                "DELETE FROM asks WHERE path IN (SELECT value FROM json_each(?))",
                "DELETE FROM uses WHERE path IN (SELECT value FROM json_each(?))",
                "DELETE FROM links WHERE path IN (SELECT value FROM json_each(?))",
                "DELETE FROM maps WHERE path IN (SELECT value FROM json_each(?))",
                "DELETE FROM pages WHERE path IN (SELECT value FROM json_each(?))",
            ] {
                run(conn, sql, &part).await?;
            }
        }
    }
    for part in pages.chunks(PART) {
        let rows = super::parallel(part, |(path, page)| {
            let beside = page.beside.as_deref();
            let outside = &page.meta.outside;
            let outside = (*outside != Default::default()).then(|| text(outside));
            Ok::<_, PublishError>(json!([
                path,
                beside.map_or("", |b| &b.first),
                beside.map_or(1, |b| b.nr),
                beside.map_or("", |b| &b.owner),
                beside.and_then(|b| b.title.as_ref()),
                outside.transpose()?,
                text(page)?,
            ]))
        });
        let rows: Vec<Value> = rows.into_iter().collect::<Result<_, _>>()?;
        let sql = "INSERT INTO pages (path, first, nr, owner, title, outside, entry)
             SELECT value ->> 0, value ->> 1, value ->> 2, value ->> 3, value ->> 4,
                    value ->> 5, value ->> 6 FROM json_each(?)";
        run(conn, sql, &text(&rows)?).await?;
        let (mut maps, mut shows, mut asks) = (Vec::new(), Vec::new(), Vec::new());
        let uses = part.iter().flat_map(|(path, page)| {
            let media = page.uses.images.iter().filter_map(|src| hash_in(src));
            media.map(move |media| json!([path, media]))
        });
        let uses: Vec<Value> = uses.collect();
        let links = part.iter().flat_map(|(path, page)| {
            let links = page.reads.links.iter().filter_map(|link| named(link));
            links.map(move |link| json!([path, link]))
        });
        let links: Vec<Value> = links.collect();
        let (mut questions, mut families) = (BTreeMap::new(), BTreeMap::new());
        for (path, page) in part {
            let Some(beside) = page.beside.as_deref() else {
                continue;
            };
            maps.extend(
                beside
                    .map
                    .iter()
                    .map(|map| json!([beside.place, path, map])),
            );
            shows.extend(beside.shows.iter().map(|item| json!([path, item])));
            for asked in &beside.asks {
                asks.push(json!([path, asked.id]));
                let read = || json!([asked.family, asked.collection, asked.read, asked.folder]);
                families.entry(asked.family).or_insert_with(read);
                let own = || json!([asked.id, asked.family, asked.page, asked.current, asked.got]);
                questions.entry(asked.id).or_insert_with(own);
            }
        }
        let questions: Vec<Value> = questions.into_values().collect();
        let families: Vec<Value> = families.into_values().collect();
        for (sql, rows) in [
            (
                "INSERT INTO maps (place, path, map)
                 SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?)",
                &maps,
            ),
            (
                "INSERT OR IGNORE INTO shows (path, item)
                 SELECT value ->> 0, value ->> 1 FROM json_each(?)",
                &shows,
            ),
            (
                "INSERT OR IGNORE INTO asks (path, question)
                 SELECT value ->> 0, value ->> 1 FROM json_each(?)",
                &asks,
            ),
            (
                "INSERT OR IGNORE INTO uses (path, media)
                 SELECT value ->> 0, value ->> 1 FROM json_each(?)",
                &uses,
            ),
            (
                "INSERT OR IGNORE INTO links (path, link)
                 SELECT value ->> 0, value ->> 1 FROM json_each(?)",
                &links,
            ),
            (
                "INSERT OR IGNORE INTO families (id, collection, read, folder)
                 SELECT value ->> 0, value ->> 1, value ->> 2, value ->> 3 FROM json_each(?)",
                &families,
            ),
            (
                "INSERT INTO questions (id, family, page, current, got)
                 SELECT value ->> 0, value ->> 1, value ->> 2, value ->> 3, value ->> 4
                 FROM json_each(?) WHERE true
                 ON CONFLICT (id) DO UPDATE SET got = excluded.got",
                &questions,
            ),
        ] {
            if !rows.is_empty() {
                run(conn, sql, &text(rows)?).await?;
            }
        }
    }
    if !cache.part && cache.stored {
        for sql in [
            "DELETE FROM questions WHERE id NOT IN (SELECT question FROM asks) AND ? IS NOT NULL",
            "DELETE FROM families WHERE id NOT IN (SELECT family FROM questions) AND ? IS NOT NULL",
        ] {
            run(conn, sql, "").await?;
        }
    }
    Ok(())
}

/// The files besides the pages.
async fn write_files(conn: &mut SqliteConnection, cache: &Cache) -> Result<(), PublishError> {
    let (new, gone) = cache.others.news();
    let new: Vec<Value> = new
        .into_iter()
        .map(|(rel, (hash, stamp))| Ok(json!([rel, hash, text(stamp)?])))
        .collect::<Result<_, PublishError>>()?;
    let sql = "INSERT OR REPLACE INTO others (rel, hash, stamp)
         SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?)";
    run(conn, sql, &text(&new)?).await?;
    let sql = "DELETE FROM others WHERE rel IN (SELECT value FROM json_each(?))";
    run(conn, sql, &text(&gone)?).await?;

    let (new, gone) = cache.packed.news();
    let new: Vec<Value> = new
        .into_iter()
        .map(|(rel, stamp)| Ok(json!([rel, text(stamp)?])))
        .collect::<Result<_, PublishError>>()?;
    let sql = "INSERT OR REPLACE INTO packed (rel, stamp)
         SELECT value ->> 0, value ->> 1 FROM json_each(?)";
    run(conn, sql, &text(&new)?).await?;
    let sql = "DELETE FROM packed WHERE rel IN (SELECT value FROM json_each(?))";
    run(conn, sql, &text(&gone)?).await?;

    let media: Vec<Value> = (cache.media.iter())
        .map(|(name, copied)| Ok(json!([name, text(copied)?])))
        .collect::<Result<_, PublishError>>()?;
    let sql = "INSERT INTO media (name, copied)
         SELECT value ->> 0, value ->> 1 FROM json_each(?) WHERE true
         ON CONFLICT (name) DO UPDATE SET copied = excluded.copied
         WHERE copied <> excluded.copied";
    run(conn, sql, &text(&media)?).await?;
    if !cache.part {
        let names: Vec<&String> = cache.media.keys().collect();
        let sql = "DELETE FROM media WHERE name NOT IN (SELECT value FROM json_each(?))";
        run(conn, sql, &text(&names)?).await?;
    }
    Ok(())
}

async fn run(
    conn: &mut SqliteConnection,
    sql: &'static str,
    arg: &str,
) -> Result<(), PublishError> {
    let done = sqlx::query(sql).bind(arg).execute(conn).await;
    done.map(drop).map_err(failed)
}
