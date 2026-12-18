//! Maintenance windows with database-enforced conflict detection.
use super::inventory::ensure_devices;
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Duration, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{get, post, State};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

#[derive(Serialize, sqlx::FromRow)]
pub struct Window {
    id: Uuid,
    title: String,
    description: String,
    change_request_id: Option<Uuid>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    status: String,
    created_by: Uuid,
    created_at: DateTime<Utc>,
}
const W_COLS: &str =
    "id,title,description,change_request_id,starts_at,ends_at,status,created_by,created_at";

#[derive(Serialize)]
pub struct WindowOut {
    #[serde(flatten)]
    window: Window,
    devices: Vec<DevRef>,
}
#[derive(Serialize, sqlx::FromRow)]
struct DevRef {
    id: Uuid,
    name: String,
}

async fn load(conn: &mut PgConnection, org: Uuid, id: Uuid) -> Result<WindowOut, ApiError> {
    let window: Window = sqlx::query_as(&format!(
        "SELECT {W_COLS} FROM maintenance_windows WHERE id=$1 AND org_id=$2"
    ))
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| ApiError::not_found("Maintenance window"))?;
    // Devices remain listed after the slots are released, so derive them from the change/window history table when empty.
    let devices = sqlx::query_as("SELECT d.id,d.name FROM maintenance_window_devices s JOIN devices d ON d.id=s.device_id WHERE s.window_id=$1 ORDER BY d.name").bind(id).fetch_all(conn).await?;
    Ok(WindowOut { window, devices })
}

#[derive(Serialize, sqlx::FromRow)]
struct Conflict {
    window_id: Uuid,
    window_title: String,
    window_status: String,
    device_id: Uuid,
    device_name: String,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

async fn find_conflicts(
    conn: &mut PgConnection,
    org: Uuid,
    devices: &[Uuid],
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    ignore: Option<Uuid>,
) -> Result<Vec<Conflict>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT w.id AS window_id,w.title AS window_title,w.status AS window_status,d.id AS device_id,d.name AS device_name,w.starts_at,w.ends_at
         FROM maintenance_window_devices s JOIN maintenance_windows w ON w.id=s.window_id JOIN devices d ON d.id=s.device_id
         WHERE w.org_id=$1 AND s.device_id = ANY($2) AND s.period && tstzrange($3,$4,'[)') AND ($5::uuid IS NULL OR w.id<>$5) ORDER BY w.starts_at")
        .bind(org).bind(devices).bind(start).bind(end).bind(ignore).fetch_all(conn).await?)
}

#[derive(Deserialize)]
pub struct CheckReq {
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    device_ids: Vec<Uuid>,
}

fn validate_period(start: DateTime<Utc>, end: DateTime<Utc>, v: &mut Validator) {
    if end <= start {
        v.err("ends_at", "must be after starts_at");
    } else if end - start > Duration::days(7) {
        v.err("ends_at", "a window may not exceed 7 days");
    }
}

/// Dry-run conflict detection used by the scheduling UI.
#[post("/maintenance-windows/check", data = "<body>")]
pub async fn check_conflicts(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<CheckReq>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let mut v = Validator::new();
    validate_period(body.starts_at, body.ends_at, &mut v);
    if body.device_ids.is_empty() {
        v.err("device_ids", "at least one device is required");
    }
    v.finish()?;
    let mut conn = pool.acquire().await?;
    let devs = ensure_devices(&mut conn, org, &body.device_ids).await?;
    let conflicts =
        find_conflicts(&mut conn, org, &devs, body.starts_at, body.ends_at, None).await?;
    Ok(Json(
        json!({"has_conflicts": !conflicts.is_empty(), "conflicts": conflicts}),
    ))
}

#[derive(Deserialize)]
pub struct WindowReq {
    title: String,
    description: Option<String>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    device_ids: Vec<Uuid>,
    change_request_id: Option<Uuid>,
}

