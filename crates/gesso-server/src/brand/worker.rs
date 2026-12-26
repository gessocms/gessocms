//! Telling locations that something is new, and asking when head office said so.
//!
//! It sleeps until something is due: a change was sent, one begins or ends on
//! the clock of a location, a location that did not answer is told again, or
//! head office told this website.

use super::{news, take, MAX_PARALLEL};
use crate::alarm::Alarm;
use crate::http::AppState;
use gesso_db::brand::home;
use gesso_db::brand::office::{self, Network};
use gesso_db::DbError;
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::task::JoinSet;

const TABLES: &[&str] = &[
    "brand_locations",
    "brand_homes",
    "brand_requests",
    "site_extensions",
];

pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, TABLES);
    // Whatever was said while this server was off.
    if let Err(e) = ask_again(&state).await {
        tracing::error!(error = %e, "brand network");
    }
    let mut told: JoinSet<String> = JoinSet::new();
    let mut busy: BTreeSet<String> = BTreeSet::new();
    loop {
        let next = match step(&state, &mut told, &mut busy).await {
            Ok(next) => next,
            Err(e) => {
                tracing::error!(error = %e, "brand network");
                alarm.rest().await;
                continue;
            }
        };
        tokio::select! {
            () = alarm.wait(next) => {}
            Some(done) = told.join_next() => match done {
                Ok(id) => drop(busy.remove(&id)),
                Err(_) if told.is_empty() => busy.clear(),
                Err(_) => {}
            }
        }
    }
}

async fn ask_again(state: &AppState) -> Result<(), DbError> {
    let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM brand_homes)")
        .fetch_one(&state.pool)
        .await?;
    if any {
        let mut tx = crate::host::switch::turn(state).await?;
        home::all_ask_in(&mut tx).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// Do what is due. Returns when something is again.
async fn step(
    state: &AppState,
    told: &mut JoinSet<String>,
    busy: &mut BTreeSet<String>,
) -> Result<Option<i64>, DbError> {
    let now = gesso_db::now_ms();
    let mut conn = state.pool.acquire().await?;
    let (due, mut next) = home::due_in(&mut conn, now).await?;
    let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM brand_offices)")
        .fetch_one(&mut *conn)
        .await?;
    drop(conn);
    for one in due {
        if busy.len() < MAX_PARALLEL * 2 && busy.insert(one.site_id.clone()) {
            let (state, site) = (state.clone(), one.site_id);
            told.spawn(async move {
                // Why it did not work is written down there.
                let _ = take::run(&state, &site, take::By::News).await;
                site
            });
        }
    }
    if any {
        let more = office_step(state, now, told, busy).await?;
        next = [next, more].into_iter().flatten().min();
    }
    Ok(next)
}

async fn office_step(
    state: &AppState,
    now: i64,
    told: &mut JoinSet<String>,
    busy: &mut BTreeSet<String>,
) -> Result<Option<i64>, DbError> {
    let mut conn = state.pool.acquire().await?;
    let (agreed, mut next) = office::agreed_in(&mut conn, now).await?;
    let mut passed = BTreeSet::new();
    for site in office::busy_in(&mut conn).await? {
        let (some, then) = Network::load_in(&mut conn, &site).await?.moments(now);
        passed.extend(some);
        next = [next, then].into_iter().flatten().min();
    }
    drop(conn);
    if !agreed.is_empty() || !passed.is_empty() {
        let mut tx = crate::host::switch::turn(state).await?;
        for (site, request) in agreed {
            let done = super::office::answer_in(
                &mut tx,
                &site,
                &request.id,
                (true, &request.answer),
                None,
            );
            if done.await.is_err() {
                tracing::error!(id = %request.id, "a request could not be carried out");
                office::answer_in(&mut tx, &request.id, ("over", ""), None).await?;
            }
        }
        office::wake_in(&mut tx, &passed).await?;
        tx.commit().await?;
    }
    let mut conn = state.pool.acquire().await?;
    let room = MAX_PARALLEL.saturating_sub(busy.len());
    let (due, then) =
        office::due_in(&mut conn, now, busy, i64::try_from(room).unwrap_or(1)).await?;
    for location in due {
        let Some(office) = office::get_in(&mut conn, &location.site_id).await? else {
            continue;
        };
        busy.insert(location.id.clone());
        let state = state.clone();
        told.spawn(async move {
            let done = news::tell(&state, &office, &location).await;
            let trouble = done.err().map(|why| why.text());
            let noted = async {
                let mut tx = crate::host::switch::turn(&state).await?;
                office::told_in(&mut tx, &location, trouble.as_deref()).await?;
                tx.commit().await?;
                Ok::<_, DbError>(())
            };
            if let Err(e) = noted.await {
                tracing::error!(error = %e, "brand network");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            location.id
        });
    }
    // With all places taken, the next one to end looks again.
    let then = then.filter(|_| busy.len() < MAX_PARALLEL);
    Ok([next, then].into_iter().flatten().min())
}
