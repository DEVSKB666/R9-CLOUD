use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub &'static str, pub String);
pub type ApiResult<T> = Result<T, ApiError>;
impl ApiError {
    pub fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, "INVALID_REQUEST", message.into())
    }
    pub fn forbidden() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "This account cannot perform that action".into(),
        )
    }
    pub fn unauthenticated() -> Self {
        Self(
            StatusCode::UNAUTHORIZED,
            "UNAUTHENTICATED",
            "Sign in to continue".into(),
        )
    }
    pub fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "NOT_FOUND", "Item not found".into())
    }
    pub fn config(service: &str) -> Self {
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            "CONFIG_REQUIRED",
            format!("{service} is not configured on the server"),
        )
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, "CONFLICT", message.into())
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(serde_json::json!({"code":self.1,"error":self.2})),
        )
            .into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(error=%error,"database operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            "The operation could not be completed. Please retry.".into(),
        )
    }
}
impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        if error.is::<crate::sources::DriveReauthRequired>() {
            return Self(StatusCode::FAILED_DEPENDENCY, "DRIVE_REAUTH_REQUIRED", crate::sources::DriveReauthRequired.to_string());
        }
        if let Some(issue) = error.downcast_ref::<crate::source_delivery::SourceIssue>() {
            let code = match issue {
                crate::source_delivery::SourceIssue::Missing => "SOURCE_MISSING",
                crate::source_delivery::SourceIssue::ArchiveNeedsIndex => "ARCHIVE_NEEDS_INDEX",
            };
            return Self(StatusCode::CONFLICT, code, issue.to_string());
        }
        if error.is::<crate::source_delivery::PreviewPending>() {
            return Self(StatusCode::SERVICE_UNAVAILABLE, "PREVIEW_PENDING", error.to_string());
        }
        tracing::error!(error=%error,"server operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            "The operation could not be completed".into(),
        )
    }
}

impl From<crate::source_delivery::SourceIssue> for ApiError {
    fn from(issue: crate::source_delivery::SourceIssue) -> Self {
        Self::from(anyhow::Error::from(issue))
    }
}
