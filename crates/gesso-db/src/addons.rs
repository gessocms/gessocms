//! Add-ons of a site, as files, and the blocks they bring. What is in a file is
//! checked by [`gesso_render::addon`] before it is stored here.

use crate::usage::{self, Usage};
use crate::{now_ms, DbError};
use gesso_core::addons::{self, BLOCK, FIELDS, OPTIONS};
use gesso_core::changes::{extras_from_seo, NodeExtras};
use gesso_core::content::{Node, Page};
use gesso_render::addon::{problem_in, problem_with, Addon, Block, Blocks};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

mod programs;
pub use programs::{active_in, next_run, set_in, state_in, take_due, went_in, Active, State};

/// Add-ons one site can have.
pub const MAX_ADDONS: i64 = 30;
/// Earlier versions that are kept of each.
const KEPT_VERSIONS: i64 = 2;

/// One that is in use.
#[derive(Debug, Clone)]
pub struct Installed {
    pub addon: Arc<Addon>,
    pub sha256: String,
    pub source: Option<String>,
    pub installed_at: i64,
    pub blocks: Vec<Arc<Block>>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Version {
    pub sha256: String,
    pub version: String,
    pub installed_at: i64,
    pub in_use: bool,
}

/// What a file says, read once.
#[derive(Clone)]
struct Read {
    sha256: String,
    addon: Arc<Addon>,
    blocks: Vec<Arc<Block>>,
}

/// Files that were read last. They never change: another file has another hash.
static READ: Mutex<Vec<Read>> = Mutex::new(Vec::new());
const READ_AT_MOST: usize = 16;

fn kept(sha256: &str) -> Option<Read> {
    let mut all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let at = all.iter().position(|read| read.sha256 == sha256)?;
    // The one that is used last goes last.
    let read = all.remove(at);
    all.push(read.clone());
    Some(read)
}

fn keep(sha256: &str, file: &[u8]) -> Option<Read> {
    let addon = Addon::read(file).ok()?;
    let read = Read {
        sha256: sha256.to_owned(),
        blocks: Blocks::of(&addon),
        addon: Arc::new(addon.without_program()),
    };
    let mut all = READ.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|other| other.sha256 != sha256);
    if all.len() >= READ_AT_MOST {
        all.remove(0);
    }
    all.push(read.clone());
    Some(read)
}

#[must_use]
pub fn hash(file: &[u8]) -> String {
    let digest = Sha256::digest(file);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn read_in(
    conn: &mut SqliteConnection,
    site: &str,
    sha256: &str,
) -> Result<Option<Read>, DbError> {
    if let Some(read) = kept(sha256) {
        return Ok(Some(read));
    }
    let file: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT file FROM addons WHERE site_id = ? AND sha256 = ?")
            .bind(site)
            .bind(sha256)
            .fetch_optional(conn)
            .await?;
    Ok(file.and_then(|file| keep(sha256, &file)))
}

type Row = (String, Option<String>, i64);

/// Those in use, by name. One that this version of Gesso cannot read is left out.
pub async fn list_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Installed>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT sha256, source, installed_at FROM addons
         WHERE site_id = ? AND in_use = 1 ORDER BY addon_id",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (sha256, source, installed_at) in rows {
        if let Some(read) = read_in(conn, site, &sha256).await? {
            out.push(Installed {
                addon: read.addon,
                blocks: read.blocks,
                sha256,
                source,
                installed_at,
            });
        }
    }
    Ok(out)
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Installed>, DbError> {
    let all = list_in(conn, site).await?;
    Ok(all.into_iter().find(|one| one.addon.id == id))
}

/// The blocks that the pages of a site can show.
pub async fn blocks_in(conn: &mut SqliteConnection, site: &str) -> Result<Blocks, DbError> {
    let mut out = Blocks::default();
    for one in list_in(conn, site).await? {
        out.add(&one.blocks);
    }
    // The ones of Gesso itself, while the extension that they belong to is on.
    if crate::locations::on_in(conn, site).await? {
        out.add(gesso_render::local::own_blocks());
    }
    Ok(out)
}

