use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

#[derive(Debug)]
pub(crate) enum ApiError {
    Invalid(&'static str),
    Unauthorized,
    Forbidden,
    NotFound,
    Archived,
    RequiresArchive,
    TooManyAttempts,
    AccountCoolingDown,
    LoginBusy,
    Internal,
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "Invalid credentials or session"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "Permission denied"),
            Self::NotFound => (StatusCode::NOT_FOUND, "Record not found"),
            Self::Archived => (StatusCode::CONFLICT, "Archived groups are read-only"),
            Self::RequiresArchive => (StatusCode::CONFLICT, "Archive the group before deleting it"),
            Self::TooManyAttempts => (StatusCode::TOO_MANY_REQUESTS, "Try again in a few minutes"),
            Self::AccountCoolingDown => (
                StatusCode::TOO_MANY_REQUESTS,
                "Try signing in again in a few seconds",
            ),
            Self::LoginBusy => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Try signing in again shortly",
            ),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Request failed"),
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        if let Some(database) = error.as_database_error() {
            match database.code().as_deref() {
                Some("23503") => {
                    return Self::Invalid(
                        "Select a supported currency and participants from this group",
                    );
                }
                Some("22003") => return Self::Invalid("Amount is outside the supported range"),
                _ => {}
            }
        }
        tracing::error!(%error, "database operation failed");
        Self::Internal
    }
}
