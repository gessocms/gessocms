//! What page views add up to: by day, by page, and how fast pages were.

use crate::DbError;
use futures_util::TryStreamExt;
use sqlx::{Row, SqliteConnection};
use std::collections::{BTreeMap, HashMap};

/// Id, title and path of a page or an item, and its views.
pub type PageCount = (Option<String>, Option<String>, Option<String>, i64);

/// How many views reported a vital, and its 75th percentile.
pub type Vital = (i64, Option<f64>);

#[derive(Debug, PartialEq)]
pub struct Visits {
    /// Newest first, without the days that had no view.
    pub days: Vec<(i64, i64)>,
    /// Of all pages, also when the rest is about one of them.
    pub pages: Vec<PageCount>,
    /// LCP, INP and CLS.
    pub vitals: [Vital; 3],
}

// The ids of views are random, so to find those of some days by an index would
// read nearly every part of the table, and none is older than 90 days. Without
// the `+` SQLite would do that.
const VIEWS: &str = "SELECT day,page_id,item_id,lcp,inp,cls FROM page_measurements
    WHERE site_id=? AND +day>=? AND viewed=1";

// Each page is looked up once, by its id, however many views and posts there are.
const NAMES: &str = concat!(
    "SELECT coalesce(p.id,i.id),
      coalesce(p.published_title,
        nullif(trim(json_extract(i.published_data_json,'$.'||c.title_field)),''),
        i.published_slug),
      coalesce(p.published_slug,",
    crate::item_path!("c.route", "i.published_slug"),
    "),sum(m.value->>2)
    FROM json_each(?2) m
    LEFT JOIN pages p
      ON p.id=m.value->>0 AND p.site_id=?1 AND p.published_at IS NOT NULL
    LEFT JOIN items i
      ON i.id=m.value->>1 AND i.published_at IS NOT NULL
      AND EXISTS (SELECT 1 FROM collections o
        WHERE o.id=i.collection_id AND o.site_id=?1 AND o.route IS NOT NULL)
    LEFT JOIN collections c ON c.id=i.collection_id
    GROUP BY 1 ORDER BY 4 DESC,1",
);

/// The views since the day `first`, all from one look at them. With `page`, days
/// and vitals are those of this page or item.
pub async fn since(
    conn: &mut SqliteConnection,
    site: &str,
    first: i64,
    page: Option<&str>,
) -> Result<Visits, DbError> {
    let mut days = BTreeMap::<i64, i64>::new();
    let mut counts = Vec::<(Option<String>, Option<String>, i64)>::new();
    let mut places = HashMap::<String, usize>::new();
    let mut unassigned = 0;
    let mut vitals: [Vec<f64>; 3] = Default::default();

    let mut rows = sqlx::query(VIEWS).bind(site).bind(first).fetch(&mut *conn);
    while let Some(row) = rows.try_next().await? {
        let (page_id, item_id): (Option<&str>, Option<&str>) = (row.try_get(1)?, row.try_get(2)?);
        let id = page_id.or(item_id);
        match id.map(|id| (id, places.get(id))) {
            None => unassigned += 1,
            Some((_, Some(&place))) => counts[place].2 += 1,
            Some((id, None)) => {
                places.insert(id.into(), counts.len());
                counts.push((page_id.map(Into::into), item_id.map(Into::into), 1));
            }
        }
        if page.is_some() && page != id {
            continue;
        }
        *days.entry(row.try_get(0)?).or_default() += 1;
        for (column, values) in (3..).zip(&mut vitals) {
            values.extend(row.try_get::<Option<f64>, _>(column)?);
        }
    }
    drop(rows);
    if unassigned > 0 {
        counts.push((None, None, unassigned));
    }
    let counts = serde_json::to_string(&counts)?;
    let pages = sqlx::query_as(NAMES)
        .bind(site)
        .bind(counts)
        .fetch_all(conn)
        .await?;
    Ok(Visits {
        days: days.into_iter().rev().collect(),
        pages,
        vitals: vitals.map(percentile),
    })
}

/// Nearest rank of what browsers reported. Not every one reports every vital.
fn percentile(mut values: Vec<f64>) -> Vital {
    let n = values.len();
    let rank = (n * 3).saturating_sub(1) / 4;
    let p75 = (n > 0).then(|| *values.select_nth_unstable_by(rank, f64::total_cmp).1);
    (n as i64, p75)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{AssertSqlSafe, SqlitePool};

    /// The report as it was asked for before: each view with its page, and the
    /// views again for each vital.
    async fn view_by_view(pool: &SqlitePool, site: &str, first: i64, page: Option<&str>) -> Visits {
        let days = sqlx::query_as(
            "SELECT day,count(*) FROM page_measurements WHERE site_id=? AND day>=? AND viewed=1
             AND (? IS NULL OR coalesce(page_id,item_id)=?) GROUP BY day ORDER BY day DESC",
        );
        let days = days.bind(site).bind(first).bind(page).bind(page);
        let pages = sqlx::query_as(concat!(
            "SELECT coalesce(p.id,i.id),
              coalesce(p.published_title,
                nullif(trim(json_extract(i.published_data_json,'$.'||c.title_field)),''),
                i.published_slug),
              coalesce(p.published_slug,",
            crate::item_path!("c.route", "i.published_slug"),
            "),count(*)
            FROM page_measurements m
            LEFT JOIN pages p
              ON p.id=m.page_id AND p.site_id=m.site_id AND p.published_at IS NOT NULL
            LEFT JOIN (items i JOIN collections c
                ON c.id=i.collection_id AND c.route IS NOT NULL)
              ON i.id=m.item_id AND c.site_id=m.site_id AND i.published_at IS NOT NULL
            WHERE m.site_id=? AND m.day>=? AND m.viewed=1
            GROUP BY 1 ORDER BY count(*) DESC,1",
        ));
        let mut vitals = [(0, None); 3];
        for (vital, column) in vitals.iter_mut().zip(["lcp", "inp", "cls"]) {
            let sql = format!(
                "WITH samples AS (SELECT {column} AS v FROM page_measurements
                   WHERE site_id=? AND day>=? AND viewed=1 AND {column} IS NOT NULL
                     AND (? IS NULL OR coalesce(page_id,item_id)=?))
                 SELECT count(*),(SELECT v FROM samples ORDER BY v LIMIT 1
                   OFFSET (SELECT max(0,(count(*)*3-1)/4) FROM samples)) FROM samples"
            );
            let asked = sqlx::query_as(AssertSqlSafe(sql)).bind(site).bind(first);
            *vital = asked.bind(page).bind(page).fetch_one(pool).await.unwrap();
        }
        Visits {
            days: days.fetch_all(pool).await.unwrap(),
            pages: pages.bind(site).bind(first).fetch_all(pool).await.unwrap(),
            vitals,
        }
    }

    /// Two sites with pages and items of every kind that a view can belong to.
    async fn places() -> SqlitePool {
        let pool = crate::test_pool().await;
        for sql in [
            "INSERT INTO sites(id,name,domain,created_at) VALUES('s','S','',0),('t','T','',0)",
            "INSERT INTO metric_sites VALUES('s'),('t')",
            "INSERT INTO pages(id,site_id,slug,title,tree_json,updated_at,published_slug,
               published_title,published_tree_json,published_seo_json,published_at)
             VALUES ('home','s','','Draft','{}',1,'','Home','{}','{}',1),
                    ('moved','s','new','New','{}',1,'old','Old','{}','{}',1),
                    ('untitled','s','u','U','{}',1,'u','','{}','{}',1),
                    ('offline','s','off','Off','{}',1,NULL,NULL,NULL,NULL,NULL),
                    ('theirs','t','x','X','{}',1,'x','X','{}','{}',1)",
            "INSERT INTO collections(id,site_id,name,slug,route,title_field)
             VALUES ('blog','s','Posts','posts','blog','title'),
                    ('parts','s','Parts','parts',NULL,'title'),
                    ('other','t','Posts','posts','blog','title')",
            r#"INSERT INTO items(id,collection_id,slug,data_json,created_at,updated_at,
               published_slug,published_data_json,published_seo_json,published_at,first_published_at)
             VALUES ('soup','blog','soup2','{"title":"Draft"}',1,1,'soup','{"title":" Soup "}','{}',1,1),
                    ('ola','blog','pt/ola','{}',1,1,'pt/ola','{"title":"Olá"}','{}',1,1),
                    ('blank','blog','blank','{}',1,1,'blank','{"title":"  "}','{}',1,1),
                    ('bare','blog','bare','{}',1,1,'bare','{}','{}',1,1),
                    ('draft','blog','draft','{}',1,1,NULL,NULL,NULL,NULL,NULL),
                    ('part','parts','part','{}',1,1,'part','{"title":"Part"}','{}',1,1),
                    ('far','other','far','{}',1,1,'far','{"title":"Far"}','{}',1,1)"#,
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        pool
    }

    const PAGES: [&str; 5] = ["home", "moved", "untitled", "offline", "theirs"];
    const ITEMS: [&str; 7] = ["soup", "ola", "blank", "bare", "draft", "part", "far"];

    #[tokio::test]
    async fn one_look_adds_up_to_what_a_look_for_each_view_did() {
        let pool = places().await;
        // Always the same numbers, so that a failure comes back.
        let mut state = 7_u64;
        let mut below = |n: usize| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        };
        let mut seen = 0;
        for round in 0..60 {
            sqlx::query("DELETE FROM page_measurements")
                .execute(&pool)
                .await
                .unwrap();
            // From no view at all to some for each page.
            for view in 0..round * round / 20 {
                let place = below(14);
                // Few different values, so that many are equal.
                let mut value = |step: f64| (below(3) > 0).then_some(below(9) as f64 * step);
                let (lcp, inp, cls) = (value(612.3), value(8.), value(0.1));
                sqlx::query("INSERT INTO page_measurements VALUES (?,?,?,?,?,?,?,?,?)")
                    .bind(["s", "s", "s", "t"][below(4)])
                    .bind(format!("{:08x}-{view}", below(1 << 30)))
                    .bind([90, 91, 95, 96, 97, 100][below(6)])
                    .bind(below(8) > 0)
                    .bind(lcp)
                    .bind(inp)
                    .bind(cls)
                    .bind(PAGES.get(place))
                    .bind(place.checked_sub(PAGES.len()).and_then(|i| ITEMS.get(i)))
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            // The database in memory has one connection, so it goes back each time.
            let all = PAGES.iter().chain(&ITEMS).copied().map(Some);
            for page in all.chain([None, Some("nobody")]) {
                for (site, first) in [("s", 91), ("s", 96), ("s", 101), ("t", 91), ("u", 0)] {
                    let mut conn = pool.acquire().await.unwrap();
                    let new = since(&mut conn, site, first, page).await.unwrap();
                    drop(conn);
                    let old = view_by_view(&pool, site, first, page).await;
                    assert_eq!(new, old, "round {round}, {site} since {first}, {page:?}");
                    seen += new.pages.len();
                }
            }
        }
        assert!(seen > 10_000, "{seen}");
    }

    #[tokio::test]
    async fn a_page_that_is_deleted_or_moved_is_counted_as_it_is_now() {
        let pool = places().await;
        sqlx::query(
            "INSERT INTO page_measurements(site_id,view_id,day,viewed,page_id,item_id)
             VALUES ('s','1',9,1,'home',NULL),('s','2',9,1,'moved',NULL),('s','3',9,1,NULL,'soup')",
        )
        .execute(&pool)
        .await
        .unwrap();
        for sql in [
            "DELETE FROM pages WHERE id='home'",
            "UPDATE pages SET published_slug='new', published_title='New' WHERE id='moved'",
            "DELETE FROM items WHERE id='soup'",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let mut conn = pool.acquire().await.unwrap();
        let visits = since(&mut conn, "s", 9, None).await.unwrap();
        assert_eq!(visits.days, [(9, 3)]);
        let moved = Some("moved".into());
        assert_eq!(
            visits.pages,
            [
                (None, None, None, 2),
                (moved, Some("New".into()), Some("new".into()), 1)
            ]
        );
    }

    /// By the index of days, a report of 90 days took six times the work.
    #[tokio::test]
    async fn views_are_read_in_the_order_of_their_table() {
        let pool = places().await;
        let plan = sqlx::query(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {VIEWS}")));
        let plan = plan.bind("s").bind(9).fetch_all(&pool).await.unwrap();
        let steps: Vec<String> = plan.iter().map(|row| row.get("detail")).collect();
        assert_eq!(
            steps,
            ["SEARCH page_measurements USING PRIMARY KEY (site_id=?)"]
        );
    }
}
