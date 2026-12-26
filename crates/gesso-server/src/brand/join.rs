//! `gesso join`: a new website of a location, from an empty folder and the
//! invitation of head office.

use super::home::{settle_in_place_in, turn_on_in, use_invitation};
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
    /// Name of the website, when there is none yet. Without it, the website is
    /// called what head office calls the location.
    #[arg(long)]
    pub name: Option<String>,
    /// The same as in front of `join`: head office is on this computer or in a
    /// private network.
    #[arg(long)]
    pub brand_local: bool,
}

/// Until the invitation says what it is called.
const NO_NAME: &str = "Website";

pub(crate) async fn run_cli(config: &mut Config, args: JoinArgs) -> Result<(), Box<dyn Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    config.brand_local |= args.brand_local;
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
                name: args.name.clone().unwrap_or_else(|| NO_NAME.to_owned()),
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
    let (home, called) = use_invitation(&state, &site.id, &args.invitation, None)
        .await
        .map_err(|why| advice(&why.text()))?;
    let mut tx = gesso_db::begin_immediate(&pool).await?;
    turn_on_in(&mut tx, &site.id).await?;
    gesso_db::brand::home::join_in(&mut tx, &home).await?;
    let nameless = args.name.is_none() && site.name == NO_NAME;
    settle_in_place_in(&mut tx, &site.id, &called, nameless).await?;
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
        "This website belongs to {} now. Start gesso{} to fetch its pages.",
        home.name,
        if config.brand_local {
            " --brand-local"
        } else {
            ""
        }
    );
    Ok(())
}

/// What the editor says about a private network, as somebody at a terminal can
/// do it.
fn advice(why: &str) -> String {
    match why.contains("--brand-local") {
        true => format!(
            "{why} Here: gesso join --brand-local INVITATION, and gesso --brand-local after that"
        ),
        false => why.to_owned(),
    }
}
