use super::*;
use crate::begin_immediate;
use crate::usage::find;
use crate::usage::tests::everywhere;
use serde_json::json;
use sqlx::Row;

fn id(n: u64) -> String {
    format!("{n:02x}").repeat(32)
}

/// A text that names a file in one of the ways there are.
fn text(n: u64) -> String {
    match n % 3 {
        0 => json!({ "image": id(n) }),
        1 => json!({ "html": format!("<img src=\"/media/{}-480.webp\"> {}", id(n), id(99)) }),
        _ => json!({ "text": "no file" }),
    }
    .to_string()
}

async fn run(conn: &mut SqliteConnection, sql: &str) {
    let done = sqlx::raw_sql(AssertSqlSafe(sql)).execute(conn).await;
    done.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// [`everywhere`], and the documents that are not used there.
async fn all_places(file: &str) -> SqlitePool {
    let pool = everywhere(file).await;
    let text = json!({ "image": file });
    let mut conn = pool.acquire().await.unwrap();
    for sql in [
        format!("UPDATE sites SET settings_json = '{text}' WHERE id = 's'"),
        format!("UPDATE versions SET plan_json = '{text}' WHERE id = 'v1'"),
        format!(
            "INSERT INTO schedules (target_kind, target_id, publish_at, due_at, snapshot_json)
             VALUES ('page', 'draft', '2099', 1, '{text}'), ('item', 'i', '2099', 1, '{text}')"
        ),
        format!(
            "INSERT INTO location_changes (id, site_id, title, act, at, created_at)
             VALUES ('n', 's', 'Summer', '{text}', '{{}}', 0)"
        ),
        format!(
            "INSERT INTO location_trials (collection_id, page_id, title, tree_json, seo_json, few,
                 created_at) VALUES ('c', 'both', 'New', '{text}', '{text}', '[]', 0)"
        ),
        format!(
            "INSERT INTO fields (id, collection_id, name, key, type, options_json)
             VALUES ('own', 'c', 'Photo', 'photo', 'image', '{text}')"
        ),
        format!(
            "INSERT INTO page_templates (id, site_id, name, snapshot_json, created_at)
             VALUES ('start', 's', 'Start', '{text}', 0)"
        ),
        format!(
            "INSERT INTO appearance_versions (id, site_id, kind, document, created_at)
             VALUES ('look', 's', 'named', '{text}', 0)"
        ),
    ] {
        run(&mut conn, &sql).await;
    }
    drop(conn);
    pool
}

/// Read what waits, as the server does later.
async fn settle(pool: &SqlitePool) {
    while let Some(read) = next_unread(pool, 0).await.unwrap() {
        let tx = begin_immediate(pool).await.unwrap();
        read.store(tx).await.unwrap();
    }
}

/// The files that anything uses, by reading every document.
async fn all_used(conn: &mut SqliteConnection) -> HashSet<String> {
    let captions = "SELECT media_id FROM media_captions";
    let captions = sqlx::query_scalar(captions).fetch_all(&mut *conn).await;
    let mut ids: HashSet<String> = captions.unwrap().into_iter().collect();
    let all = named_by(conn, None, None, "true", |_, id| {
        ids.insert(id.to_owned());
        true
    });
    all.await.unwrap();
    ids
}

/// The quick answers are those that reading every document gives.
async fn same(pool: &SqlitePool, look: &LastLook, files: &[String], when: &str) {
    let mut conn = pool.acquire().await.unwrap();
    let used = all_used(&mut conn).await;
    assert_eq!(all_shown(&mut conn).await.unwrap(), used, "{when}");
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let again = look.used(&mut conn, &files).await.unwrap();
    for file in &files {
        assert_eq!(again.contains(*file), used.contains(*file), "{when}");
        let full = find(&mut conn, Target::Media(file)).await.unwrap();
        for quick in [
            shown(&mut conn, file).await.unwrap(),
            look.find(&mut conn, file).await.unwrap(),
        ] {
            assert_eq!(quick.places, full.places, "{when}");
            assert_eq!(quick.versions, full.versions, "{when}");
        }
        let mut live = false;
        let one = [*file];
        let texts = named_by(&mut conn, None, Some(&one), "d.live", |_, _| {
            live = true;
            false
        });
        texts.await.unwrap();
        for ask in [&[*file][..], &[file, "none"]] {
            assert_eq!(is_live(&mut conn, ask).await.unwrap(), live, "{when}");
        }
    }
}

