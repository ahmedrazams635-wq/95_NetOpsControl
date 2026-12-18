//! Change requests, approval workflow and deployment tracking.
use super::inventory::ensure_devices;
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json};
use rocket::{get, patch, post, State};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

#[derive(Serialize, sqlx::FromRow)]
pub struct ChangeRow {
    id: Uuid,
    title: String,
    description: String,
    change_type: String,
    risk_level: String,
    status: String,
    requester_id: Uuid,
    requester_name: String,
    decided_by: Option<Uuid>,
    decision_comment: Option<String>,
    decided_at: Option<DateTime<Utc>>,
    rollback_plan: Option<String>,
    version: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}
const CR_SELECT: &str = "SELECT c.id,c.title,c.description,c.change_type,c.risk_level,c.status,c.requester_id,u.full_name AS requester_name,c.decided_by,c.decision_comment,c.decided_at,c.rollback_plan,c.version,c.created_at,c.updated_at FROM change_requests c JOIN users u ON u.id=c.requester_id";

#[derive(Serialize)]
pub struct ChangeOut {
    #[serde(flatten)]
    change: ChangeRow,
    devices: Vec<DeviceRef>,
}
#[derive(Serialize, sqlx::FromRow)]
struct DeviceRef {
    id: Uuid,
    name: String,
    device_type: String,
}

async fn load_change(conn: &mut PgConnection, org: Uuid, id: Uuid) -> Result<ChangeOut, ApiError> {
    let change: ChangeRow = sqlx::query_as(&format!("{CR_SELECT} WHERE c.id=$1 AND c.org_id=$2"))
        .bind(id)
        .bind(org)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found("Change request"))?;
    let devices = sqlx::query_as("SELECT d.id,d.name,d.device_type FROM change_request_devices x JOIN devices d ON d.id=x.device_id WHERE x.change_request_id=$1 ORDER BY d.name").bind(id).fetch_all(conn).await?;
    Ok(ChangeOut { change, devices })
}

const CHANGE_TYPES: [&str; 3] = ["standard", "normal", "emergency"];
const RISKS: [&str; 3] = ["low", "medium", "high"];

#[derive(Deserialize)]
pub struct ChangeReq {
    title: Option<String>,
    description: Option<String>,
    change_type: Option<String>,
    risk_level: Option<String>,
    rollback_plan: Option<String>,
    device_ids: Option<Vec<Uuid>>,
}

fn validate_change(b: &ChangeReq, creating: bool) -> Result<(), ApiError> {
    let mut v = Validator::new();
    match (&b.title, creating) {
        (Some(t), _) => v.text("title", t, 3, 200),
        (None, true) => v.err("title", "is required"),
        _ => {}
    }
    if let Some(t) = &b.change_type {
        v.one_of("change_type", t, &CHANGE_TYPES);
    }
    if let Some(r) = &b.risk_level {
        v.one_of("risk_level", r, &RISKS);
    }
    v.opt_text("description", &b.description, 10_000);
    v.opt_text("rollback_plan", &b.rollback_plan, 10_000);
    if matches!(&b.device_ids, Some(d) if d.len() > 200) {
        v.err("device_ids", "at most 200 devices per change");
    }
    v.finish()
}

#[post("/change-requests", data = "<body>")]
pub async fn create_change(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<ChangeReq>,
) -> Created<ChangeOut> {
    user.require(Perm::CreateChange)?;
    let org = user.org_id()?;
    validate_change(&body, true)?;
    let mut tx = pool.begin().await?;
    let devs = ensure_devices(&mut tx, org, body.device_ids.as_deref().unwrap_or(&[])).await?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO change_requests (id,org_id,title,description,change_type,risk_level,requester_id,rollback_plan) VALUES ($1,$2,$3,COALESCE($4,''),COALESCE($5,'normal'),COALESCE($6,'medium'),$7,$8)")
        .bind(id).bind(org).bind(body.title.as_deref().map(str::trim)).bind(&body.description).bind(&body.change_type).bind(&body.risk_level).bind(user.id).bind(&body.rollback_plan).execute(&mut *tx).await?;
    for d in &devs {
        sqlx::query(
            "INSERT INTO change_request_devices (change_request_id,device_id) VALUES ($1,$2)",
        )
        .bind(id)
        .bind(d)
        .execute(&mut *tx)
        .await?;
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "change.created",
        "change_request",
        id,
        json!({"title": body.title, "devices": devs.len()}),
    )
    .await?;
    let out = load_change(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok((Status::Created, Json(out)))
}

#[allow(clippy::too_many_arguments)]
#[get("/change-requests?<page>&<per_page>&<status>&<risk_level>&<requester_id>&<device_id>&<q>")]
pub async fn list_changes(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    risk_level: Option<String>,
    requester_id: Option<Uuid>,
    device_id: Option<Uuid>,
    q: Option<String>,
) -> ApiResult<Page<ChangeRow>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let w = "WHERE c.org_id=$1 AND ($2::text IS NULL OR c.status=$2) AND ($3::text IS NULL OR c.risk_level=$3) AND ($4::uuid IS NULL OR c.requester_id=$4) AND ($5::uuid IS NULL OR EXISTS (SELECT 1 FROM change_request_devices x WHERE x.change_request_id=c.id AND x.device_id=$5)) AND ($6::text IS NULL OR c.title ILIKE $6)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM change_requests c {w}"))
        .bind(org)
        .bind(&status)
        .bind(&risk_level)
        .bind(requester_id)
        .bind(device_id)
        .bind(&like)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{CR_SELECT} {w} ORDER BY c.created_at DESC LIMIT $7 OFFSET $8"
    ))
    .bind(org)
    .bind(&status)
    .bind(&risk_level)
    .bind(requester_id)
    .bind(device_id)
    .bind(&like)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/change-requests/<id>")]
