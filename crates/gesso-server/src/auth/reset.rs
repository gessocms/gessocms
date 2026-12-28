//! `gesso reset-owner`: the way back in for an owner who lost every other.
//!
//! Whoever can run this can already read and write the database, so it asks
//! for no proof. It prints a one-time key; the new password is chosen in the
//! browser and never passes through the terminal.

use super::session;
use crate::config::Config;
use crate::startup;
use gesso_core::roles::Role;
use gesso_db::two_factor::Methods;
use gesso_db::users::User;
use gesso_db::DbError;
use sqlx::SqlitePool;

const TTL_MS: i64 = 3_600_000;

/// Flags for `gesso reset-owner`.
#[derive(Debug, Clone, clap::Args)]
pub struct ResetOwnerArgs {
    /// Email address or name of the owner. Needed when there are several.
    #[arg(long, value_name = "EMAIL")]
    pub user: Option<String>,

    /// Also turn off two-step sign-in, for a lost phone without recovery codes.
    #[arg(long)]
    pub remove_two_factor: bool,
}

pub async fn run_cli(
    config: &Config,
    args: ResetOwnerArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let pool = startup::open_existing(config).await?;
    let owners = owners(&pool).await?;
    let (user, how) = choose(&owners, args.user.as_deref())?;

    let token = session::new_token()?;
    let now = gesso_db::now_ms();
    // Whatever is required: the new password has to open something.
    let exempted = gesso_db::sso::exempt(&pool, &user.id).await?;
    gesso_db::passwords::create_reset(
        &pool,
        gesso_db::sessions::Asked::Here,
        &user.id,
        &session::hash_token(&token),
        args.remove_two_factor,
        now,
        now + TTL_MS,
    )
    .await?;
    gesso_db::audit::record(
        &mut *gesso_db::turn(&pool).await?,
        "reset_link_created",
        None,
        Some(&user.id),
        None,
        Some(&detail(args.remove_two_factor, exempted)),
    )
    .await?;
    let origin = startup::known_origin(config, &pool).await;
    pool.close().await;

    println!(
        "One-time link for {}, valid for one hour:\n",
        label(user, how)
    );
    println!("  {origin}/editor/?reset#{token}\n");
    println!("Open it to choose a new password. All devices of this account are signed out then.");
    if exempted {
        println!(
            "From now on this owner can sign in without the identity provider, although it is required for others, and whether or not the link is used. Change that under Team when it is not needed any more."
        );
    }
    if how.two_factor {
        println!(
            "{}",
            if args.remove_two_factor {
                "Two-step sign-in is turned off at the same time."
            } else {
                "Two-step sign-in stays on. If the phone and the recovery codes are gone too, run this again with --remove-two-factor."
            }
        );
    }
    Ok(())
}

/// For the audit log.
fn detail(remove_two_factor: bool, exempted: bool) -> String {
    let mut detail = "command line".to_owned();
    if remove_two_factor {
        detail.push_str(", removes two-step sign-in");
    }
    if exempted {
        detail.push_str(", owner can now sign in without the identity provider");
    }
    detail
}

fn label(user: &User, how: &Methods) -> String {
    match &how.email {
        Some(email) if !email.eq_ignore_ascii_case(&user.name) => {
            format!("{} ({email})", user.name)
        }
        _ => user.name.clone(),
    }
}

async fn owners(pool: &SqlitePool) -> Result<Vec<(User, Methods)>, DbError> {
    let methods = gesso_db::two_factor::methods(pool).await?;
    let all = gesso_db::users::list(pool).await?.into_iter();
    let owners = all.filter(|u| u.role == Role::Owner).filter_map(|u| {
        let m = methods.iter().find(|m| m.user_id == u.id)?.clone();
        Some((u, m))
    });
    Ok(owners.collect())
}

/// Whom a command on the server acts for: the only owner, or the named one.
pub(crate) async fn owner(
    pool: &SqlitePool,
    wanted: Option<&str>,
) -> Result<User, Box<dyn std::error::Error>> {
    let owners = owners(pool).await?;
    Ok(choose(&owners, wanted)?.0.clone())
}

fn choose<'a>(
    owners: &'a [(User, Methods)],
    wanted: Option<&str>,
) -> Result<&'a (User, Methods), String> {
    let list = || {
        owners
            .iter()
            .map(|(u, m)| m.email.as_deref().unwrap_or(&u.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (owners, wanted) {
        ([], _) => Err(
            "nobody owns this Gesso yet. Start it and open the editor to create the owner account"
                .into(),
        ),
        (_, Some(wanted)) => owners
            .iter()
            .find(|(u, m)| {
                u.name.eq_ignore_ascii_case(wanted)
                    || m.email
                        .as_deref()
                        .is_some_and(|e| e.eq_ignore_ascii_case(wanted))
            })
            .ok_or_else(|| format!("no owner is called {wanted:?}. Owners: {}", list())),
        ([only], None) => Ok(only),
        _ => Err(format!(
            "there are several owners. Choose one with --user: {}",
            list()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(name: &str, email: Option<&str>) -> (User, Methods) {
        let user = User {
            id: name.into(),
            name: name.into(),
            role: Role::Owner,
            design: false,
            messages: false,
            own: None,
            created_at: 0,
        };
        let methods = Methods {
            user_id: name.into(),
            email: email.map(str::to_owned),
            two_factor: false,
            passkeys: 0,
        };
        (user, methods)
    }

    #[test]
    fn chooses_the_only_owner_or_asks() {
        let ada = owner("Ada", Some("ada@example.com"));
        let bob = owner("Bob", None);
        assert!(choose(&[], None).unwrap_err().contains("nobody owns"));
        assert_eq!(
            choose(std::slice::from_ref(&ada), None).unwrap().0.name,
            "Ada"
        );
        let both = [ada, bob];
        let err = choose(&both, None).unwrap_err();
        assert!(err.contains("ada@example.com, Bob"), "{err}");
        for (typed, name) in [("ADA@example.com", "Ada"), ("ada", "Ada"), ("bob", "Bob")] {
            assert_eq!(choose(&both, Some(typed)).unwrap().0.name, name);
        }
        assert!(choose(&both, Some("eve")).is_err());
    }
}