/// The file in use, or an earlier one by its hash.
pub async fn file_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    sha256: Option<&str>,
) -> Result<Option<Vec<u8>>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT file FROM addons WHERE site_id = ?1 AND addon_id = ?2
           AND CASE WHEN ?3 IS NULL THEN in_use = 1 ELSE sha256 = ?3 END",
    )
    .bind(site)
    .bind(id)
    .bind(sha256)
    .fetch_optional(conn)
    .await?)
}

/// The newest first.
pub async fn versions_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Vec<Version>, DbError> {
    Ok(sqlx::query_as(
        "SELECT sha256, version, installed_at, in_use FROM addons
         WHERE site_id = ? AND addon_id = ? ORDER BY in_use DESC, installed_at DESC, sha256",
    )
    .bind(site)
    .bind(id)
    .fetch_all(conn)
    .await?)
}

/// Store the file of an add-on and use it from now on. The one before it stays.
pub async fn install_in(
    conn: &mut SqliteConnection,
    site: &str,
    file: &[u8],
    source: Option<&str>,
    by: Option<&str>,
) -> Result<Installed, DbError> {
    let refused = |message: String| DbError::Refused {
        field: "file",
        message,
    };
    let addon = Addon::read(file).map_err(|problem| refused(problem.to_string()))?;
    let have: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM addons WHERE site_id = ? AND in_use = 1 AND addon_id <> ?",
    )
    .bind(site)
    .bind(&addon.id)
    .fetch_one(&mut *conn)
    .await?;
    if have >= MAX_ADDONS {
        return Err(refused(format!("A site can have {MAX_ADDONS} add-ons.")));
    }
    check_used_in(conn, site, &addon).await?;
    let sha256 = hash(file);
    sqlx::query("UPDATE addons SET in_use = 0 WHERE site_id = ? AND addon_id = ?")
        .bind(site)
        .bind(&addon.id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO addons
           (site_id, addon_id, sha256, version, file, source, installed_at, installed_by, in_use)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1)
         ON CONFLICT DO UPDATE SET in_use = 1, source = excluded.source,
           installed_at = excluded.installed_at, installed_by = excluded.installed_by",
    )
    .bind(site)
    .bind(&addon.id)
    .bind(&sha256)
    .bind(&addon.version)
    .bind(file)
    .bind(source)
    .bind(now_ms())
    .bind(by)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM addons WHERE site_id = ?1 AND addon_id = ?2 AND in_use = 0 AND sha256 NOT IN
           (SELECT sha256 FROM addons WHERE site_id = ?1 AND addon_id = ?2 AND in_use = 0
            ORDER BY installed_at DESC, sha256 LIMIT ?3)",
    )
    .bind(site)
    .bind(&addon.id)
    .bind(KEPT_VERSIONS)
    .execute(&mut *conn)
    .await?;
    programs::moved_in(conn, site, &addon).await?;
    get_in(conn, site, &addon.id)
        .await?
        .ok_or(DbError::NotFound)
}

/// The program of an add-on as WebAssembly. It is large, so it is only read to
/// run it.
pub async fn program_in(
    conn: &mut SqliteConnection,
    site: &str,
    installed: &Installed,
) -> Result<Option<Vec<u8>>, DbError> {
    let (id, sha256) = (&installed.addon.id, &installed.sha256);
    let file = file_in(conn, site, id, Some(sha256)).await?;
    let addon = file.and_then(|file| Addon::read(&file).ok());
    let program = addon.and_then(|addon| addon.program);
    Ok(program.and_then(|program| program.bytes().ok()))
}

/// A page can only show a block that the add-on still brings.
async fn check_used_in(
    conn: &mut SqliteConnection,
    site: &str,
    addon: &Addon,
) -> Result<(), DbError> {
    let Some(before) = get_in(conn, site, &addon.id).await? else {
        return Ok(());
    };
    for block in &before.addon.blocks {
        if addon.blocks.iter().any(|one| one.id == block.id) {
            continue;
        }
        let name = format!("{}/{}", addon.id, block.id);
        let usage = usage::find(conn, usage::Target::Addon { site, block: &name }).await?;
        if !usage.is_empty() {
            return Err(DbError::Refused {
                field: "file",
                message: format!(
                    "This version no longer has the block \"{}\", which is used in {}.",
                    block.name,
                    usage.summary()
                ),
            });
        }
    }
    Ok(())
}