pub async fn get_change(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<ChangeOut> {
    let org = user.org_id()?;
    Ok(Json(
        load_change(&mut *pool.acquire().await?, org, id).await?,
    ))
}

#[patch("/change-requests/<id>", data = "<body>")]
pub async fn update_change(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<ChangeReq>,
) -> ApiResult<ChangeOut> {
    user.require(Perm::CreateChange)?;
    let org = user.org_id()?;
    validate_change(&body, false)?;
    let mut tx = pool.begin().await?;
    let (status, requester): (String, Uuid) = sqlx::query_as(
        "SELECT status, requester_id FROM change_requests WHERE id=$1 AND org_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Change request"))?;
    if requester != user.id && !matches!(user.role, Role::OrgAdmin | Role::PlatformAdmin) {
        return Err(ApiError::forbidden(
            "Only the requester can edit this change request",
        ));
    }
    if status != "draft" {
        return Err(ApiError::invalid_state(format!(
            "Only draft change requests can be edited (current status: {status})"
        )));
    }
    sqlx::query("UPDATE change_requests SET title=COALESCE($3,title),description=COALESCE($4,description),change_type=COALESCE($5,change_type),risk_level=COALESCE($6,risk_level),rollback_plan=COALESCE($7,rollback_plan),version=version+1,updated_at=now() WHERE id=$1 AND org_id=$2")
        .bind(id).bind(org).bind(body.title.as_deref().map(str::trim)).bind(&body.description).bind(&body.change_type).bind(&body.risk_level).bind(&body.rollback_plan).execute(&mut *tx).await?;
    if let Some(ids) = &body.device_ids {
        let devs = ensure_devices(&mut tx, org, ids).await?;
        sqlx::query("DELETE FROM change_request_devices WHERE change_request_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for d in &devs {
            sqlx::query(
                "INSERT INTO change_request_devices (change_request_id,device_id) VALUES ($1,$2)",
            )
            .bind(id)
            .bind(d)
            .execute(&mut *tx)
            .await?;
        }
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "change.updated",
        "change_request",
        id,
        json!({"title": body.title, "risk_level": body.risk_level}),
    )
    .await?;
    let out = load_change(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(Json(out))
}

#[post("/change-requests/<id>/submit")]
pub async fn submit_change(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<ChangeOut> {
    user.require(Perm::CreateChange)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let cur = load_change(&mut tx, org, id).await?;
    if cur.change.requester_id != user.id
        && !matches!(user.role, Role::OrgAdmin | Role::PlatformAdmin)
    {
        return Err(ApiError::forbidden(
            "Only the requester can submit this change request",
        ));
    }
    let mut v = Validator::new();
    if cur.devices.is_empty() {
        v.err(
            "device_ids",
            "at least one affected device is required before submitting",
        );
    }
    if cur.change.risk_level == "high"
        && cur
            .change
            .rollback_plan
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        v.err("rollback_plan", "is required for high-risk changes");
    }
    v.finish()?;
    // The status guard makes the transition atomic: a concurrent submit/cancel loses with 409.
    let n = sqlx::query("UPDATE change_requests SET status='pending_approval',version=version+1,updated_at=now() WHERE id=$1 AND org_id=$2 AND status='draft'").bind(id).bind(org).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::invalid_state(format!(
            "Only draft change requests can be submitted (current status: {})",
            cur.change.status
        )));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "change.submitted",
        "change_request",
        id,
        json!({}),
    )
    .await?;
    let out = load_change(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct DecisionReq {
    comment: Option<String>,
}

async fn decide(
    pool: &PgPool,
    user: &AuthUser,
    id: Uuid,
    approve: bool,
    comment: Option<String>,
) -> Result<ChangeOut, ApiError> {
    user.require(Perm::ApproveChange)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.opt_text("comment", &comment, 2000);
    if !approve && comment.as_deref().map(str::trim).unwrap_or("").is_empty() {
        v.err("comment", "a reason is required when rejecting");
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    let (requester,): (Uuid,) =
        sqlx::query_as("SELECT requester_id FROM change_requests WHERE id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::not_found("Change request"))?;
    if requester == user.id {
        return Err(ApiError::new(
            Status::Forbidden,
            "self_approval_forbidden",
            "You cannot approve or reject your own change request",
        ));
    }
    let new_status = if approve { "approved" } else { "rejected" };
    // Compare-and-set on status: of two conflicting concurrent decisions exactly one succeeds.
    let n = sqlx::query("UPDATE change_requests SET status=$3,decided_by=$4,decided_at=now(),decision_comment=$5,version=version+1,updated_at=now() WHERE id=$1 AND org_id=$2 AND status='pending_approval'")
        .bind(id).bind(org).bind(new_status).bind(user.id).bind(comment.as_deref().map(str::trim)).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        let st: String = sqlx::query_scalar("SELECT status FROM change_requests WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        return Err(ApiError::invalid_state(format!(
            "Change request is not awaiting approval (current status: {st})"
        )));
    }
    audit(
        &mut tx,
        user,
        Some(org),
        if approve {
            "change.approved"
        } else {
            "change.rejected"
        },
        "change_request",
        id,
        json!({"comment": comment}),
    )
    .await?;
    let out = load_change(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(out)
}

#[post("/change-requests/<id>/approve", data = "<body>")]
pub async fn approve_change(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<DecisionReq>,
) -> ApiResult<ChangeOut> {
    Ok(Json(
        decide(pool, &user, id, true, body.into_inner().comment).await?,
    ))
}

#[post("/change-requests/<id>/reject", data = "<body>")]
pub async fn reject_change(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<DecisionReq>,
) -> ApiResult<ChangeOut> {
    Ok(Json(
        decide(pool, &user, id, false, body.into_inner().comment).await?,
    ))
}

#[post("/change-requests/<id>/cancel")]
pub async fn cancel_change(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<ChangeOut> {
    user.require(Perm::CreateChange)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let cur = load_change(&mut tx, org, id).await?;
    if cur.change.requester_id != user.id && !user.role.can(Perm::ApproveChange) {
        return Err(ApiError::forbidden(
            "Only the requester or an approver can cancel this change request",
        ));
    }
    let n = sqlx::query("UPDATE change_requests SET status='cancelled',version=version+1,updated_at=now() WHERE id=$1 AND org_id=$2 AND status IN ('draft','pending_approval','approved')").bind(id).bind(org).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::invalid_state(format!(
            "A change request in status '{}' cannot be cancelled",
            cur.change.status
        )));
    }
    // Release any maintenance slots held for this change.
    let freed = sqlx::query("DELETE FROM maintenance_window_devices WHERE window_id IN (SELECT id FROM maintenance_windows WHERE change_request_id=$1 AND status='scheduled')").bind(id).execute(&mut *tx).await?.rows_affected();
    sqlx::query("UPDATE maintenance_windows SET status='cancelled' WHERE change_request_id=$1 AND status='scheduled'").bind(id).execute(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "change.cancelled",
        "change_request",
        id,
        json!({"released_slots": freed}),
    )
    .await?;
    let out = load_change(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(Json(out))
}

// ---------------- deployments ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Deployment {
    id: Uuid,
    change_request_id: Uuid,
    window_id: Option<Uuid>,
    status: String,
    notes: Option<String>,
    executed_by: Uuid,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}
