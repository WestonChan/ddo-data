use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use std::time::Duration;
use utoipa::ToSchema;

#[derive(Debug)]
pub enum ApiError {
    NotFound,
    BadRequest(String),
    QueryTimedOut(Duration),
    ServerBusy(Duration),
    Internal(anyhow::Error),
}

#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    #[schema(schema_with = error_field)]
    pub error: String,
}

fn error_field() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::Type::String)
        .description(Some("Reason the request could not be served."))
        .into()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let retry_after_seconds = match &self {
            ApiError::ServerBusy(longest_wait) => Some(longest_wait.as_secs().max(1)),
            _ => None,
        };
        let (status, message) = match self {
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::QueryTimedOut(time_limit) => (
                StatusCode::SERVICE_UNAVAILABLE,
                format!("the query ran past its {time_limit:?} limit and was stopped; ask for less in one request"),
            ),
            ApiError::ServerBusy(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "the server is busy with other requests; retry after a short wait".to_string(),
            ),
            ApiError::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
            }
        };
        let retry_after = retry_after_seconds.map(|seconds| [(header::RETRY_AFTER, seconds.to_string())]);
        (status, retry_after, Json(ErrorBody { error: message })).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => ApiError::NotFound,
            other => ApiError::Internal(other.into()),
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}