/// Where the blocks of an add-on are used.
pub async fn usage_in(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<Usage, DbError> {
    let block = format!("{id}/");
    usage::find(
        conn,
        usage::Target::Addon {
            site,
            block: &block,
        },
    )
    .await
}

/// With all its versions. The caller looks at [`usage_in`] first.
pub async fn remove_in(conn: &mut SqliteConnection, site: &str, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM addon_programs WHERE site_id = ? AND addon_id = ?")
        .bind(site)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    let done = sqlx::query("DELETE FROM addons WHERE site_id = ? AND addon_id = ?")
        .bind(site)
        .bind(id)
        .execute(conn)
        .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// The blocks of add-ons on a page, by their ids there.
fn used<'a>(tree: &Node, extras: &'a NodeExtras, out: &mut Vec<(String, &'a Map<String, Value>)>) {
    if tree.kind == addons::KIND {
        out.extend(extras.get(&tree.id).map(|props| (tree.id.clone(), props)));
    }
    for child in &tree.children {
        used(child, extras, out);
    }
}

/// Whether a draft may hold the add-on blocks it holds. `before` is what is
/// stored now, and what stands in it may stay, also when the add-on is gone or
/// asks for something else by now.
pub(crate) async fn check_in(
    conn: &mut SqliteConnection,
    page: &Page,
    before: Option<&Page>,
) -> Result<(), DbError> {
    let extras = extras_from_seo(&page.seo);
    let mut now = Vec::new();
    used(&page.tree, &extras, &mut now);
    if now.is_empty() {
        return Ok(());
    }
    let old = before.map(|page| extras_from_seo(&page.seo));
    let old = old.unwrap_or_default();
    now.retain(|(id, props)| old.get(id) != Some(*props));
    if now.is_empty() {
        return Ok(());
    }
    let name_of = |props: &Map<String, Value>| {
        let name = props.get(BLOCK).and_then(Value::as_str);
        name.unwrap_or_default().to_owned()
    };
    let known: BTreeSet<String> = old.values().map(name_of).collect();
    let blocks = blocks_in(conn, &page.site_id).await?;
    for (id, props) in now {
        let name = name_of(props);
        let refused = |message: String| DbError::Refused {
            field: "addon",
            message,
        };
        let Some(block) = blocks.get(&name) else {
            if known.contains(&name) {
                continue;
            }
            return Err(refused(match name.is_empty() {
                true => "Say which block of an add-on it is.".to_owned(),
                false => format!("No add-on of this site has a block called {name}."),
            }));
        };
        let map = |props: Option<&Map<String, Value>>, key: &str| {
            let map = props
                .and_then(|props| props.get(key))
                .and_then(Value::as_object);
            map.cloned().unwrap_or_default()
        };
        let before = old.get(&id).filter(|before| name_of(before) == name);
        let (fields, options) = (map(Some(props), FIELDS), map(Some(props), OPTIONS));
        let problem = problem_in(&block.spec.fields, &fields, &map(before, FIELDS));
        let problem =
            problem.or_else(|| problem_with(&block.spec.options, &options, &map(before, OPTIONS)));
        if let Some(problem) = problem {
            return Err(refused(format!("{}: {problem}", block.spec.name)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pages, sites, test_pool, Right};
    use gesso_core::content::{new_id, Site};
    use serde_json::json;

    const HERE: &str = "01HSTVD10AAAAAAAAAAAAAAAAB";

    fn file(version: &str, blocks: &[(&str, &str)]) -> Vec<u8> {
        let blocks: Vec<_> = blocks
            .iter()
            .map(|(id, field)| {
                json!({
                    "id": id, "name": "Opening hours", "about": "When it is open.",
                    "fields": [{"id": field, "type": "text", "name": "Title"}],
                    "options": [{"id": "wide", "type": "flag", "name": "Wide", "start": false}],
                    "html": format!("<p>{{{{{field}}}}}</p>")
                })
            })
            .collect();
        let file = json!({
            "gesso": 1, "id": "corner-shop", "name": "Corner shop", "version": version,
            "author": "Rosa", "license": "MIT", "about": "Blocks for a shop.", "blocks": blocks
        });
        serde_json::to_vec(&file).unwrap()
    }

    async fn site(conn: &mut SqliteConnection) -> String {
        let site = Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        sites::create_in(conn, site).await.unwrap().id
    }

    fn page(site: &str, props: Value) -> Page {
        let tree = json!({"id": new_id(), "kind": "root",
            "children": [{"id": HERE, "kind": "addon"}]});
        Page {
            id: new_id(),
            site_id: site.to_owned(),
            slug: new_id().to_lowercase(),
            title: "Shop".into(),
            tree: serde_json::from_value(tree).unwrap(),
            seo: json!({"import": {"nodes": {HERE: props}}})
                .as_object()
                .cloned()
                .unwrap(),
            updated_at: 0,
        }
    }

    async fn store(conn: &mut SqliteConnection, site: &str, props: Value) -> Result<Page, DbError> {
        let right = Right::Allowed(crate::rights::Because::Setup);
        pages::create_in(conn, page(site, props), right).await
    }

    #[tokio::test]
    async fn a_page_holds_only_what_an_add_on_takes() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        let site = site(&mut conn).await;
        let hours = |fields: Value| json!({"block": "corner-shop/hours", "fields": fields});
        let refused = store(&mut conn, &site, hours(json!({}))).await.unwrap_err();
        assert!(
            refused.to_string().contains("No add-on of this site"),
            "{refused}"
        );
        let one = file("1.0.0", &[("hours", "title")]);
        install_in(&mut conn, &site, &one, None, None)
            .await
            .unwrap();
        let good = hours(json!({"title": {"text": "Hours"}}));
        store(&mut conn, &site, good).await.unwrap();
        for bad in [
            hours(json!({"gone": {"text": "x"}})),
            hours(json!({"title": {"number": 3}})),
            json!({"block": "corner-shop/hours", "options": {"wide": "yes"}}),
            json!({"block": "corner-shop/days"}),
            json!({}),
        ] {
            assert!(store(&mut conn, &site, bad.clone()).await.is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_newer_version_keeps_what_pages_show() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        let site = site(&mut conn).await;
        let first = file("1.0.0", &[("hours", "title"), ("days", "title")]);
        install_in(&mut conn, &site, &first, None, None)
            .await
            .unwrap();
        let props = json!({"block": "corner-shop/hours", "fields": {"title": {"text": "Hours"}}});
        store(&mut conn, &site, props).await.unwrap();
        assert_eq!(
            usage_in(&mut conn, &site, "corner-shop")
                .await
                .unwrap()
                .places
                .len(),
            1
        );
        let without = file("1.1.0", &[("days", "title")]);
        let gone = install_in(&mut conn, &site, &without, None, None)
            .await
            .unwrap_err();
        assert!(gone.to_string().contains("the page \"Shop\""), "{gone}");
        // A block that no page shows can go.
        let one = file("1.1.0", &[("hours", "head")]);
        install_in(
            &mut conn,
            &site,
            &one,
            Some("https://a.example/x.json"),
            None,
        )
        .await
        .unwrap();
        for version in ["1.2.0", "1.3.0", "1.4.0"] {
            let next = file(version, &[("hours", "head")]);
            install_in(&mut conn, &site, &next, None, None)
                .await
                .unwrap();
        }
        let kept = versions_in(&mut conn, &site, "corner-shop").await.unwrap();
        let kept: Vec<_> = kept
            .iter()
            .map(|one| (one.version.as_str(), one.in_use))
            .collect();
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0], ("1.4.0", true));
        let stored = file_in(&mut conn, &site, "corner-shop", None)
            .await
            .unwrap()
            .unwrap();
        let used = get_in(&mut conn, &site, "corner-shop")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(hash(&stored), used.sha256);
        // Another site has nothing of it.
        assert!(blocks_in(&mut conn, "other").await.unwrap().is_empty());
        remove_in(&mut conn, &site, "corner-shop").await.unwrap();
        assert!(list_in(&mut conn, &site).await.unwrap().is_empty());
        assert!(remove_in(&mut conn, &site, "corner-shop").await.is_err());
    }
}