const DEP_COLS: &str =
    "id,change_request_id,window_id,status,notes,executed_by,started_at,finished_at";

#[derive(Deserialize)]
pub struct StartDeployReq {
    window_id: Option<Uuid>,
    notes: Option<String>,
}

#[post("/change-requests/<id>/deployments", data = "<body>")]
pub async fn start_deployment(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<StartDeployReq>,
) -> Created<Deployment> {
    user.require(Perm::RunDeployment)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.opt_text("notes", &body.notes, 5000);
    v.finish()?;
    let mut tx = pool.begin().await?;
    let (status, ctype): (String, String) = sqlx::query_as(
        "SELECT status, change_type FROM change_requests WHERE id=$1 AND org_id=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Change request"))?;
    if status != "approved" {
        return Err(ApiError::invalid_state(format!(
            "Only approved change requests can be deployed (current status: {status})"
        )));
    }
    match body.window_id {
        Some(w) => {
            let ws: Option<(String,)> = sqlx::query_as("SELECT status FROM maintenance_windows WHERE id=$1 AND org_id=$2 AND change_request_id=$3 FOR UPDATE").bind(w).bind(org).bind(id).fetch_optional(&mut *tx).await?;
            let ws = ws
                .ok_or_else(|| {
                    ApiError::field(
                        "window_id",
                        "window does not exist or is not linked to this change request",
                    )
                })?
                .0;
            if ws == "scheduled" {
                sqlx::query("UPDATE maintenance_windows SET status='in_progress' WHERE id=$1")
                    .bind(w)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE devices SET status='maintenance',updated_at=now() WHERE status='active' AND id IN (SELECT device_id FROM maintenance_window_devices WHERE window_id=$1)").bind(w).execute(&mut *tx).await?;
            } else if ws != "in_progress" {
                return Err(ApiError::invalid_state(format!(
                    "Maintenance window is {ws}"
                )));
            }
        }
        None if ctype != "emergency" => {
            return Err(ApiError::field(
                "window_id",
                "a maintenance window is required unless the change is an emergency change",
            ))
        }
        None => {}
    }
    let dep: Deployment = sqlx::query_as(&format!("INSERT INTO deployments (id,org_id,change_request_id,window_id,notes,executed_by) VALUES ($1,$2,$3,$4,$5,$6) RETURNING {DEP_COLS}"))
        .bind(Uuid::new_v4()).bind(org).bind(id).bind(body.window_id).bind(&body.notes).bind(user.id).fetch_one(&mut *tx).await
        .map_err(|e| match ApiError::from(e) { x if x.code == "duplicate" => ApiError::conflict("deployment_in_progress", "A deployment for this change request is already running"), x => x })?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "deployment.started",
        "change_request",
        id,
        json!({"deployment_id": dep.id, "window_id": body.window_id}),
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(dep)))
}

