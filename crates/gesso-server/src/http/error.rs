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
#[derive(Debug, Clone, Copy)]
pub struct ApiError {
    status: StatusCode,
    error: &'static str,
    message: &'static str,
}

impl ApiError {
    pub const fn forbidden(message: &'static str) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "forbidden",
            message,
        }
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
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: "unauthorized",
            message: "sign in required",
        }
    }

    /// Signed in, but the role needs a second step that is not set up yet.
    pub const fn two_factor_required() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            error: "two_factor_required",
            message: "set up two-step sign-in to continue",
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
        Self::too_many("too many requests")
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
        Self {
            status: StatusCode::NOT_FOUND,
            error: "not_found",
            message: "not found",
        }
    }

    pub const fn conflict(message: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            error: "conflict",
            message,
        }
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
                Self::conflict("conflict")
            }
            gesso_db::DbError::Busy => {
                tracing::warn!("a request waited too long for the database");
                Self::database_busy()
            }
            gesso_db::DbError::ApprovalRequired => Self::approval_required(),
            gesso_db::DbError::Conflict => Self::conflict("conflict"),
            gesso_db::DbError::SchemaInUse => {
                Self::conflict("The values of this field cannot be converted to that type.")
            }
            gesso_db::DbError::ProtectedField => {
                Self::conflict("cannot delete or rename the title field")
            }
            gesso_db::DbError::Address(_) => Self::conflict("this address is already in use"),
            gesso_db::DbError::Refused { .. } => Self::unprocessable("validation"),
            gesso_db::DbError::Referenced(_) => Self::conflict("other items point at this one"),
            gesso_db::DbError::Loss(_) => Self::conflict("values would be lost"),
            gesso_db::DbError::LastOwner => Self::conflict("cannot remove the last owner"),
            gesso_db::DbError::ForeignKey => Self::unprocessable("invalid reference"),
            gesso_db::DbError::Validation(_) => Self::unprocessable("validation"),
            ref full if full.is_full() => {
                tracing::error!("the database cannot grow: no space is left");
                Self::insufficient_storage("No space is left on the server. Nothing was saved.")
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
