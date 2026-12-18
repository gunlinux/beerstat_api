use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug)]
pub enum AppError {
    NotFound(&'static str),
    Domain(&'static str),
    Validation(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::NotFound(detail) => (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "not_found", "detail": detail })),
            )
                .into_response(),
            AppError::Domain(detail) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "domain_error", "detail": detail })),
            )
                .into_response(),
            AppError::Validation(detail) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "detail": detail })),
            )
                .into_response(),
        }
    }
}