#[derive(Deserialize)]
pub struct FinishDeployReq {
    status: String,
    notes: Option<String>,
}

#[patch("/deployments/<id>", data = "<body>")]
pub async fn finish_deployment(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<FinishDeployReq>,
) -> ApiResult<Deployment> {
    user.require(Perm::RunDeployment)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.one_of(
        "status",
        &body.status,
        &["succeeded", "failed", "rolled_back"],
    );
    v.opt_text("notes", &body.notes, 5000);
    v.finish()?;
    let mut tx = pool.begin().await?;
    let dep: Deployment = sqlx::query_as(&format!("UPDATE deployments SET status=$3,notes=COALESCE($4,notes),finished_at=now() WHERE id=$1 AND org_id=$2 AND status='running' RETURNING {DEP_COLS}"))
        .bind(id).bind(org).bind(&body.status).bind(&body.notes).fetch_optional(&mut *tx).await?
        .ok_or_else(|| ApiError::invalid_state("Deployment does not exist or is not running"))?;
    let cr_status = if body.status == "succeeded" {
        "implemented"
    } else {
        "failed"
    };
    sqlx::query(
        "UPDATE change_requests SET status=$2,version=version+1,updated_at=now() WHERE id=$1",
    )
    .bind(dep.change_request_id)
    .bind(cr_status)
    .execute(&mut *tx)
    .await?;
    if let Some(w) = dep.window_id {
        // finishing the work closes the window, frees its slots and returns devices to service
        sqlx::query("UPDATE maintenance_windows SET status='completed' WHERE id=$1 AND status='in_progress'").bind(w).execute(&mut *tx).await?;
        sqlx::query("UPDATE devices SET status='active',updated_at=now() WHERE status='maintenance' AND id IN (SELECT device_id FROM maintenance_window_devices WHERE window_id=$1)").bind(w).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM maintenance_window_devices WHERE window_id=$1")
            .bind(w)
            .execute(&mut *tx)
            .await?;
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "deployment.finished",
        "change_request",
        dep.change_request_id,
        json!({"deployment_id": id, "result": body.status}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(dep))
}

#[get("/deployments?<page>&<per_page>&<status>&<change_request_id>")]
pub async fn list_deployments(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    change_request_id: Option<Uuid>,
) -> ApiResult<Page<Deployment>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let w = "WHERE org_id=$1 AND ($2::text IS NULL OR status=$2) AND ($3::uuid IS NULL OR change_request_id=$3)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM deployments {w}"))
        .bind(org)
        .bind(&status)
        .bind(change_request_id)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT {DEP_COLS} FROM deployments {w} ORDER BY started_at DESC LIMIT $4 OFFSET $5"
    ))
    .bind(org)
    .bind(&status)
    .bind(change_request_id)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}
