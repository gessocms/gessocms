//! JSON error body shared by the HTTP layer.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

/// Stable error payload. Keep keys small so clients can match on `error`.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error: &'static str,
    pub message: &'static str,
}

/// Request failure with a JSON body.
///
/// Constructors stay additive so handler PRs can reuse this type. `From<DbError>`
/// lists every current variant so a new one fails to compile until it is mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiError {
    status: StatusCode,
    error: &'static str,
    message: &'static str,
}

impl ApiError {
    /// Whether it is no fault of whoever asked: something failed, or is busy.
    pub(crate) fn is_ours(&self) -> bool {
        self.status.is_server_error()
    }

    pub const fn forbidden(message: &'static str) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "forbidden",
            message,
        }
    }

    /// 403 for somebody whose role may not do this.
    pub const fn not_allowed() -> Self {
        Self::forbidden("You don’t have permission to do that.")
    }

    /// 403 for somebody who works on a part of the site only.
    pub const fn outside() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "outside",
            message: "This is outside the part of the site you work on.",
        }
    }

    /// 403: rights that whoever asks does not have.
    pub const fn more_than_own() -> Self {
        Self::forbidden("Nobody can give or take away more than they may do themselves.")
    }

    /// The request names a host this server does not answer for.
    pub const fn misdirected(message: &'static str) -> Self {
        Self {
            status: StatusCode::MISDIRECTED_REQUEST,
            error: "wrong_host",
            message,
        }
    }

    pub const fn unauthorized() -> Self {
        Self::locked("Sign in again to continue.")
    }

    /// 401 for something else than an account, such as a password of its own.
    /// 401 in the demo, where nobody signs in again.
    pub const fn demo_over(message: &'static str) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: "demo_over",
            message,
        }
    }

    pub const fn locked(message: &'static str) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: "unauthorized",
            message,
        }
    }

    /// Signed in, but the role needs a second step that is not set up yet.
    pub const fn two_factor_required() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "two_factor_required",
            message:
                "Your role needs two-step sign-in now. Sign in again with a second step to go on.",
        }
    }

    pub const fn bad_request(message: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error: "bad_request",
            message,
        }
    }

    pub const fn too_many(message: &'static str) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            error: "rate_limited",
            message,
        }
    }

    pub const fn rate_limited() -> Self {
        Self::too_many("Too many attempts. Wait a moment and try again.")
    }

    /// 503: nothing may be changed for now, see [`crate::host::switch`].
    pub const fn read_only() -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "read_only",
            message: "Nothing can be changed right now: this site is set to read-only.",
        }
    }

    /// 503: a backup is about to take the place of all of this, see
    /// [`crate::host::switch::Stopped`].
    pub const fn restoring() -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "read_only",
            message:
                "Nothing was changed: a backup is being put in place. Try again in a few minutes.",
        }
    }

    /// 507: the files here may not take more.
    pub const fn no_room(message: &'static str) -> Self {
        Self {
            status: StatusCode::INSUFFICIENT_STORAGE,
            error: "no_room",
            message,
        }
    }

    pub const fn unavailable(message: &'static str) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "unavailable",
            message,
        }
    }

    pub const fn bad_gateway() -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            error: "provider",
            message: "provider request failed",
        }
    }

    /// 503 + `Retry-After`: the server is at capacity for this kind of work.
    pub const fn busy() -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "busy",
            message: "too many uploads in progress, retry shortly",
        }
    }

    /// 503 + `Retry-After`: others wrote for too long. Nothing was changed.
    pub const fn database_busy() -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "busy",
            message: "The server is busy. Nothing was changed. Try again in a moment.",
        }
    }

    pub const fn not_found() -> Self {
        Self::missing("This does not exist, or not any more. Reload to see what is there now.")
    }

    /// 404 with a message for people.
    pub const fn missing(message: &'static str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error: "not_found",
            message,
        }
    }

    /// 409: the role or the sign-in changed while the request was on its way.
    pub const fn access_changed() -> Self {
        Self::conflict("Your access changed just now. Reload and try again.")
    }

    pub const fn conflict(message: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            error: "conflict",
            message,
        }
    }

    /// 409: somebody else was faster.
    pub const fn changed() -> Self {
        Self::conflict("Somebody changed this in the meantime. Reload to see what is there now.")
    }

    /// 409: tabs share one sign-in, and it is no longer the one of this tab.
    pub const fn other_account() -> Self {
        Self {
            status: StatusCode::CONFLICT,
            error: "other_account",
            message: "Another account is signed in on this browser now. Sign in as yourself again to save this.",
        }
    }

    /// 409: the change is fine, but somebody else has to approve it first.
    pub const fn approval_required() -> Self {
        Self {
            status: StatusCode::CONFLICT,
            error: "approval_required",
            message: "This change needs approval before it goes live.",
        }
    }

    pub const fn unprocessable(message: &'static str) -> Self {
        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            error: "validation",
            message,
        }
    }

    pub const fn payload_too_large() -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            error: "payload_too_large",
            message: "request body too large",
        }
    }

    pub const fn unsupported_media_type() -> Self {
        Self {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            error: "unsupported_media_type",
            message: "expected application/json",
        }
    }

    /// 415 with a message that says what *is* accepted.
    pub const fn unsupported_type(message: &'static str) -> Self {
        Self {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            error: "unsupported_media_type",
            message,
        }
    }

    /// The password or passkey was right, but this account signs in through
    /// the identity provider only.
    pub const fn sso_required() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "sso_required",
            message: "This account signs in through the identity provider.",
        }
    }

    pub const fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: "internal",
            message: "internal error",
        }
    }

    pub const fn insufficient_storage(message: &'static str) -> Self {
        Self {
            status: StatusCode::INSUFFICIENT_STORAGE,
            error: "insufficient_storage",
            message,
        }
    }

    pub const fn disk_full() -> Self {
        Self::insufficient_storage("No space is left on the server. Nothing was saved.")
    }
}

