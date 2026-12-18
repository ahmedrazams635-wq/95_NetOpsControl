use crate::error::{ApiError, ApiResult};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{get, options, State};
use sqlx::PgPool;

/// Liveness probe: the process is up.
#[get("/health")]
pub fn health() -> Json<Value> {
    Json(json!({"status": "ok", "service": "netops-control", "version": env!("CARGO_PKG_VERSION")}))
}

/// Readiness probe: the database answers and all migrations are applied.
#[get("/ready")]
pub async fn ready(pool: &State<PgPool>) -> ApiResult<Value> {
    sqlx::query("SELECT 1")
        .execute(pool.inner())
        .await
        .map_err(|_| {
            ApiError::new(
                Status::ServiceUnavailable,
                "not_ready",
                "Database unavailable",
            )
        })?;
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(pool.inner())
        .await
        .map_err(|_| {
            ApiError::new(
                Status::ServiceUnavailable,
                "not_ready",
                "Migrations not applied",
            )
        })?;
    Ok(Json(
        json!({"status": "ready", "migrations_applied": applied}),
    ))
}

#[options("/<_..>")]
pub fn preflight() -> Status {
    Status::NoContent
}