#[post("/maintenance-windows", data = "<body>")]
pub async fn create_window(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<WindowReq>,
) -> Created<WindowOut> {
    user.require(Perm::ManageMaintenance)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("title", &body.title, 3, 200);
    v.opt_text("description", &body.description, 5000);
    validate_period(body.starts_at, body.ends_at, &mut v);
    if body.ends_at <= Utc::now() {
        v.err("ends_at", "window must end in the future");
    }
    if body.device_ids.is_empty() {
        v.err("device_ids", "at least one device is required");
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    let devs = ensure_devices(&mut tx, org, &body.device_ids).await?;
    let inactive: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM devices WHERE id = ANY($1) AND status='decommissioned'",
    )
    .bind(&devs)
    .fetch_all(&mut *tx)
    .await?;
    if !inactive.is_empty() {
        return Err(ApiError::field(
            "device_ids",
            &format!(
                "decommissioned devices cannot be scheduled: {}",
                inactive.join(", ")
            ),
        ));
    }
    if let Some(cr) = body.change_request_id {
        let st: Option<(String,)> =
            sqlx::query_as("SELECT status FROM change_requests WHERE id=$1 AND org_id=$2")
                .bind(cr)
                .bind(org)
                .fetch_optional(&mut *tx)
                .await?;
        let st = st
            .ok_or_else(|| {
                ApiError::field(
                    "change_request_id",
                    "change request does not exist in this organization",
                )
            })?
            .0;
        if st != "approved" {
            return Err(ApiError::invalid_state(format!("Maintenance can only be scheduled for approved change requests (current status: {st})")));
        }
    }
    let conflicts = find_conflicts(&mut tx, org, &devs, body.starts_at, body.ends_at, None).await?;
    if !conflicts.is_empty() {
        return Err(ApiError::conflict(
            "schedule_conflict",
            format!(
                "{} device booking(s) overlap with existing maintenance windows",
                conflicts.len()
            ),
        )
        .with_details(json!({"conflicts": conflicts})));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO maintenance_windows (id,org_id,title,description,change_request_id,starts_at,ends_at,created_by) VALUES ($1,$2,$3,COALESCE($4,''),$5,$6,$7,$8)")
        .bind(id).bind(org).bind(body.title.trim()).bind(&body.description).bind(body.change_request_id).bind(body.starts_at).bind(body.ends_at).bind(user.id).execute(&mut *tx).await?;
    for d in &devs {
        // The GiST exclusion constraint is the concurrency-safe backstop for the pre-check above.
        sqlx::query("INSERT INTO maintenance_window_devices (window_id,device_id,period) VALUES ($1,$2,tstzrange($3,$4,'[)'))").bind(id).bind(d).bind(body.starts_at).bind(body.ends_at).execute(&mut *tx).await?;
    }
    audit(&mut tx, &user, Some(org), "maintenance.scheduled", "maintenance_window", id, json!({"title": body.title, "devices": devs.len(), "starts_at": body.starts_at, "ends_at": body.ends_at})).await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok((Status::Created, Json(out)))
}

#[allow(clippy::too_many_arguments)]
#[get("/maintenance-windows?<page>&<per_page>&<status>&<device_id>&<from>&<to>")]
pub async fn list_windows(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    device_id: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
) -> ApiResult<Page<Window>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let from = parse_ts("from", &from)?;
    let to = parse_ts("to", &to)?;
    let w = "WHERE w.org_id=$1 AND ($2::text IS NULL OR w.status=$2) AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM maintenance_window_devices s WHERE s.window_id=w.id AND s.device_id=$3)) AND ($4::timestamptz IS NULL OR w.ends_at>=$4) AND ($5::timestamptz IS NULL OR w.starts_at<=$5)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM maintenance_windows w {w}"))
        .bind(org)
        .bind(&status)
        .bind(device_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT {} FROM maintenance_windows w {w} ORDER BY w.starts_at LIMIT $6 OFFSET $7",
        W_COLS
            .split(',')
            .map(|c| format!("w.{c}"))
            .collect::<Vec<_>>()
            .join(",")
    ))
    .bind(org)
    .bind(&status)
    .bind(device_id)
    .bind(from)
    .bind(to)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/maintenance-windows/<id>")]
pub async fn get_window(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<WindowOut> {
    let org = user.org_id()?;
    Ok(Json(load(&mut *pool.acquire().await?, org, id).await?))
}

async fn transition(
    pool: &PgPool,
    user: &AuthUser,
    id: Uuid,
    from: &[&str],
    to: &str,
    action: &str,
) -> Result<WindowOut, ApiError> {
    user.require(Perm::ManageMaintenance)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let st: String = sqlx::query_scalar(
        "SELECT status FROM maintenance_windows WHERE id=$1 AND org_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Maintenance window"))?;
    if !from.contains(&st.as_str()) {
        return Err(ApiError::invalid_state(format!(
            "Cannot {action} a window that is {st}"
        )));
    }
    match to {
        "in_progress" => {
            sqlx::query("UPDATE devices SET status='maintenance',updated_at=now() WHERE status='active' AND id IN (SELECT device_id FROM maintenance_window_devices WHERE window_id=$1)").bind(id).execute(&mut *tx).await?;
        }
        _ => {
            // completed / cancelled: return devices to service and release the booked slots
            sqlx::query("UPDATE devices SET status='active',updated_at=now() WHERE status='maintenance' AND id IN (SELECT device_id FROM maintenance_window_devices WHERE window_id=$1)").bind(id).execute(&mut *tx).await?;
        }
    }
    let released = if to != "in_progress" {
        sqlx::query("DELETE FROM maintenance_window_devices WHERE window_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
    } else {
        0
    };
    sqlx::query("UPDATE maintenance_windows SET status=$2 WHERE id=$1")
        .bind(id)
        .bind(to)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        user,
        Some(org),
        &format!("maintenance.{to}"),
        "maintenance_window",
        id,
        json!({"released_slots": released}),
    )
    .await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(out)
}

#[post("/maintenance-windows/<id>/start")]
pub async fn start_window(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<WindowOut> {
    Ok(Json(
        transition(pool, &user, id, &["scheduled"], "in_progress", "start").await?,
    ))
}
#[post("/maintenance-windows/<id>/complete")]
pub async fn complete_window(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
) -> ApiResult<WindowOut> {
    Ok(Json(
        transition(pool, &user, id, &["in_progress"], "completed", "complete").await?,
    ))
}
#[post("/maintenance-windows/<id>/cancel")]
pub async fn cancel_window(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<WindowOut> {
    Ok(Json(
        transition(
            pool,
            &user,
            id,
            &["scheduled", "in_progress"],
            "cancelled",
            "cancel",
        )
        .await?,
    ))
}
