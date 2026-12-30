//! Opt-in, same-host field measurements. A view ID lives for one document only.
use crate::auth::AuthUser;
use crate::forms::protect;
use crate::http::{wire::Res, ApiError, AppState, ClientIp, Turn};
use crate::policy::Bypass;
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post},
    Extension, Json, Router,
};
use gesso_core::content::address::PAGINATION;
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn public_router() -> Router<AppState> {
    Router::new().route(
        "/metrics/{site}",
        post(record)
            .options(allow)
            .layer(DefaultBodyLimit::max(512)),
    )
}

pub fn router() -> Router<AppState> {
    Router::new().route("/sites/{site}/metrics", get(report).put(configure))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    enabled: bool,
}

async fn configure(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Json(setting): Json<Setting>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = user.begin(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let sql = if setting.enabled {
        "INSERT OR IGNORE INTO metric_sites(site_id) VALUES (?)"
    } else {
        "DELETE FROM metric_sites WHERE site_id=?"
    };
    let changed = sqlx::query(sql)
        .bind(&site)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?
        .rows_affected()
        > 0;
    if changed {
        bypass
            .live(&mut tx, &user, &site, &site, "site.metrics")
            .await?;
        gesso_db::audit::record(
            &mut *tx,
            "site.metrics",
            Some(&user.0.user_id),
            Some(&site),
            Some(&ip.to_string()),
            Some(if setting.enabled {
                "enabled"
            } else {
                "disabled"
            }),
        )
        .await?;
    }
    // The script is part of the published pages, so the switch rebuilds them.
    let owed = crate::publish::owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    let exported = owed.pay().await;
    Ok(Json(json!({
        "enabled": setting.enabled,
        "staticExport": exported,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    view: String,
    slug: Option<String>,
    metric: String,
    value: f64,
}

fn today() -> i64 {
    gesso_db::now_ms() / 86_400_000
}

/// A page on another host asks before it sends a measurement. Whose pages are
/// counted is decided when the measurement comes.
async fn allow() -> impl axum::response::IntoResponse {
    let headers = [
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        (header::ACCESS_CONTROL_ALLOW_METHODS, "POST"),
        (header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type"),
        (header::ACCESS_CONTROL_MAX_AGE, "86400"),
    ];
    (StatusCode::NO_CONTENT, headers)
}

/// Pages this server sends, and pages at the address of the site.
async fn is_own_page(state: &AppState, site: &str, headers: &HeaderMap) -> Res<bool> {
    if crate::http::origin_allowed(headers) {
        return Ok(true);
    }
    let Ok(origin) = protect::request_origin(headers) else {
        return Ok(false);
    };
    let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM sites WHERE id = ?")
        .bind(site)
        .fetch_optional(&state.pool)
        .await
        .map_err(DbError::from)?;
    let domain = domain.unwrap_or_default();
    Ok(protect::origin_allowed(
        &origin,
        &protect::domain_origins(&domain),
    ))
}

async fn record(
    State(state): State<AppState>,
    Path(site): Path<String>,
    headers: HeaderMap,
    Json(sample): Json<Sample>,
) -> Res<StatusCode> {
    if !headers.contains_key(header::ORIGIN) || !is_own_page(&state, &site, &headers).await? {
        return Err(ApiError::forbidden("origin required").into());
    }
    let Sample {
        view,
        slug,
        metric,
        value,
    } = sample;
    let valid_id = view.len() == 36
        && view.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    let column = match metric.as_str() {
        "view" if value == 1.0 => "viewed",
        "LCP" if (0.0..=3_600_000.0).contains(&value) => "lcp",
        "INP" if (0.0..=3_600_000.0).contains(&value) => "inp",
        "CLS" if (0.0..=100.0).contains(&value) => "cls",
        _ => return Err(ApiError::bad_request("invalid measurement").into()),
    };
    if !valid_id {
        return Err(ApiError::bad_request("invalid view").into());
    }
    let slug = slug.filter(|_| column == "viewed");
    let path = slug.as_deref().map(first_page);
    let places = path.map(gesso_core::languages::places).unwrap_or_default();
    let places = serde_json::to_string(&places).map_err(gesso_db::DbError::from)?;
    // Vitals can arrive before the page view. Merge in either order.
    // CROSS JOIN is the order in which SQLite looks: from the address to its item.
    // Left to itself it goes through every published item, while others wait to write.
    let day = today();
    let changed = sqlx::query(
        "INSERT INTO page_measurements(site_id,view_id,day,viewed,lcp,inp,cls,page_id,item_id)
      SELECT m.site_id,?,?,?,?,?,?,p.id,
        (SELECT i.id FROM json_each(?) v
         CROSS JOIN collections c ON c.site_id=m.site_id AND c.route=v.value->>0
         CROSS JOIN items i ON i.collection_id=c.id AND i.published_slug=v.value->>1
         WHERE i.published_at IS NOT NULL AND p.id IS NULL ORDER BY c.route LIMIT 1)
      FROM metric_sites m
      LEFT JOIN pages p ON p.site_id=m.site_id AND p.published_at IS NOT NULL AND p.published_slug=?
      WHERE m.site_id=?
      ON CONFLICT(site_id,view_id) DO UPDATE SET
        page_id=CASE WHEN viewed=0 THEN excluded.page_id ELSE page_id END,
        item_id=CASE WHEN viewed=0 THEN excluded.item_id ELSE item_id END,
        viewed=max(viewed,excluded.viewed), lcp=coalesce(excluded.lcp,lcp),
        inp=coalesce(excluded.inp,inp), cls=coalesce(excluded.cls,cls)",
    )
    .bind(view)
    .bind(day)
    .bind(column == "viewed")
    .bind((column == "lcp").then_some(value))
    .bind((column == "inp").then_some(value))
    .bind((column == "cls").then_some(value))
    .bind(places)
    .bind(path)
    .bind(&site)
    .execute(&mut *gesso_db::turn(&state.pool).await?)
    .await
    .map_err(DbError::from)?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found().into());
    }
    if column == "viewed" {
        sqlx::query("DELETE FROM page_measurements WHERE site_id=? AND day<?")
            .bind(site)
            .bind(day - 89)
            .execute(&mut *gesso_db::turn(&state.pool).await?)
            .await
            .map_err(DbError::from)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The page whose list goes on at `path`: `blog` for `blog/page/2`.
fn first_page(path: &str) -> &str {
    let Some((up, number)) = path.rsplit_once('/') else {
        return path;
    };
    let number = number.parse::<u32>().is_ok_and(|n| n > 1);
    match up.strip_suffix(PAGINATION).filter(|_| number) {
        Some("") => "",
        Some(first) => first.strip_suffix('/').unwrap_or(path),
        None => path,
    }
}

#[derive(Deserialize)]
struct Period {
    days: i64,
    /// Id of a page or an item.
    page: Option<String>,
}

async fn report(
    State(state): State<AppState>,
    _turn: Turn,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(period): Query<Period>,
) -> Res<Json<Value>> {
    if !matches!(period.days, 7 | 30 | 90) {
        return Err(ApiError::bad_request("invalid period").into());
    }
    let enabled: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM metric_sites WHERE site_id=?)")
            .bind(&site)
            .fetch_one(&state.pool)
            .await
            .map_err(DbError::from)?;
    let today = today();
    let first = today + 1 - period.days;
    let page = period.page.as_deref();
    let days: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT day,count(*) FROM page_measurements WHERE site_id=? AND day>=? AND viewed=1
         AND (? IS NULL OR coalesce(page_id,item_id)=?) GROUP BY day ORDER BY day DESC",
    )
    .bind(&site)
    .bind(first)
    .bind(page)
    .bind(page)
    .fetch_all(&state.pool)
    .await
    .map_err(DbError::from)?;
    let pages = page_counts(&state.pool, &site, first)
        .await
        .map_err(DbError::from)?;
    let mut vitals = json!({});
    for name in ["lcp", "inp", "cls"] {
        let (n, p75) = percentile(&state.pool, &site, first, name, page)
            .await
            .map_err(DbError::from)?;
        vitals[name] = json!({"n":n,"p75":p75});
    }
    Ok(Json(
        json!({"owner":user.access().can(Permission::ManageSettings),"enabled":enabled,"today":today,"pages":pages,"days":days,"vitals":vitals}),
    ))
}

/// Id, title and path of a page or an item, and its views.
type PageCount = (Option<String>, Option<String>, Option<String>, i64);

async fn page_counts(
    pool: &sqlx::SqlitePool,
    site: &str,
    first: i64,
) -> Result<Vec<PageCount>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT coalesce(p.id,i.id),
          coalesce(p.published_title,
            nullif(trim(json_extract(i.published_data_json,'$.'||c.title_field)),''),
            i.published_slug),
          coalesce(p.published_slug,",
        gesso_db::item_path!("c.route", "i.published_slug"),
        "),count(*)
        FROM page_measurements m
        LEFT JOIN pages p
          ON p.id=m.page_id AND p.site_id=m.site_id AND p.published_at IS NOT NULL
        LEFT JOIN (items i JOIN collections c ON c.id=i.collection_id AND c.route IS NOT NULL)
          ON i.id=m.item_id AND c.site_id=m.site_id AND i.published_at IS NOT NULL
        WHERE m.site_id=? AND m.day>=? AND m.viewed=1
        GROUP BY 1 ORDER BY count(*) DESC,1",
    ))
    .bind(site)
    .bind(first)
    .fetch_all(pool)
    .await
}

// Nearest rank, ignoring views where the browser did not report this metric.
async fn percentile(
    pool: &sqlx::SqlitePool,
    site: &str,
    first: i64,
    column: &str,
    page: Option<&str>,
) -> Result<(i64, Option<f64>), sqlx::Error> {
    sqlx::query_as(
        "WITH raw AS (
        SELECT CASE ? WHEN 'lcp' THEN lcp WHEN 'inp' THEN inp WHEN 'cls' THEN cls END AS v
        FROM page_measurements WHERE site_id=? AND day>=? AND viewed=1
          AND (? IS NULL OR coalesce(page_id,item_id)=?)
      ), samples AS (SELECT v FROM raw WHERE v IS NOT NULL)
      SELECT count(*),(SELECT v FROM samples ORDER BY v LIMIT 1
        OFFSET (SELECT max(0,(count(*)*3-1)/4) FROM samples)) FROM samples",
    )
    .bind(column)
    .bind(site)
    .bind(first)
    .bind(page)
    .bind(page)
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    #[tokio::test]
    async fn anonymous_metrics_require_opt_in_and_merge_by_view() {
        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites(id,name,domain,created_at) VALUES('s','Site','',0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO pages(id,site_id,slug,title,tree_json,updated_at,published_slug,published_title,published_tree_json,published_seo_json,published_at)
          VALUES ('home','s','','Draft','{}',1,'','Home','{}','{}',1),
                 ('other','s','other','Draft','{}',1,NULL,NULL,NULL,NULL,NULL)")
          .execute(&pool).await.unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let send = |i, metric: &str, value: f64| {
            app.clone().oneshot(Request::post("/metrics/s")
            .header(header::ORIGIN,"http://localhost").header(header::HOST,"localhost")
            .header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(json!({"view":format!("12345678-1234-1234-1234-{i:012}"),"metric":metric,"value":value,"slug":if i<=2 {""} else {"other"}}).to_string())).unwrap())
        };
        assert_eq!(send(1, "view", 1.).await.unwrap().status(), 404);
        sqlx::query("INSERT INTO metric_sites VALUES('s')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(send(1, "CLS", -1.).await.unwrap().status(), 400);
        for i in 1..=4 {
            assert_eq!(
                send(i, "LCP", 1000. * i as f64).await.unwrap().status(),
                204
            );
            assert_eq!(send(i, "view", 1.).await.unwrap().status(), 204);
        }
        assert_eq!(send(1, "view", 1.).await.unwrap().status(), 204);
        assert_eq!(
            percentile(&pool, "s", today(), "lcp", None).await.unwrap(),
            (4, Some(3000.))
        );
        assert_eq!(
            percentile(&pool, "s", today(), "inp", None).await.unwrap(),
            (0, None)
        );
        assert_eq!(
            percentile(&pool, "s", today() + 1, "lcp", None)
                .await
                .unwrap(),
            (0, None)
        );
        assert_eq!(
            page_counts(&pool, "s", today()).await.unwrap(),
            vec![
                (None, None, None, 2),
                (Some("home".into()), Some("Home".into()), Some("".into()), 2)
            ]
        );
        assert_eq!(
            percentile(&pool, "s", today(), "lcp", Some("home"))
                .await
                .unwrap(),
            (2, Some(2000.))
        );
        assert_eq!(
            percentile(&pool, "s", today(), "lcp", Some("other"))
                .await
                .unwrap(),
            (0, None)
        );
        sqlx::query("DELETE FROM metric_sites")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            percentile(&pool, "s", today(), "lcp", None).await.unwrap(),
            (0, None)
        );
    }

    #[tokio::test]
    async fn views_come_from_the_address_of_the_site_on_another_host_and_from_no_other() {
        let pool = crate::http::test_pool().await;
        for sql in [
            "INSERT INTO sites(id,name,domain,created_at) VALUES('s','Site','studio.example',0)",
            "INSERT INTO metric_sites VALUES('s')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let ask = Request::options("/metrics/s")
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "https://studio.example")
            .body(Body::empty())
            .unwrap();
        let may = app.clone().oneshot(ask).await.unwrap();
        assert_eq!(may.status(), StatusCode::NO_CONTENT);
        assert_eq!(may.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert_eq!(
            may.headers()[header::ACCESS_CONTROL_ALLOW_HEADERS],
            "content-type"
        );
        for (origin, status) in [
            ("https://studio.example", StatusCode::NO_CONTENT),
            ("http://localhost:4848", StatusCode::NO_CONTENT),
            ("https://other.example", StatusCode::FORBIDDEN),
            ("null", StatusCode::FORBIDDEN),
        ] {
            let body =
                json!({"view":"12345678-1234-1234-1234-123456789012","metric":"view","value":1});
            let sent = Request::post("/metrics/s")
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, origin)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let status_of = app.clone().oneshot(sent).await.unwrap().status();
            assert_eq!(status_of, status, "{origin}");
        }
    }

    #[test]
    fn later_pages_of_a_list_count_for_the_first() {
        for (path, first) in [
            ("blog/page/2", "blog"),
            ("page/12", ""),
            ("blog/page/1", "blog/page/1"),
            ("blog/homepage/2", "blog/homepage/2"),
            ("page", "page"),
            ("docs/2", "docs/2"),
        ] {
            assert_eq!(first_page(path), first);
        }
    }

    #[tokio::test]
    async fn every_address_leads_to_the_item_that_it_led_to_before() {
        let pool = crate::http::test_pool().await;
        for sql in [
            "INSERT INTO sites(id,name,domain,created_at) VALUES('s','Site','',0),('t','Other','',0)",
            "INSERT INTO metric_sites VALUES('s')",
            "INSERT INTO pages(id,site_id,slug,title,tree_json,updated_at,published_slug,published_title,published_tree_json,published_seo_json,published_at)
             VALUES ('about','s','about','A','{}',1,'about','A','{}','{}',1),
                    ('deep','s','blog/page-here','D','{}',1,'blog/page-here','D','{}','{}',1),
                    ('off','s','blog/off','O','{}',1,NULL,NULL,NULL,NULL,NULL)",
            // The ids are in another order than the routes.
            "INSERT INTO collections(id,site_id,name,slug,route,title_field)
             VALUES ('c1','s','Portuguese','pt','pt/blog','title'), ('c2','s','Posts','posts','blog','title'),
                    ('c3','s','German','de','de/news','title'), ('c4','s','News','news','news','title'),
                    ('c5','s','Parts','parts',NULL,'title'), ('c6','t','Posts','posts','blog','title')",
            "INSERT INTO items(id,collection_id,slug,data_json,created_at,updated_at,published_slug,published_data_json,published_seo_json,published_at,first_published_at)
             SELECT value->>0, value->>1, 'draft-'||(value->>0), '{}', 1, 1, value->>2, '{}', '{}', 9-key, 1
             FROM json_each('[[\"soup\",\"c2\",\"soup\"], [\"sopa\",\"c2\",\"pt/sopa\"], [\"own\",\"c1\",\"own\"],
               [\"twice1\",\"c1\",\"twice\"], [\"twice2\",\"c2\",\"pt/twice\"], [\"both1\",\"c3\",\"both\"], [\"both2\",\"c4\",\"de/both\"],
               [\"hidden\",\"c2\",\"page-here\"], [\"under\",\"c2\",\"off\"], [\"part\",\"c5\",\"part\"], [\"far\",\"c6\",\"far\"]]')",
            "INSERT INTO items(id,collection_id,slug,data_json,created_at,updated_at) VALUES ('secret','c2','secret','{}',1,1)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let mut found = Vec::new();
        for (i, slug) in [
            "",
            "about",
            "soup",
            "blog",
            "blog/soup",
            "blog/pt/sopa",
            "pt/blog/sopa",
            "pt/blog/own",
            "pt/pt/blog/own",
            "pt/blog/twice",
            "de/news/both",
            "blog/page-here",
            "blog/off",
            "blog/secret",
            "blog/draft-soup",
            "blog/far",
            "parts/part",
            "blog/soup/page/2",
            "blog//soup",
            "/blog/soup",
            "blog/",
            "blog/' OR 1",
            "no/such/address/at/all",
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("12345678-1234-1234-1234-{i:012}");
            let view = json!({"view":id,"metric":"view","value":1,"slug":slug});
            let sent = Request::post("/metrics/s")
                .header(header::ORIGIN, "http://localhost")
                .header(header::HOST, "localhost")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(view.to_string()))
                .unwrap();
            let status = app.clone().oneshot(sent).await.unwrap().status();
            assert_eq!(status, StatusCode::NO_CONTENT, "{slug}");
            type Place = (Option<String>, Option<String>);
            let now: Place =
                sqlx::query_as("SELECT page_id,item_id FROM page_measurements WHERE view_id=?")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            // As it was asked before, in the order that SQLite chose.
            let path = first_page(slug);
            let before: Place = sqlx::query_as(
                "SELECT p.id,
                   (SELECT i.id FROM json_each(?) v
                    JOIN collections c ON c.site_id=m.site_id AND c.route=v.value->>0
                    JOIN items i ON i.collection_id=c.id AND i.published_slug=v.value->>1
                    WHERE i.published_at IS NOT NULL AND p.id IS NULL LIMIT 1)
                 FROM metric_sites m
                 LEFT JOIN pages p ON p.site_id=m.site_id AND p.published_at IS NOT NULL AND p.published_slug=?
                 WHERE m.site_id='s'",
            )
            .bind(json!(gesso_core::languages::places(path)).to_string())
            .bind(path)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(now, before, "{slug}");
            found.extend(now.0.or(now.1).map(|id| (slug, id)));
        }
        let found: Vec<_> = found.iter().map(|(at, id)| (*at, id.as_str())).collect();
        // Two items at one address: the route that comes first in the alphabet.
        assert_eq!(
            found,
            [
                ("about", "about"),
                ("blog/soup", "soup"),
                ("pt/blog/sopa", "sopa"),
                ("pt/blog/own", "own"),
                ("pt/blog/twice", "twice2"),
                ("de/news/both", "both1"),
                ("blog/page-here", "deep"),
                ("blog/off", "under"),
                ("blog/soup/page/2", "soup"),
            ]
        );
    }

    #[tokio::test]
    async fn the_page_of_an_item_counts_for_the_item() {
        let pool = crate::http::test_pool().await;
        for sql in [
            "INSERT INTO sites(id,name,domain,created_at) VALUES('s','Site','',0)",
            "INSERT INTO metric_sites VALUES('s')",
            "INSERT INTO pages(id,site_id,slug,title,tree_json,updated_at,published_slug,published_title,published_tree_json,published_seo_json,published_at)
             VALUES ('list','s','blog','Blog','{}',1,'blog','Blog','{}','{}',1)",
            "INSERT INTO collections(id,site_id,name,slug,route,title_field) VALUES ('c','s','Posts','posts','blog','title')",
            "INSERT INTO items(id,collection_id,slug,data_json,created_at,updated_at,published_slug,published_data_json,published_seo_json,published_at,first_published_at)
             VALUES ('live','c','new','{\"title\":\"Draft\"}',1,1,'soup','{\"title\":\"Soup\"}','{}',1,1),
                    ('draft','c','secret','{}',1,1,NULL,NULL,NULL,NULL,NULL)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let slugs = [
            "blog/soup",
            "blog/soup",
            "blog/secret",
            "blog/new",
            "blog/page/3",
        ];
        for (i, slug) in slugs.iter().enumerate() {
            let view = json!({"view":format!("12345678-1234-1234-1234-{i:012}"),"metric":"view","value":1,"slug":slug});
            let sent = Request::post("/metrics/s")
                .header(header::ORIGIN, "http://localhost")
                .header(header::HOST, "localhost")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(view.to_string()))
                .unwrap();
            let status = app.clone().oneshot(sent).await.unwrap().status();
            assert_eq!(status, StatusCode::NO_CONTENT);
        }
        let row = |id: &str, title: &str, path: &str, n| {
            (Some(id.into()), Some(title.into()), Some(path.into()), n)
        };
        assert_eq!(
            page_counts(&pool, "s", today()).await.unwrap(),
            vec![
                (None, None, None, 2),
                row("live", "Soup", "blog/soup", 2),
                row("list", "Blog", "blog", 1),
            ]
        );
        sqlx::query("UPDATE page_measurements SET lcp=5 WHERE item_id='live'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            percentile(&pool, "s", today(), "lcp", Some("live"))
                .await
                .unwrap(),
            (2, Some(5.))
        );
    }
}