/// Which columns the texts are made of, as SQLite reads them.
async fn sources(conn: &mut SqliteConnection) -> BTreeSet<(String, String)> {
    // With an index it can pass over rows by a column and not say that it read it.
    let indexes = "SELECT name FROM sqlite_schema WHERE type = 'index' AND sql IS NOT NULL";
    let indexes: Vec<String> = sqlx::query_scalar(indexes)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    for name in indexes {
        run(conn, &format!("DROP INDEX \"{name}\"")).await;
    }
    let documents = documents(Which::All);
    let sql = format!("EXPLAIN SELECT own, body FROM ({documents})");
    let steps = sqlx::query(AssertSqlSafe(sql));
    let steps = steps.fetch_all(&mut *conn).await.unwrap();
    let mut open: HashMap<i64, i64> = HashMap::new();
    let mut read = BTreeSet::new();
    for step in &steps {
        let (p1, p2) = (step.get::<i64, _>("p1"), step.get::<i64, _>("p2"));
        match step.get::<&str, _>("opcode") {
            "OpenRead" => drop(open.insert(p1, p2)),
            "Column" => {
                if let Some(root) = open.get(&p1) {
                    read.insert((*root, p2));
                }
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    for (root, at) in read {
        let sql = "SELECT s.tbl_name, coalesce(t.name, i.name) FROM sqlite_schema s
             LEFT JOIN pragma_table_info(s.name) t ON s.type = 'table' AND t.cid = ?2
             LEFT JOIN pragma_index_info(s.name) i ON s.type = 'index' AND i.seqno = ?2
             WHERE s.rootpage = ?1";
        let one: (String, Option<String>) = sqlx::query_as(sql)
            .bind(root)
            .bind(at)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        found.extend(one.1.map(|column| (one.0, column)));
    }
    found
}

/// Whoever adds a source to [`documents`] needs the triggers of its table too.
#[tokio::test]
async fn every_text_that_can_name_a_file_is_noted_when_it_changes() {
    // Rows keep these for good.
    const KEYS: &[&str] = &[
        "id",
        "site_id",
        "target_id",
        "collection_id",
        "extension_id",
    ];
    let pool = all_places(&id(0)).await;
    let mut conn = pool.acquire().await.unwrap();
    let sources = sources(&mut conn).await;
    let tables: BTreeSet<&str> = sources.iter().map(|(table, _)| &**table).collect();
    assert_eq!(tables.len(), 14, "{tables:?}");
    let named = "SELECT count(DISTINCT kind || own) FROM ({}) WHERE instr(body, ?)";
    let named: i64 = sqlx::query_scalar(AssertSqlSafe(named.replace("{}", &documents(Which::All))))
        .bind(id(0))
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(named, 15, "a document is missing in this test");
    let mut missed = Vec::new();
    for (table, column) in &sources {
        if KEYS.contains(&column.as_str()) {
            continue;
        }
        run(&mut conn, "DELETE FROM file_unread").await;
        run(
            &mut conn,
            &format!("UPDATE {table} SET {column} = {column}"),
        )
        .await;
        let rows = format!("SELECT count(*) FROM {table}");
        let rows: i64 = sqlx::query_scalar(AssertSqlSafe(rows))
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        let noted: i64 = sqlx::query_scalar("SELECT count(*) FROM file_unread")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert!(rows > 0, "{table}");
        if noted != rows {
            missed.push(format!("{table}.{column}: {noted} of {rows}"));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The same for rows that come and go. A row that is a document of its own takes
/// everything with it. One that belongs to another has that read again.
#[tokio::test]
async fn every_row_that_comes_or_goes_is_noted() {
    let named = |table: &str, of: &str| {
        format!("SELECT count(*) FROM {table} WHERE doc IN (SELECT {of} FROM kept)")
    };
    for (table, of, own) in [
        ("pages", "id", true),
        ("items", "id", true),
        ("schedules", "target_id", false),
        ("location_changes", "id", true),
        ("location_trials", "page_id", false),
        ("fields", "id", true),
        ("site_appearance", "site_id", false),
        ("sites", "id", true),
        ("forms", "id", true),
        ("site_extensions", "extension_id", false),
        ("review_requests", "id", true),
        ("page_templates", "id", true),
        ("versions", "id", true),
        ("appearance_versions", "id", true),
    ] {
        let pool = all_places(&id(0)).await;
        if own {
            // They belong to a page or an item, and would go with it.
            let sql = "DELETE FROM schedules; DELETE FROM location_trials";
            run(&mut pool.acquire().await.unwrap(), sql).await;
        }
        settle(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        // Only this table, and nothing that hangs on it.
        run(&mut conn, "PRAGMA foreign_keys = OFF").await;
        let columns = "SELECT group_concat(name) FROM pragma_table_info(?)";
        let columns = sqlx::query_scalar(columns).bind(table);
        let columns: String = columns.fetch_one(&mut *conn).await.unwrap();
        let sql = format!("CREATE TEMP TABLE kept AS SELECT {columns} FROM {table}");
        run(&mut conn, &sql).await;
        let rows = format!("SELECT count(DISTINCT {of}) FROM kept");
        let rows: i64 = sqlx::query_scalar(AssertSqlSafe(rows))
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert!(rows > 0, "{table}");
        let mut noted = Vec::new();
        for sql in [
            format!("DELETE FROM {table}"),
            format!("INSERT INTO {table} ({columns}) SELECT * FROM kept"),
            // Gone before anybody read it.
            format!("DELETE FROM {table}"),
        ] {
            run(&mut conn, &sql).await;
            for list in ["file_unread", "file_uses"] {
                let count = sqlx::query_scalar(AssertSqlSafe(named(list, of)));
                let count: i64 = count.fetch_one(&mut *conn).await.unwrap();
                noted.push(count);
            }
        }
        if own {
            assert_eq!(noted, [0, 0, rows, 0, 0, 0], "{table}");
        } else {
            let unread = [noted[0], noted[2], noted[4]];
            assert_eq!(unread, [rows; 3], "{table}");
        }
    }
}

#[tokio::test]
async fn every_place_is_shown_before_and_after_it_was_read() {
    let file = id(0);
    let pool = all_places(&file).await;
    let files = [file.clone(), id(1)];
    let look = last_look(&pool, &[&file, &files[1]]).await.unwrap();
    same(&pool, &look, &files, "nothing is read").await;
    // A stop in the middle: what was read is not stored.
    drop(next_unread(&pool, 0).await.unwrap().unwrap());
    same(&pool, &look, &files, "a stop").await;
    settle(&pool).await;
    same(&pool, &look, &files, "everything is read").await;
    let usage = shown(&mut pool.acquire().await.unwrap(), &file).await;
    assert_eq!(usage.unwrap().places.len(), 17);
}

/// What is stored between the look and the turn of a deletion counts.
#[tokio::test]
async fn a_change_after_the_last_look_is_not_missed() {
    let pool = everywhere(&id(0)).await;
    settle(&pool).await;
    for (n, is_read) in [(3, false), (6, true)] {
        let file = id(n);
        let look = last_look(&pool, &[&file]).await.unwrap();
        let sql = format!("UPDATE items SET data_json = '{}'", text(n));
        run(&mut pool.acquire().await.unwrap(), &sql).await;
        if is_read {
            settle(&pool).await;
        }
        let mut conn = pool.acquire().await.unwrap();
        let used = look.find(&mut conn, &file).await.unwrap();
        assert_eq!(used.summary(), "the item \"one\"");
        assert_eq!(look.used(&mut conn, &[&file]).await.unwrap().len(), 1);
    }
}

/// Neither the names of documents that are gone nor their numbers stay.
#[tokio::test]
async fn nothing_is_kept_of_documents_that_are_gone() {
    let left = "SELECT (SELECT count(*) FROM file_uses), (SELECT count(*) FROM file_unread)";
    for is_read in [true, false] {
        let pool = all_places(&id(0)).await;
        if is_read {
            settle(&pool).await;
        }
        let mut conn = pool.acquire().await.unwrap();
        // Pages for good, then a whole site.
        run(&mut conn, "DELETE FROM pages WHERE id = 'gone'").await;
        let of = "SELECT (SELECT count(*) FROM file_uses WHERE doc = 'gone')
             + (SELECT count(*) FROM file_unread WHERE doc = 'gone')";
        let of: i64 = sqlx::query_scalar(of).fetch_one(&mut *conn).await.unwrap();
        assert_eq!(of, 0);
        run(&mut conn, "DELETE FROM sites; DELETE FROM schedules").await;
        drop(conn);
        settle(&pool).await;
        let left: (i64, i64) = sqlx::query_as(left).fetch_one(&pool).await.unwrap();
        assert_eq!(left, (0, 0));
    }
}

/// Numbers that look like they were drawn, the same each time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Any change, in the words that the programs have for it.
fn change(dice: &mut Dice, at: usize) -> String {
    let (a, b) = (text(dice.next(9)), text(dice.next(9)));
    let page = ["both", "draft", "gone", "p0", "p1", "p2"][dice.next(6) as usize];
    let item = ["i", "i0", "i1", "i2"][dice.next(4) as usize];
    let when = ["NULL", "1"][dice.next(2) as usize];
    match dice.next(25) {
        0 => format!("UPDATE pages SET tree_json = '{a}' WHERE id = '{page}'"),
        1 => format!("UPDATE pages SET seo_json = '{a}', deleted_at = {when} WHERE id = '{page}'"),
        2 => format!(
            "UPDATE pages SET published_tree_json = tree_json, published_seo_json = seo_json,
                 published_slug = slug, published_title = title, published_at = 5
             WHERE id = '{page}'"
        ),
        3 => format!(
            "UPDATE pages SET published_tree_json = NULL, published_seo_json = NULL,
                 published_slug = NULL, published_title = NULL, published_at = NULL
             WHERE id = '{page}'"
        ),
        4 | 5 => format!(
            "INSERT OR IGNORE INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
             VALUES ('{page}', 's', '{page}', 'P', '{a}', '{b}', 0)"
        ),
        6 => format!("DELETE FROM pages WHERE id = '{page}'"),
        7 => format!("UPDATE items SET data_json = '{a}', seo_json = '{b}' WHERE id = '{item}'"),
        8 => "UPDATE items SET published_data_json = data_json, published_seo_json = seo_json,
                 published_slug = slug, published_at = 5, first_published_at = 5"
            .into(),
        9 => format!(
            "UPDATE items SET published_data_json = NULL, published_seo_json = NULL,
                 published_slug = NULL, published_at = NULL WHERE id = '{item}'"
        ),
        10 | 11 => format!(
            "INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at)
             SELECT '{item}', id, '{item}', '{a}', 0, 0 FROM collections WHERE id = 'c'
             ON CONFLICT DO UPDATE SET data_json = excluded.data_json"
        ),
        12 => format!("DELETE FROM items WHERE id = '{item}'"),
        13 => format!(
            "INSERT INTO schedules (target_kind, target_id, publish_at, due_at, snapshot_json)
             VALUES ('page', '{page}', '2099', 1, '{a}'), ('item', '{item}', '2099', 1, '{b}')
             ON CONFLICT DO UPDATE SET snapshot_json = excluded.snapshot_json, status = 'pending'"
        ),
        14 => format!("UPDATE schedules SET status = 'failed' WHERE target_id = '{page}'"),
        15 => format!("DELETE FROM schedules WHERE target_id IN ('{page}', '{item}')"),
        16 => format!(
            "INSERT INTO versions (id, site_id, target_kind, target_id, snapshot_json, plan_json,
                 created_at) VALUES ('v-{at}', 's', 'page', '{page}', '{a}', '{b}', 0)"
        ),
        17 => "DELETE FROM versions WHERE id IN (SELECT id FROM versions LIMIT 2)".into(),
        18 => format!(
            "INSERT INTO location_trials (collection_id, page_id, title, tree_json, seo_json, few,
                 created_at) SELECT 'c', id, 'T', '{a}', '{b}', '[]', 0 FROM pages
             WHERE id = '{page}' AND EXISTS (SELECT 1 FROM collections WHERE id = 'c')
             ON CONFLICT DO UPDATE SET page_id = excluded.page_id, tree_json = excluded.tree_json,
                 seo_json = excluded.seo_json"
        ),
        19 => format!("UPDATE location_changes SET back_at = {when}, act = '{a}'"),
        20 => format!("INSERT OR REPLACE INTO site_appearance VALUES ('s', 1, '{a}')"),
        21 => format!(
            "UPDATE site_extensions SET config_json = '{a}';
             UPDATE forms SET fields = '[{b}]'"
        ),
        22 => format!(
            "UPDATE review_requests SET payload = '{{\"after\":{a}}}', status = iif({when} IS NULL,
                 'pending', 'declined')"
        ),
        23 => format!(
            "UPDATE sites SET settings_json = '{a}' WHERE id = 's';
             UPDATE page_templates SET snapshot_json = '{b}'"
        ),
        _ if at.is_multiple_of(3) => "DELETE FROM collections;
             INSERT INTO collections (id, site_id, name, slug) VALUES ('c', 's', 'Posts', 'posts')"
            .into(),
        _ => "DELETE FROM site_extensions".into(),
    }
}

#[tokio::test]
async fn the_quick_answers_are_those_of_reading_everything() {
    let files: Vec<String> = (0..9).chain([99]).map(id).collect();
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    for seed in 1..=4 {
        let mut dice = Dice(seed * 7919);
        let pool = all_places(&files[0]).await;
        let mut look = last_look(&pool, &refs).await.unwrap();
        let mut waiting = None;
        for at in 0..120 {
            let sql = change(&mut dice, at);
            run(&mut pool.acquire().await.unwrap(), &sql).await;
            // Reading along is at any point of its work, and so is a deletion.
            match dice.next(6) {
                0 => waiting = next_unread(&pool, 0).await.unwrap(),
                1 | 2 => {
                    if let Some(read) = waiting.take() {
                        let tx = begin_immediate(&pool).await.unwrap();
                        Read::store(read, tx).await.unwrap();
                    }
                }
                3 => settle(&pool).await,
                4 => look = last_look(&pool, &refs).await.unwrap(),
                _ => {}
            }
            same(&pool, &look, &files, &format!("{seed}, {at}: {sql}")).await;
        }
    }
}

/// A text that nobody can read says what it said before: that it cannot be read.
/// It never says that a file is free to go.
#[tokio::test]
async fn a_damaged_text_keeps_the_files_it_names() {
    let pool = everywhere(&id(0)).await;
    for (n, body) in [
        (3, format!("{{\"image\":\"{}\"", id(3))),
        (4, format!("[\"/media/{}-80.webp\"", id(4))),
        // Deeper than it is taken apart.
        (
            5,
            format!("{}\"{}\"{}", "[".repeat(200), id(5), "]".repeat(200)),
        ),
    ] {
        // The tables take no damaged text, so this is one that broke on the drive.
        let sql =
            format!("PRAGMA ignore_check_constraints = ON; UPDATE items SET data_json = '{body}'");
        run(&mut pool.acquire().await.unwrap(), &sql).await;
        let file = id(n);
        for is_read in [false, true] {
            if is_read {
                settle(&pool).await;
            }
            let look = last_look(&pool, &[&file]).await.unwrap();
            let mut conn = pool.acquire().await.unwrap();
            assert!(look
                .used(&mut conn, &[&file])
                .await
                .unwrap()
                .contains(&file));
            assert!(all_shown(&mut conn).await.unwrap().contains(&file));
            assert!(look.find(&mut conn, &file).await.is_err());
            assert!(shown(&mut conn, &file).await.is_err());
            assert!(find(&mut conn, Target::Media(&file)).await.is_err());
        }
    }
}

#[test]
fn a_text_without_a_file_is_not_taken_apart() {
    let (one, two) = (id(1), id(2));
    let wanted = |id: &str| id == one;
    for (body, may) in [
        (format!("{{\"a\":\"{one}\"}}"), true),
        (
            format!("{{\"a\":\"/media/{two}.png /media/{one}-80.webp\"}}"),
            true,
        ),
        (format!("{{\"a\":\"{two}\"}}"), false),
        (format!("{{\"a\":\"{one}0\"}}"), false),
        (one.clone(), true),
        (one[1..].to_owned(), false),
        (format!("{{\"a\":\"\\u0030{}\"}}", &one[1..]), true),
        ("é".repeat(100), false),
        (String::new(), false),
    ] {
        assert_eq!(may_name(&body, &wanted), may, "{body}");
    }
}
