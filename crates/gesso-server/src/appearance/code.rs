//! Code from other services: what an owner allowed, and under which names
//! editors put it on a page. Part of the look, so a change of it reaches the
//! pages like one of the design, but no earlier look brings it back.

use super::*;
use gesso_core::roles::Role;
use gesso_render::{CodeEmbed, OutsideCode};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/sites/{site_id}/code", get(read).put(save))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    /// Of the look that was read.
    revision: u32,
    on: bool,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    embeds: Vec<CodeEmbed>,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 512 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

impl Appearance {
    /// What an owner allowed, with nothing in it on a site that has none.
    pub fn code(&self) -> OutsideCode {
        self.code.clone().unwrap_or_default()
    }
}

/// The hosts that no code may be let in from: a frame that shows the site or the
/// editor would have their rights.
async fn own_hosts(conn: &mut SqliteConnection, s: &AppState, id: &str) -> Res<Vec<String>> {
    let site = gesso_db::sites::get_in(&mut *conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let editor = crate::http::origin_host(&s.origin);
    let own = editor.into_iter().chain([site.domain.as_str()]);
    Ok(own.map(str::to_ascii_lowercase).collect())
}

/// What somebody can put on a page, by its name. Nothing while it is off.
fn placeable(code: &OutsideCode) -> Vec<Value> {
    let named = |embed: &CodeEmbed| json!({ "id": embed.id, "name": embed.name });
    code.embeds.iter().filter(|_| code.on).map(named).collect()
}

/// The same for the list of blocks to add.
pub(crate) async fn placeable_in(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Value>> {
    Ok(placeable(&load_in(conn, site).await?.code()))
}

/// Everybody who puts blocks on a page needs the names. The code itself, and
/// what it may reach, is for owners.
async fn answer(
    conn: &mut SqliteConnection,
    s: &AppState,
    id: &str,
    user: &AuthUser,
    doc: &Appearance,
) -> Res<Value> {
    let code = doc.code();
    if user.0.role != Role::Owner {
        return Ok(json!({ "on": code.on, "embeds": placeable(&code) }));
    }
    let own = own_hosts(conn, s, id).await?;
    let mut out = json!(code);
    out["hosts"] = json!(code.hosts);
    out["embeds"] = code.embeds.iter().map(|embed| json!(embed)).collect();
    out["revision"] = json!(doc.revision);
    // Scripts of the pages stay away from the address with the editor.
    out["besideEditor"] = json!(own.len() < 2 || own[0] == own[1]);
    Ok(out)
}

async fn read(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    let doc = load_in(&mut conn, &id).await?;
    gesso_db::sites::get_in(&mut conn, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(answer(&mut conn, &s, &id, &user, &doc).await?))
}

/// What the audit log says about it: every host, by what may reach it.
fn told(code: &OutsideCode) -> String {
    let mut out = String::from(if code.on { "on" } else { "off" });
    if !code.hosts.is_empty() {
        out += &format!("; pages: {}", code.hosts.join(" "));
    }
    for embed in &code.embeds {
        let to = match embed.is_file() {
            true => embed.hosts.join(" "),
            false => embed.address.clone(),
        };
        out += &format!("; {}: {to}", embed.name);
    }
    if out.chars().count() > 1000 {
        out = out.chars().take(1000).collect::<String>() + "…";
    }
    out
}

async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(body): Wire<Change>,
) -> Res<Json<Value>> {
    // A role of the site's own that holds the settings is not enough: this lets
    // code of strangers onto the pages.
    if user.0.role != Role::Owner {
        return Err(ApiError::not_allowed().into());
    }
    let mut tx = user.begin(&s.pool).await?;
    let own = own_hosts(&mut tx, &s, &id).await?;
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut doc = load_in(&mut tx, &id).await?;
    if doc.revision != body.revision {
        return Err(stale());
    }
    let mut code = OutsideCode {
        on: body.on,
        hosts: body.hosts,
        embeds: body.embeds,
    };
    let known = doc.code();
    for embed in &mut code.embeds {
        // A block leads to the one it was made for, so nobody else picks an id.
        if !known.embeds.iter().any(|one| one.id == embed.id) {
            embed.id = gesso_core::content::new_id();
        }
    }
    let code = code
        .checked(&own)
        .map_err(|(field, message)| Fail::field(field, message))?;
    if code != known {
        if approvals::required(&mut tx, &id).await? {
            let admitted = bypass.admit(&mut tx, &user, &id, "appearance.update");
            admitted.await.map_err(Fail::from)?;
        }
        let ip = ip.to_string();
        let said = told(&code);
        doc.code = Some(code).filter(|code| !code.is_empty());
        doc = write_in(&mut tx, Actor::of(&user, &ip), &id, doc).await?;
        gesso_db::audit::record(
            &mut *tx,
            "code.update",
            Some(&user.0.user_id),
            Some(&id),
            Some(&ip),
            Some(&said),
        )
        .await?;
    }
    let mut reply = answer(&mut tx, &s, &id, &user, &doc).await?;
    let owed = owe(&s);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&s);
    reply["staticExport"] = owed.pay().await.into();
    Ok(Json(reply))
}

#[cfg(test)]
mod tests;
