//! Opt-in, same-host field measurements. A view ID lives for one document only.
use crate::auth::AuthUser;
use crate::http::{wire::Res, ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post},
    Extension, Json, Router,
};
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn public_router() -> Router<AppState> {
    Router::new().route(
        "/metrics/{site}",
        post(record).layer(DefaultBodyLimit::max(512)),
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
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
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
    tx.commit().await.map_err(DbError::from)?;
    // The script is part of the published pages, so the switch rebuilds them.
    let exported = crate::publish::export_and_deploy(&state).await;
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

async fn record(
    State(state): State<AppState>,
    Path(site): Path<String>,
    headers: HeaderMap,
    Json(sample): Json<Sample>,
) -> Res<StatusCode> {
    // The global CSRF middleware checks the origin against Host when present.
    if !headers.contains_key(header::ORIGIN) {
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
    // Vitals can arrive before the page view. Merge in either order.
    let day = today();
    let changed = sqlx::query(
        "INSERT INTO page_measurements(site_id,view_id,day,viewed,lcp,inp,cls,page_id)
      SELECT m.site_id,?,?,?,?,?,?,p.id FROM metric_sites m
      LEFT JOIN pages p ON p.site_id=m.site_id AND p.published_at IS NOT NULL AND p.published_slug=?
      WHERE m.site_id=?
      ON CONFLICT(site_id,view_id) DO UPDATE SET
        page_id=CASE WHEN viewed=0 THEN excluded.page_id ELSE page_id END,
        viewed=max(viewed,excluded.viewed), lcp=coalesce(excluded.lcp,lcp),
        inp=coalesce(excluded.inp,inp), cls=coalesce(excluded.cls,cls)",
    )
    .bind(view)
    .bind(day)
    .bind(column == "viewed")
    .bind((column == "lcp").then_some(value))
    .bind((column == "inp").then_some(value))
    .bind((column == "cls").then_some(value))
    .bind(slug.filter(|_| column == "viewed"))
    .bind(&site)
    .execute(&state.pool)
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
            .execute(&state.pool)
            .await
            .map_err(DbError::from)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Period {
    days: i64,
    page: Option<String>,
}

async fn report(
    State(state): State<AppState>,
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
         AND (? IS NULL OR page_id=?) GROUP BY day ORDER BY day DESC",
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
        json!({"owner":user.role.can(Permission::ManageSettings),"enabled":enabled,"today":today,"pages":pages,"days":days,"vitals":vitals}),
    ))
}

type PageCount = (Option<String>, Option<String>, Option<String>, i64);

async fn page_counts(
    pool: &sqlx::SqlitePool,
    site: &str,
    first: i64,
) -> Result<Vec<PageCount>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id,p.published_title,p.published_slug,count(*)
        FROM page_measurements m LEFT JOIN pages p
          ON p.id=m.page_id AND p.site_id=m.site_id AND p.published_at IS NOT NULL
        WHERE m.site_id=? AND m.day>=? AND m.viewed=1
        GROUP BY p.id ORDER BY count(*) DESC,p.id",
    )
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
          AND (? IS NULL OR page_id=?)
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
}
