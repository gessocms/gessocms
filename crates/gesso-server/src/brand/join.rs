//! `gesso join`: a new website of a location, from an empty folder and the
//! invitation of head office.

use super::home::{turn_on_in, use_invitation};
use crate::config::Config;
use crate::http::AppState;
use crate::import::DEFAULT_SITE_DOMAIN;
use crate::{secretbox, startup};
use gesso_core::content::{new_id, Site};
use gesso_db::{audit, sites, DbError};
use std::error::Error;

#[derive(Debug, Clone, clap::Args)]
pub struct JoinArgs {
    /// The invitation, as head office copied it.
    pub invitation: String,
    /// Name of the website, when there is none yet.
    #[arg(long, default_value = "Website")]
    pub name: String,
}

pub(crate) async fn run_cli(config: &mut Config, args: JoinArgs) -> Result<(), Box<dyn Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    let _data = startup::claim_data_dir(config)?;
    let keys = secretbox::load(config)?;
    let pool = startup::open_database(config).await?;
    secretbox::migrate(&pool, &keys).await?;
    config.secret = Some(keys.current);
    let state = AppState::new(config, pool.clone());

    let mut all = sites::list(&pool).await?;
    let site = match (all.pop(), all.is_empty()) {
        (Some(site), true) => site,
        (Some(_), false) => {
            return Err(
                "there are several websites here. Join in the editor of the right one".into(),
            )
        }
        (None, _) => {
            let mut tx = gesso_db::begin_immediate(&pool).await?;
            let site = Site {
                id: new_id(),
                name: args.name.clone(),
                domain: DEFAULT_SITE_DOMAIN.into(),
                settings: serde_json::Map::new(),
                created_at: 0,
            };
            let site = sites::create_in(&mut tx, site).await?;
            tx.commit().await.map_err(DbError::from)?;
            site
        }
    };
    let mut conn = pool.acquire().await?;
    if gesso_db::brand::home::get_in(&mut conn, &site.id)
        .await?
        .is_some()
    {
        return Err(
            "this website belongs to a head office already. Leave it in the editor first".into(),
        );
    }
    if gesso_db::brand::office::get_in(&mut conn, &site.id)
        .await?
        .is_some()
    {
        return Err("this website is a head office itself".into());
    }
    drop(conn);
    let home = use_invitation(&state, &site.id, &args.invitation, None)
        .await
        .map_err(|why| why.text())?;
    let mut tx = gesso_db::begin_immediate(&pool).await?;
    turn_on_in(&mut tx, &site.id).await?;
    gesso_db::brand::home::join_in(&mut tx, &home).await?;
    let event = "brand.home_joined";
    audit::record(
        &mut *tx,
        event,
        None,
        Some(&site.id),
        None,
        Some(&home.name),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    pool.close().await;
    println!(
        "This website belongs to {} now. Start gesso to fetch its pages.",
        home.name
    );
    Ok(())
}
