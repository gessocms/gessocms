//! What a visitor from support may do, beyond what their role says, and the
//! note of what they looked at. What they change is in the activity log like
//! the work of everybody.

use crate::http::{ip_of, ApiError, AppState};
use axum::extract::{OriginalUri, Request};
use gesso_db::sessions::SessionUser;

/// Ways to stay longer or to come back: an account that has a password, a
/// connected app, a key.
const SHUT: &[&str] = &["/api/auth/", "/api/editor/connect", "/api/editor/ai/key"];
/// What a screen asks for by itself, all the time.
const NOISE: &[&str] = &["notifications", "desk", "status", "presence", "inbox"];

/// What a visitor asks for, taken from a request that others need whole.
pub(super) enum Asks {
    Nothing,
    Shut,
    Look {
        subject: Option<String>,
        place: Option<String>,
        ip: String,
    },
}

impl Asks {
    pub(super) fn of(state: &AppState, user: &SessionUser, req: &Request) -> Self {
        if user.visits_until.is_none() {
            return Self::Nothing;
        }
        let whole = req.extensions().get::<OriginalUri>();
        let path = whole.map_or(req.uri(), |whole| &whole.0).path();
        if !req.method().is_safe() {
            let shut = SHUT.iter().any(|start| path.starts_with(start));
            // A change writes its row itself, in its own transaction.
            return match shut && path != "/api/auth/logout" {
                true => Self::Shut,
                false => Self::Nothing,
            };
        }
        match path.strip_prefix("/api/editor/").and_then(looked_at) {
            Some((subject, place)) => Self::Look {
                subject,
                place,
                ip: ip_of(state, req).to_string(),
            },
            None => Self::Nothing,
        }
    }

    /// Refuse what is not for visitors, and write down what they look at before
    /// they see it.
    pub(super) async fn settle(self, state: &AppState, user: &SessionUser) -> Result<(), ApiError> {
        match self {
            Self::Nothing => Ok(()),
            Self::Shut => Err(ApiError::not_allowed()),
            Self::Look { subject, place, ip } => {
                let (subject, place) = (subject.as_deref(), place.as_deref());
                let pool = &state.pool;
                gesso_db::support::note_look(pool, &user.user_id, subject, place, &ip).await?;
                Ok(())
            }
        }
    }
}

/// The page or item, or else the place, like `sites forms`.
fn looked_at(path: &str) -> Option<(Option<String>, Option<String>)> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| NOISE.contains(part)) {
        return None;
    }
    if let ["pages" | "items", id, ..] = parts.as_slice() {
        return Some((Some((*id).to_owned()), None));
    }
    let is_word = |part: &&&str| {
        let word = part.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        word && part.len() < 24
    };
    let words: Vec<&str> = parts.iter().filter(is_word).copied().collect();
    let place = words.join(" ");
    (!place.is_empty()).then_some((None, Some(place)))
}

#[cfg(test)]
mod tests {
    use super::looked_at;

    #[test]
    fn a_look_names_the_page_or_the_place() {
        let page = "0af17651916cd43dd8448eb211c80319";
        let subject = |path: &str| looked_at(path).and_then(|l| l.0);
        assert_eq!(
            subject(&format!("pages/{page}/versions")),
            Some(page.into())
        );
        let place = |path: &str| looked_at(path).and_then(|l| l.1);
        assert_eq!(
            place(&format!("sites/{page}/forms")),
            Some("sites forms".into())
        );
        assert_eq!(place("media"), Some("media".into()));
        assert_eq!(looked_at("notifications"), None);
    }
}
