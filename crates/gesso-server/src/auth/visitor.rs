//! What a visitor from support may do, beyond what their role says, and the
//! note of what they looked at. What they change is in the activity log like
//! the work of everybody.

use crate::http::{ip_of, ApiError, AppState};
use axum::extract::{OriginalUri, Request};
use axum::response::{IntoResponse, Response};
use gesso_db::sessions::SessionUser;

/// Ways to stay longer or to come back: an account that has a password, a
/// connected app, a key.
const SHUT: &[&str] = &[
    "/api/auth/",
    "/api/editor/connect",
    "/api/editor/api-keys",
    "/api/editor/ai/key",
];
/// What a screen asks for by itself, all the time, and that shows no content.
const NOISE: &[&str] = &["notifications", "status", "presence"];

/// What a visitor asks for, taken from a request that others need whole.
pub(super) enum Asks {
    Nothing,
    Shut,
    Look {
        who: String,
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
                who: user.user_id.clone(),
                subject,
                place,
                ip: ip_of(state, req).to_string(),
            },
            None => Self::Nothing,
        }
    }

    /// Whether this is not for visitors at all.
    pub(super) fn is_shut(&self) -> bool {
        matches!(self, Self::Shut)
    }

    /// Write down what they were shown. If that fails, they are not shown it.
    pub(super) async fn write_down(self, state: &AppState, answer: Response) -> Response {
        let Self::Look {
            who,
            subject,
            place,
            ip,
        } = self
        else {
            return answer;
        };
        if answer.status().is_client_error() || answer.status().is_server_error() {
            return answer;
        }
        let (subject, place) = (subject.as_deref(), place.as_deref());
        match gesso_db::support::note_look(&state.pool, &who, subject, place, &ip).await {
            Ok(_) => answer,
            Err(error) => ApiError::from(error).into_response(),
        }
    }
}

/// The page or item, or else the place, like `forms`.
fn looked_at(path: &str) -> Option<(Option<String>, Option<String>)> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| NOISE.contains(part)) {
        return None;
    }
    if let ["pages" | "items", id, ..] = parts.as_slice() {
        return Some((Some((*id).to_owned()), None));
    }
    // Of a suggestion, whichever part of it the review shows.
    if let ["sites", _, "changes", ..] = parts.as_slice() {
        return Some((None, Some("changes".to_owned())));
    }
    let is_word = |part: &&&str| {
        let word = part.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        word && part.len() < 24
    };
    let words = parts.iter().filter(is_word).copied();
    // Everything is in a site, and there is one.
    let words: Vec<&str> = words.filter(|word| *word != "sites").collect();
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
        assert_eq!(place(&format!("sites/{page}/forms")), Some("forms".into()));
        assert_eq!(place("media"), Some("media".into()));
        let change = format!("sites/{page}/changes/ch_7k2m/of/{page}/checks");
        assert_eq!(place(&change), Some("changes".into()));
        assert_eq!(looked_at("notifications"), None);
        assert_eq!(looked_at("sites"), None);
    }
}
