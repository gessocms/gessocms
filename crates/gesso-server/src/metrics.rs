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
use gesso_db::visits::{self, Visits};
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::oneshot;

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
    let seen = Seen {
        site,
        view,
        day: today(),
        slug: slug.filter(|_| column == "viewed"),
        column,
        value,
    };
    if !store(&state, seen).await? {
        return Err(ApiError::not_found().into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// One measurement as it is stored.
struct Seen {
    site: String,
    view: String,
    day: i64,
    slug: Option<String>,
    /// `viewed`, `lcp`, `inp` or `cls`.
    column: &'static str,
    value: f64,
}

/// Whether the site counts its visits, once the measurement is on the drive.
type Stored = Result<bool, ApiError>;

/// Measurements that wait for a turn to write. Each turn ends with a wait for
/// the drive, and a visit sends four measurements. With a turn for each, a few
/// dozen visitors kept everybody waiting who saves.
///
/// Whoever finds this empty takes a turn for all that are here by then. So there
/// is somebody on the way as long as anything is in it.
#[derive(Default)]
pub(crate) struct Waiting(Mutex<Vec<(Seen, oneshot::Sender<Stored>)>>);

/// As many are stored in one turn. It takes a few milliseconds.
const TOGETHER: usize = 200;

impl Waiting {
    fn all(&self) -> MutexGuard<'_, Vec<(Seen, oneshot::Sender<Stored>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The one on the way, until nothing is left. If it is stopped before that,
/// those who wait hear it, and the next one starts anew.
struct Carrier(Option<Arc<Waiting>>);

impl Carrier {
    /// At most so many of the next ones, or `None` once everything is taken. Then
    /// whoever comes next goes for a turn.
    fn some(&mut self, most: usize) -> Option<Vec<(Seen, oneshot::Sender<Stored>)>> {
        let waiting = self.0.as_ref()?;
        let mut all = waiting.all();
        let some = all.len().min(most);
        let some = all.drain(..some).collect();
        let done = all.is_empty();
        drop(all);
        if done {
            self.0 = None;
        }
        Some(some)
    }
}

impl Drop for Carrier {
    fn drop(&mut self) {
        if let Some(waiting) = &self.0 {
            waiting.all().clear();
        }
    }
}

async fn store(state: &AppState, seen: Seen) -> Stored {
    let (tell, told) = oneshot::channel();
    let first = {
        let mut all = state.views.all();
        all.push((seen, tell));
        all.len() == 1
    };
    if first {
        // Beside the request, which may be cut off while others count on it.
        let (pool, carrier) = (state.pool.clone(), Carrier(Some(Arc::clone(&state.views))));
        tokio::spawn(async move { carry(&pool, carrier).await });
    }
    told.await.unwrap_or_else(|_| Err(DbError::Busy.into()))
}

async fn carry(pool: &sqlx::SqlitePool, mut carrier: Carrier) {
    while carrier.0.is_some() {
        // Those who come while it waits go along.
        let turn = gesso_db::begin_immediate(pool).await;
        // If it did not come, nobody has to wait as long once more.
        let most = turn.as_ref().map_or(usize::MAX, |_| TOGETHER);
        let Some(some) = carrier.some(most) else {
            return;
        };
        let (seen, tell): (Vec<_>, Vec<_>) = some.into_iter().unzip();
        let stored = match turn {
            Ok(tx) => write(tx, &seen).await,
            Err(e) => Err(e),
        };
        match stored {
            Ok(known) => {
                for (tell, known) in tell.into_iter().zip(known) {
                    let _ = tell.send(Ok(known));
                }
            }
            // Nothing of it is stored, so all hear the same.
            Err(e) => {
                let e = ApiError::from(e);
                for tell in tell {
                    let _ = tell.send(Err(e));
                }
            }
        }
    }
}

/// For each of them whether its site counts visits. They are on the drive then.
async fn write(mut tx: gesso_db::Tx, all: &[Seen]) -> Result<Vec<bool>, DbError> {
    let mut known = Vec::with_capacity(all.len());
    for seen in all {
        known.push(put(&mut tx, seen).await?);
    }
    let mut cleared = HashSet::new();
    for (seen, known) in all.iter().zip(&known) {
        if *known && seen.column == "viewed" && cleared.insert(&seen.site) {
            sqlx::query("DELETE FROM page_measurements WHERE site_id=? AND day<?")
                .bind(&seen.site)
                .bind(seen.day - 89)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(known)
}

async fn put(conn: &mut sqlx::SqliteConnection, seen: &Seen) -> Result<bool, DbError> {
    let path = seen.slug.as_deref().map(first_page);
    let places = path.map(gesso_core::languages::places).unwrap_or_default();
    let vital = |column| (seen.column == column).then_some(seen.value);
    // Vitals can arrive before the page view. Merge in either order.
    // CROSS JOIN is the order in which SQLite looks: from the address to its item.
    // Left to itself it goes through every published item, while others wait to write.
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
    .bind(&seen.view)
    .bind(seen.day)
    .bind(seen.column == "viewed")
    .bind(vital("lcp"))
    .bind(vital("inp"))
    .bind(vital("cls"))
    .bind(serde_json::to_string(&places)?)
    .bind(path)
    .bind(&seen.site)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(changed > 0)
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
    let Visits {
        days,
        pages,
        vitals,
    } = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        visits::since(&mut conn, &site, first, period.page.as_deref()).await?
    };
    let [lcp, inp, cls] = vitals.map(|(n, p75)| json!({"n":n,"p75":p75}));
    let vitals = json!({"lcp":lcp,"inp":inp,"cls":cls});
    Ok(Json(
        json!({"owner":user.access().can(Permission::ManageSettings),"enabled":enabled,"today":today,"pages":pages,"days":days,"vitals":vitals}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{App, Steps, SITE};
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    async fn since(pool: &sqlx::SqlitePool, first: i64, page: Option<&str>) -> Visits {
        let mut conn = pool.acquire().await.unwrap();
        visits::since(&mut conn, "s", first, page).await.unwrap()
    }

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
            since(&pool, today(), None).await.vitals[0],
            (4, Some(3000.))
        );
        assert_eq!(since(&pool, today(), None).await.vitals[1], (0, None));
        assert_eq!(since(&pool, today() + 1, None).await.vitals[0], (0, None));
        assert_eq!(
            since(&pool, today(), None).await.pages,
            vec![
                (None, None, None, 2),
                (Some("home".into()), Some("Home".into()), Some("".into()), 2)
            ]
        );
        assert_eq!(
            since(&pool, today(), Some("home")).await.vitals[0],
            (2, Some(2000.))
        );
        assert_eq!(
            since(&pool, today(), Some("other")).await.vitals[0],
            (0, None)
        );
        sqlx::query("DELETE FROM metric_sites")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(since(&pool, today(), None).await.vitals[0], (0, None));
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

    /// A visitor's measurement on its way, and how it ended.
    type Sent = tokio::task::JoinHandle<u16>;

    /// Send these beside each other, and wait until `waiting` stand in line.
    async fn send_all(app: &App, all: Vec<(String, Value)>, waiting: usize) -> Vec<Sent> {
        let mut sent = Vec::new();
        for (site, body) in all {
            let request = Request::post(format!("/metrics/{site}"))
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::HOST, "localhost:4848")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            // Past the limit for one address, which is not what this is about.
            let (state, before) = (app.state.clone(), app.state.views.all().len());
            sent.push(tokio::spawn(async move {
                let app = public_router().with_state(state);
                app.oneshot(request).await.unwrap().status().as_u16()
            }));
            while waiting > 0 && app.state.views.all().len() == before {
                tokio::task::yield_now().await;
            }
        }
        assert_eq!(app.state.views.all().len(), waiting);
        sent
    }

    fn one(view: usize, metric: &str, value: f64) -> (String, Value) {
        let view = format!("12345678-1234-1234-1234-{view:012}");
        let slug = (metric == "view").then_some("prices");
        let body = json!({ "view": view, "metric": metric, "value": value, "slug": slug });
        (SITE.into(), body)
    }

    async fn counting(dir: &std::path::Path) -> (App, Steps) {
        let (app, steps) = App::counted(dir).await;
        sqlx::query("INSERT INTO metric_sites VALUES (?)")
            .bind(SITE)
            .execute(&app.pool)
            .await
            .unwrap();
        (app, steps)
    }

    async fn rows(app: &App) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM page_measurements")
            .fetch_one(&app.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn what_waits_together_is_stored_in_one_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (app, steps) = counting(dir.path()).await;
        let mut all = Vec::new();
        for view in 0..10 {
            let vitals = [
                one(view, "LCP", 900.5),
                one(view, "CLS", 0.1),
                one(view, "INP", 40.),
            ];
            all.extend(vitals);
            // The view itself comes last for some, and first for others.
            let at = if view % 2 == 0 {
                all.len()
            } else {
                all.len() - 3
            };
            all.insert(at, one(view, "view", 1.));
        }
        // Somebody whose site does not count is told so, among the others.
        all.insert(7, ("other".into(), one(99, "view", 1.).1));
        let turn = gesso_db::turn(&app.pool).await.unwrap();
        let sent = send_all(&app, all, 41).await;
        steps.visits();
        drop(turn);
        for (i, sent) in sent.into_iter().enumerate() {
            assert_eq!(sent.await.unwrap(), if i == 7 { 404 } else { 204 }, "{i}");
        }
        assert_eq!(steps.visits(), 1, "turns to write");
        let whole: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM page_measurements WHERE viewed=1 AND lcp=900.5 AND cls=0.1 AND inp=40",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!((whole, rows(&app).await), (10, 10));
    }

    #[tokio::test]
    async fn more_than_fit_into_one_turn_are_all_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (app, steps) = counting(dir.path()).await;
        let many = 2 * TOGETHER + 1;
        let turn = gesso_db::turn(&app.pool).await.unwrap();
        let all = (0..many).map(|view| one(view, "view", 1.)).collect();
        let sent = send_all(&app, all, many).await;
        steps.visits();
        drop(turn);
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 204);
        }
        assert_eq!(steps.visits(), 3, "turns to write");
        assert_eq!(rows(&app).await, many as i64);
    }

    #[tokio::test]
    async fn one_visitor_who_leaves_takes_nobody_along() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        let turn = gesso_db::turn(&app.pool).await.unwrap();
        let all = (0..5).map(|view| one(view, "view", 1.)).collect();
        let mut sent = send_all(&app, all, 5).await;
        // The first one goes for the turn of all.
        let first = sent.remove(0);
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        drop(turn);
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 204);
        }
        assert!(rows(&app).await >= 4);
        let sent = send_all(&app, vec![one(9, "view", 1.)], 0).await;
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 204);
        }
    }

    #[tokio::test]
    async fn nobody_hears_that_it_is_stored_when_it_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        let last = gesso_db::begin_immediate(&app.pool).await.unwrap();
        let all = (0..5).map(|view| one(view, "view", 1.)).collect();
        let sent = send_all(&app, all, 5).await;
        // A backup is being put back, so nothing may be written.
        let shut = gesso_db::Shut::after(last).await.unwrap();
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 503);
        }
        assert_eq!(rows(&app).await, 0);
        drop(shut);
        for sent in send_all(&app, vec![one(1, "view", 1.)], 0).await {
            assert_eq!(sent.await.unwrap(), 204);
        }
        assert_eq!(rows(&app).await, 1);
    }

    #[tokio::test]
    async fn nobody_waits_longer_than_for_one_turn_when_none_comes() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        let many = 2 * TOGETHER + 1;
        let turn = gesso_db::turn(&app.pool).await.unwrap();
        let all = (0..many).map(|view| one(view, "view", 1.)).collect();
        let sent = send_all(&app, all, many).await;
        let since = std::time::Instant::now();
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 503);
        }
        // One turn is waited for ten seconds. In parts it would be thirty.
        assert!(since.elapsed().as_secs() < 20, "{:?}", since.elapsed());
        drop(turn);
        for sent in send_all(&app, vec![one(1, "view", 1.)], 0).await {
            assert_eq!(sent.await.unwrap(), 204);
        }
        assert_eq!(rows(&app).await, 1);
    }

    /// One that does not fit takes the others of its turn along. They all hear it.
    #[tokio::test]
    async fn a_full_drive_is_told_to_everybody_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        for sent in send_all(&app, vec![one(1, "view", 1.)], 0).await {
            assert_eq!(sent.await.unwrap(), 204);
        }
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        // Room for a few of them, but not for all.
        gesso_db::open::limit(&app.pool, (pages as u64 + 2) * 4096)
            .await
            .unwrap();
        let turn = gesso_db::turn(&app.pool).await.unwrap();
        let all = (100..300).map(|view| one(view, "view", 1.)).collect();
        let sent = send_all(&app, all, TOGETHER).await;
        drop(turn);
        for sent in sent {
            assert_eq!(sent.await.unwrap(), 507);
        }
        assert_eq!(rows(&app).await, 1);
        // Later ones that fit are stored: nobody is stuck in the line.
        for sent in send_all(&app, vec![one(1, "LCP", 5.)], 0).await {
            assert_eq!(sent.await.unwrap(), 204);
        }
    }

    #[tokio::test]
    async fn what_is_deleted_while_views_wait_harms_no_other_view() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        for sql in [
            "INSERT INTO sites(id,name,domain,created_at) VALUES('gone','Gone','',0)",
            "INSERT INTO metric_sites VALUES('gone')",
            "INSERT INTO pages(id,site_id,slug,title,tree_json,updated_at,published_slug,published_title,published_tree_json,published_seo_json,published_at)
             SELECT value, (SELECT id FROM sites WHERE id<>'gone'), value, 'P', '{}', 1, value, 'P', '{}', '{}', 1
             FROM json_each('[\"prices\",\"old\"]')",
            "INSERT INTO collections(id,site_id,name,slug,route,title_field)
             SELECT 'c', id, 'Posts', 'posts', 'blog', 'title' FROM sites WHERE id<>'gone'",
            "INSERT INTO items(id,collection_id,slug,data_json,created_at,updated_at,published_slug,published_data_json,published_seo_json,published_at,first_published_at)
             SELECT value, 'c', value, '{}', 1, 1, value, '{}', '{}', 1, 1 FROM json_each('[\"soup\",\"cake\"]')",
        ] {
            sqlx::query(sql).execute(&app.pool).await.unwrap();
        }
        let at = |view, slug: &str| {
            let (site, mut body) = one(view, "view", 1.);
            body["slug"] = slug.into();
            (site, body)
        };
        let gone = ("gone".to_owned(), one(6, "view", 1.).1);
        let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
        let all = vec![
            at(1, "prices"),
            at(2, "old"),
            at(3, "blog/soup"),
            at(4, "blog/cake"),
            one(5, "LCP", 7.),
            gone,
        ];
        let sent = send_all(&app, all, 6).await;
        for sql in [
            "DELETE FROM pages WHERE id='old'",
            "DELETE FROM items WHERE id='cake'",
            "DELETE FROM sites WHERE id='gone'",
        ] {
            sqlx::query(sql).execute(&mut *tx).await.unwrap();
        }
        tx.commit().await.unwrap();
        let mut heard = Vec::new();
        for sent in sent {
            heard.push(sent.await.unwrap());
        }
        assert_eq!(heard, [204, 204, 204, 204, 204, 404]);
        let of: Vec<Option<String>> = sqlx::query_scalar(
            "SELECT coalesce(page_id,item_id) FROM page_measurements ORDER BY view_id",
        )
        .fetch_all(&app.pool)
        .await
        .unwrap();
        let of: Vec<_> = of.iter().map(Option::as_deref).collect();
        assert_eq!(of, [Some("prices"), None, Some("soup"), None, None]);
    }

    #[tokio::test]
    async fn if_the_one_on_the_way_is_stopped_the_others_hear_it() {
        let waiting = Arc::new(Waiting::default());
        let carrier = Carrier(Some(Arc::clone(&waiting)));
        let (tell, told) = oneshot::channel();
        let seen = Seen {
            site: SITE.into(),
            view: String::new(),
            day: 1,
            slug: None,
            column: "lcp",
            value: 1.,
        };
        waiting.all().push((seen, tell));
        drop(carrier);
        assert!(told.await.is_err());
        // So the next one finds nobody, and goes itself.
        assert!(waiting.all().is_empty());
    }

    #[tokio::test]
    async fn a_view_clears_the_days_that_are_over() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = counting(dir.path()).await;
        for (view, ago) in [("last", 89), ("over", 90), ("long", 400)] {
            sqlx::query(
                "INSERT INTO page_measurements(site_id,view_id,day,viewed) VALUES (?,?,?,1)",
            )
            .bind(SITE)
            .bind(view)
            .bind(today() - ago)
            .execute(&app.pool)
            .await
            .unwrap();
        }
        for (metric, left) in [("LCP", 4), ("view", 2)] {
            for sent in send_all(&app, vec![one(1, metric, 1.)], 0).await {
                assert_eq!(sent.await.unwrap(), 204);
            }
            assert_eq!(rows(&app).await, left, "{metric}");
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
            since(&pool, today(), None).await.pages,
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
            since(&pool, today(), Some("live")).await.vitals[0],
            (2, Some(5.))
        );
    }
}