impl ApiError {
    /// The status and body of the answer, for a part of a larger one.
    pub(crate) fn body(self) -> (StatusCode, serde_json::Value) {
        let body = serde_json::json!({ "error": self.error, "message": self.message });
        (self.status, body)
    }

    pub(crate) fn message(&self) -> &'static str {
        self.message
    }
}

impl From<gesso_db::DbError> for ApiError {
    fn from(err: gesso_db::DbError) -> Self {
        match err {
            gesso_db::DbError::Sqlx(sqlx::Error::RowNotFound) | gesso_db::DbError::NotFound => {
                Self::not_found()
            }
            gesso_db::DbError::Sqlx(sqlx::Error::Database(ref db)) if db.is_unique_violation() => {
                Self::changed()
            }
            gesso_db::DbError::Busy => {
                tracing::warn!("a request waited too long for the database");
                Self::database_busy()
            }
            gesso_db::DbError::Shut => Self::restoring(),
            gesso_db::DbError::ApprovalRequired => Self::approval_required(),
            gesso_db::DbError::Conflict => Self::changed(),
            gesso_db::DbError::NotPublic => Self {
                status: StatusCode::CONFLICT,
                error: "not_public",
                message: "This is not live, so there is nothing to go back to.",
            },
            gesso_db::DbError::NoEarlier => Self {
                status: StatusCode::CONFLICT,
                error: "no_earlier",
                message: "There is no earlier version to put back online.",
            },
            gesso_db::DbError::SchemaInUse => {
                Self::conflict("The values of this field cannot be converted to that type.")
            }
            gesso_db::DbError::SessionEnded => Self::unauthorized(),
            gesso_db::DbError::SessionWeak => Self::two_factor_required(),
            gesso_db::DbError::SessionChanged => Self::access_changed(),
            gesso_db::DbError::ProtectedField => {
                Self::conflict("cannot delete or rename the title field")
            }
            gesso_db::DbError::Brand(lock) => Self {
                status: StatusCode::CONFLICT,
                error: "head_office",
                message: lock.message(),
            },
            // `Fail` also says which block it is.
            gesso_db::DbError::NeedsDesign(_) => Self {
                status: StatusCode::FORBIDDEN,
                error: "needs_design",
                message: "Only people who may change the design can do this.",
            },
            gesso_db::DbError::Address(_) => Self::conflict("this address is already in use"),
            gesso_db::DbError::Refused { .. } => Self::unprocessable("validation"),
            gesso_db::DbError::Referenced(_) => Self::conflict("other items point at this one"),
            gesso_db::DbError::Loss(_) => Self::conflict("values would be lost"),
            gesso_db::DbError::MoreThanOwn => Self::more_than_own(),
            gesso_db::DbError::Outside => Self::outside(),
            gesso_db::DbError::LastOwner => Self::conflict("cannot remove the last owner"),
            gesso_db::DbError::LastWayIn => Self::conflict(
                "This is the last owner who can sign in without the identity provider. Let another owner do that first.",
            ),
            gesso_db::DbError::ForeignKey => Self::unprocessable("invalid reference"),
            gesso_db::DbError::Validation(_) => Self::unprocessable("validation"),
            ref full if full.is_full() => {
                tracing::error!("the database cannot grow: no space is left");
                Self::disk_full()
            }
            gesso_db::DbError::Sqlx(ref e) => {
                tracing::error!(error = %e, "database error");
                Self::internal()
            }
            gesso_db::DbError::Migrate(ref e) => {
                tracing::error!(error = %e, "migration error");
                Self::internal()
            }
            gesso_db::DbError::Json(ref e) => {
                tracing::error!(error = %e, "json error");
                Self::internal()
            }
            gesso_db::DbError::NotAnObject(column) => {
                tracing::error!(column, "column is not a json object");
                Self::internal()
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut res = Json(ErrorBody {
            error: self.error,
            message: self.message,
        })
        .into_response();
        *res.status_mut() = self.status;
        if matches!(
            self.status,
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
        ) {
            res.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("1"),
            );
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlx_row_not_found_is_404() {
        let err = ApiError::from(gesso_db::DbError::Sqlx(sqlx::Error::RowNotFound));
        assert_eq!(err.status, StatusCode::NOT_FOUND);
        assert_eq!(err.error, "not_found");
    }

    /// What people read when there is nothing more to say about a refusal. The
    /// editor shows these words as they are, in every part of it.
    #[test]
    fn a_refusal_has_one_wording() {
        for (err, status, words) in [
            (ApiError::unauthorized(), 401, "Sign in again to continue."),
            (
                ApiError::not_allowed(),
                403,
                "You don’t have permission to do that.",
            ),
            (
                ApiError::not_found(),
                404,
                "This does not exist, or not any more. Reload to see what is there now.",
            ),
            (
                gesso_db::DbError::Conflict.into(),
                409,
                "Somebody changed this in the meantime. Reload to see what is there now.",
            ),
            (
                ApiError::rate_limited(),
                429,
                "Too many attempts. Wait a moment and try again.",
            ),
            (
                gesso_db::DbError::Busy.into(),
                503,
                "The server is busy. Nothing was changed. Try again in a moment.",
            ),
        ] {
            assert_eq!((err.status.as_u16(), err.message), (status, words));
        }
        // Two texts of the editor say one of them without having asked.
        let words = include_str!("../../../../editor/src/words/en/auth.json");
        assert!(words.contains(ApiError::rate_limited().message));
        assert!(words.contains(ApiError::unauthorized().message));
    }

    #[test]
    fn other_db_errors_are_500() {
        let err = ApiError::from(gesso_db::DbError::Sqlx(sqlx::Error::PoolClosed));
        assert_eq!(err.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err.error, "internal");
    }

    #[tokio::test]
    async fn a_database_that_cannot_grow_is_507() {
        let tmp = tempfile::tempdir().unwrap();
        let file = gesso_db::open::Database::File(tmp.path().join("gesso.db"));
        let pool = gesso_db::open::open(&file, true).await.unwrap();
        gesso_db::open::limit(&pool, 64 * 1024).await.unwrap();
        let full = sqlx::query("CREATE TABLE t AS SELECT zeroblob(1000000) AS b")
            .execute(&pool)
            .await
            .unwrap_err();
        let err = ApiError::from(gesso_db::DbError::from(full));
        assert_eq!(err.status, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err.error, "insufficient_storage");
    }
}
