//! Request logging, CORS and the JSON catcher.
use crate::error::{ApiError, ErrorSlot};
use rocket::fairing::{Fairing, Info, Kind};
use rocket::http::{Header, Method, Status};
use rocket::serde::json::{Json, Value};
use rocket::{catch, Data, Request, Response};
use std::time::Instant;

pub struct RequestLogger;

struct StartTime(Instant);

#[rocket::async_trait]
impl Fairing for RequestLogger {
    fn info(&self) -> Info {
        Info {
            name: "Structured request logging",
            kind: Kind::Request | Kind::Response,
        }
    }
    async fn on_request(&self, req: &mut Request<'_>, _: &mut Data<'_>) {
        req.local_cache(|| StartTime(Instant::now()));
    }
    async fn on_response<'r>(&self, req: &'r Request<'_>, res: &mut Response<'r>) {
        let ms = req
            .local_cache(|| StartTime(Instant::now()))
            .0
            .elapsed()
            .as_millis() as u64;
        tracing::info!(method = %req.method(), path = %req.uri().path(), status = res.status().code, latency_ms = ms, "request");
    }
}

pub struct Cors {
    pub allowed_origin: String,
}

#[rocket::async_trait]
impl Fairing for Cors {
    fn info(&self) -> Info {
        Info {
            name: "CORS",
            kind: Kind::Response,
        }
    }
    async fn on_response<'r>(&self, req: &'r Request<'_>, res: &mut Response<'r>) {
        res.set_header(Header::new(
            "Access-Control-Allow-Origin",
            self.allowed_origin.clone(),
        ));
        res.set_header(Header::new(
            "Access-Control-Allow-Headers",
            "Authorization, Content-Type, X-Organization-Id",
        ));
        res.set_header(Header::new(
            "Access-Control-Allow-Methods",
            "GET, POST, PUT, PATCH, DELETE, OPTIONS",
        ));
        res.set_header(Header::new("Vary", "Origin"));
        if req.method() == Method::Options {
            res.set_status(Status::NoContent);
        }
    }
}

#[catch(default)]
pub fn default_catcher(status: Status, req: &Request<'_>) -> (Status, Json<Value>) {
    // Guard failures stash their precise error in the request-local cache.
    let slot = req.local_cache(ErrorSlot::default);
    if let Some(e) = &slot.0 {
        return (e.status, Json(e.body()));
    }
    let err = match status.code {
        400 => ApiError::bad_request("Malformed request"),
        401 => ApiError::unauthorized("Authentication required"),
        403 => ApiError::forbidden("Forbidden"),
        404 => ApiError::new(Status::NotFound, "not_found", "Resource not found"),
        405 => ApiError::new(
            Status::MethodNotAllowed,
            "method_not_allowed",
            "Method not allowed",
        ),
        413 => ApiError::new(
            Status::PayloadTooLarge,
            "payload_too_large",
            "Request body too large",
        ),
        422 => ApiError::new(
            Status::UnprocessableEntity,
            "validation_failed",
            "Request could not be parsed: check path, query parameters and JSON body",
        ),
        _ => ApiError::new(status, "error", status.reason_lossy()),
    };
    (status, Json(err.body()))
}
