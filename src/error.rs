//! Consistent JSON API errors: `{"error": {"code": "...", "message": "...", "details": ...}}`.
use rocket::http::{ContentType, Status};
use rocket::response::{self, Responder};
use rocket::serde::json::{json, Json, Value};
use rocket::Request;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: Status,
    pub code: &'static str,
    pub message: String,
    pub details: Option<Value>,
}

pub type ApiResult<T> = Result<Json<T>, ApiError>;
pub type Created<T> = Result<(Status, Json<T>), ApiError>;

impl ApiError {
    pub fn new(status: Status, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: None,
        }
    }
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(Status::BadRequest, "bad_request", msg)
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(Status::Unauthorized, "unauthorized", msg)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(Status::Forbidden, "forbidden", msg)
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(Status::NotFound, "not_found", format!("{what} not found"))
    }
    pub fn conflict(code: &'static str, msg: impl Into<String>) -> Self {
        Self::new(Status::Conflict, code, msg)
    }
    pub fn invalid_state(msg: impl Into<String>) -> Self {
        Self::new(Status::Conflict, "invalid_state", msg)
    }
    pub fn validation(errors: Vec<(String, String)>) -> Self {
        let details: Vec<Value> = errors
            .iter()
            .map(|(f, m)| json!({"field": f, "message": m}))
            .collect();
        Self::new(
            Status::UnprocessableEntity,
            "validation_failed",
            "Request validation failed",
        )
        .with_details(json!(details))
    }
    pub fn field(field: &str, msg: &str) -> Self {
        Self::validation(vec![(field.into(), msg.into())])
    }
    pub fn internal() -> Self {
        Self::new(
            Status::InternalServerError,
            "internal_error",
            "An internal error occurred",
        )
    }

    pub fn body(&self) -> Value {
        json!({"error": {"code": self.code, "message": self.message, "details": self.details}})
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::RowNotFound = e {
            return ApiError::not_found("Resource");
        }
        if let Some(db) = e.as_database_error() {
            let constraint = db.constraint().unwrap_or("").to_string();
            let det = json!({"constraint": constraint});
            match db.code().as_deref() {
                Some("23505") => {
                    return ApiError::conflict(
                        "duplicate",
                        "A record with the same unique value already exists",
                    )
                    .with_details(det)
                }
                Some("23503") => {
                    return ApiError::conflict(
                        "reference_conflict",
                        "The operation conflicts with related records",
                    )
                    .with_details(det)
                }
                Some("23514") => {
                    return ApiError::new(
                        Status::UnprocessableEntity,
                        "constraint_violation",
                        "Value violates a data constraint",
                    )
                    .with_details(det)
                }
                Some("23P01") => {
                    return ApiError::conflict(
                        "schedule_conflict",
                        "The device is already booked for an overlapping maintenance window",
                    )
                    .with_details(det)
                }
                Some("23502") => {
                    return ApiError::new(
                        Status::UnprocessableEntity,
                        "constraint_violation",
                        "A required value is missing",
                    )
                    .with_details(det)
                }
                _ => {}
            }
        }
        tracing::error!(error = %e, "database error");
        ApiError::internal()
    }
}

impl<'r> Responder<'r, 'static> for ApiError {
    fn respond_to(self, req: &'r Request<'_>) -> response::Result<'static> {
        let status = self.status;
        let body = Json(self.body());
        let mut resp = body.respond_to(req)?;
        resp.set_status(status);
        resp.set_header(ContentType::JSON);
        Ok(resp)
    }
}

/// Request-local slot so guard failures keep their message when Rocket routes to a catcher.
#[derive(Default)]
pub struct ErrorSlot(pub Option<ApiError>);
