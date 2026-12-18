//! Incident lifecycle: open -> acknowledged/investigating -> mitigated -> resolved -> closed.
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
pub struct IncidentRow {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    pub severity: String,
    pub status: String,
    pub reporter_id: Uuid,
    pub assignee_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    pub site_id: Option<Uuid>,
    pub device_id: Option<Uuid>,
    pub resolution_summary: Option<String>,
    pub opened_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub version: i32,
}
pub const INC_SELECT: &str = "SELECT i.id,i.title,i.description,i.severity,i.status,i.reporter_id,i.assignee_id,a.full_name AS assignee_name,i.site_id,i.device_id,i.resolution_summary,i.opened_at,i.resolved_at,i.closed_at,i.version FROM incidents i LEFT JOIN users a ON a.id=i.assignee_id";

#[derive(Serialize, sqlx::FromRow)]
struct UpdateRow {
    id: Uuid,
    author_id: Uuid,
    author_name: String,
    kind: String,
    message: String,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct IncidentOut {
    #[serde(flatten)]
    incident: IncidentRow,
    timeline: Vec<UpdateRow>,
}

const SEVERITIES: [&str; 4] = ["sev1", "sev2", "sev3", "sev4"];
const STATUSES: [&str; 6] = [
    "open",
    "acknowledged",
    "investigating",
    "mitigated",
    "resolved",
    "closed",
];

/// Allowed lifecycle transitions.
pub fn can_transition(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("open", "acknowledged")
            | ("open", "investigating")
            | ("acknowledged", "investigating")
            | ("acknowledged", "mitigated")
            | ("acknowledged", "resolved")
            | ("investigating", "mitigated")
            | ("investigating", "resolved")
            | ("mitigated", "investigating")
            | ("mitigated", "resolved")
            | ("resolved", "investigating")
            | ("resolved", "closed")
    )
}

async fn load(conn: &mut PgConnection, org: Uuid, id: Uuid) -> Result<IncidentOut, ApiError> {
    let incident: IncidentRow =
        sqlx::query_as(&format!("{INC_SELECT} WHERE i.id=$1 AND i.org_id=$2"))
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or_else(|| ApiError::not_found("Incident"))?;
    let timeline = sqlx::query_as("SELECT u.id,u.author_id,a.full_name AS author_name,u.kind,u.message,u.created_at FROM incident_updates u JOIN users a ON a.id=u.author_id WHERE u.incident_id=$1 ORDER BY u.created_at, u.id").bind(id).fetch_all(conn).await?;
    Ok(IncidentOut { incident, timeline })
}

async fn timeline(
    conn: &mut PgConnection,
    incident: Uuid,
    user: &AuthUser,
    kind: &str,
    msg: &str,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO incident_updates (id,incident_id,author_id,kind,message) VALUES ($1,$2,$3,$4,$5)").bind(Uuid::new_v4()).bind(incident).bind(user.id).bind(kind).bind(msg).execute(conn).await?;
    Ok(())
}

async fn ensure_assignable(
    conn: &mut PgConnection,
    org: Uuid,
    user_id: Uuid,
) -> Result<(), ApiError> {
    let r: Option<(String,)> =
        sqlx::query_as("SELECT role FROM users WHERE id=$1 AND org_id=$2 AND is_active")
            .bind(user_id)
            .bind(org)
            .fetch_optional(conn)
            .await?;
    match r.and_then(|(r,)| Role::parse(&r)) {
        Some(Role::Auditor) => Err(ApiError::field(
            "assignee_id",
            "auditors cannot be assigned incidents",
        )),
        Some(_) => Ok(()),
        None => Err(ApiError::field(
            "assignee_id",
            "user does not exist or is inactive in this organization",
        )),
    }
}

/// Shared creation path (also used when an alert is converted to an incident).
pub async fn insert_incident(
    tx: &mut PgConnection,
    user: &AuthUser,
    org: Uuid,
    title: &str,
    description: &str,
    severity: &str,
    site: Option<Uuid>,
    device: Option<Uuid>,
    assignee: Option<Uuid>,
) -> Result<Uuid, ApiError> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO incidents (id,org_id,title,description,severity,reporter_id,assignee_id,site_id,device_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id).bind(org).bind(title.trim()).bind(description).bind(severity).bind(user.id).bind(assignee).bind(site).bind(device).execute(&mut *tx).await?;
    timeline(&mut *tx, id, user, "status_change", "Incident opened").await?;
    audit(
        &mut *tx,
        user,
        Some(org),
        "incident.created",
        "incident",
        id,
        json!({"severity": severity, "title": title}),
    )
    .await?;
    Ok(id)
}

#[derive(Deserialize)]
pub struct IncidentReq {
    title: String,
    description: Option<String>,
    severity: String,
    site_id: Option<Uuid>,
    device_id: Option<Uuid>,
    assignee_id: Option<Uuid>,
}

#[post("/incidents", data = "<body>")]
pub async fn create_incident(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<IncidentReq>,
) -> Created<IncidentOut> {
    user.require(Perm::ManageIncidents)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("title", &body.title, 3, 200);
    v.opt_text("description", &body.description, 10_000);
    v.one_of("severity", &body.severity, &SEVERITIES);
    v.finish()?;
    if let Some(a) = body.assignee_id {
        if a != user.id {
            user.require(Perm::AssignIncident)?;
        }
    }
    let mut tx = pool.begin().await?;
    if let Some(s) = body.site_id {
        let ok: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM sites WHERE id=$1 AND org_id=$2")
            .bind(s)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?;
        ok.ok_or_else(|| ApiError::field("site_id", "site does not exist in this organization"))?;
    }
    if let Some(d) = body.device_id {
        let ok: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
                .bind(d)
                .bind(org)
                .fetch_optional(&mut *tx)
                .await?;
        ok.ok_or_else(|| {
            ApiError::field("device_id", "device does not exist in this organization")
        })?;
    }
    if let Some(a) = body.assignee_id {
        ensure_assignable(&mut tx, org, a).await?;
    }
    let id = insert_incident(
        &mut tx,
        &user,
        org,
        &body.title,
        body.description.as_deref().unwrap_or(""),
        &body.severity,
        body.site_id,
        body.device_id,
        body.assignee_id,
    )
    .await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok((Status::Created, Json(out)))
}

#[allow(clippy::too_many_arguments)]
#[get("/incidents?<page>&<per_page>&<status>&<severity>&<assignee_id>&<device_id>&<open_only>&<q>")]
pub async fn list_incidents(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    severity: Option<String>,
    assignee_id: Option<Uuid>,
    device_id: Option<Uuid>,
    open_only: Option<bool>,
    q: Option<String>,
) -> ApiResult<Page<IncidentRow>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let w = "WHERE i.org_id=$1 AND ($2::text IS NULL OR i.status=$2) AND ($3::text IS NULL OR i.severity=$3) AND ($4::uuid IS NULL OR i.assignee_id=$4) AND ($5::uuid IS NULL OR i.device_id=$5) AND (NOT COALESCE($6,false) OR i.status NOT IN ('resolved','closed')) AND ($7::text IS NULL OR i.title ILIKE $7)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM incidents i {w}"))
        .bind(org)
        .bind(&status)
        .bind(&severity)
        .bind(assignee_id)
        .bind(device_id)
        .bind(open_only)
        .bind(&like)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{INC_SELECT} {w} ORDER BY i.severity, i.opened_at DESC LIMIT $8 OFFSET $9"
    ))
    .bind(org)
    .bind(&status)
    .bind(&severity)
    .bind(assignee_id)
    .bind(device_id)
    .bind(open_only)
    .bind(&like)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/incidents/<id>")]
pub async fn get_incident(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
) -> ApiResult<IncidentOut> {
    let org = user.org_id()?;
    Ok(Json(load(&mut *pool.acquire().await?, org, id).await?))
}

#[derive(Deserialize)]
pub struct IncidentPatch {
    title: Option<String>,
    description: Option<String>,
    severity: Option<String>,
    assignee_id: Option<Uuid>,
    expected_version: Option<i32>,
}

#[patch("/incidents/<id>", data = "<body>")]
pub async fn update_incident(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<IncidentPatch>,
) -> ApiResult<IncidentOut> {
    user.require(Perm::ManageIncidents)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    if let Some(t) = &body.title {
        v.text("title", t, 3, 200);
    }
    v.opt_text("description", &body.description, 10_000);
    if let Some(s) = &body.severity {
        v.one_of("severity", s, &SEVERITIES);
    }
    v.finish()?;
    if body.assignee_id.is_some() {
        user.require(Perm::AssignIncident)?;
    }
    let mut tx = pool.begin().await?;
    let cur: IncidentRow = sqlx::query_as(&format!(
        "{INC_SELECT} WHERE i.id=$1 AND i.org_id=$2 FOR UPDATE OF i"
    ))
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Incident"))?;
    if cur.status == "closed" {
        return Err(ApiError::invalid_state(
            "Closed incidents cannot be modified",
        ));
    }
    if matches!(body.expected_version, Some(v) if v != cur.version) {
        return Err(ApiError::conflict(
            "version_conflict",
            format!(
                "Incident was modified by someone else (current version {})",
                cur.version
            ),
        ));
    }
    if let Some(a) = body.assignee_id {
        ensure_assignable(&mut tx, org, a).await?;
    }
    sqlx::query("UPDATE incidents SET title=COALESCE($3,title),description=COALESCE($4,description),severity=COALESCE($5,severity),assignee_id=COALESCE($6,assignee_id),version=version+1 WHERE id=$1 AND org_id=$2")
        .bind(id).bind(org).bind(body.title.as_deref().map(str::trim)).bind(&body.description).bind(&body.severity).bind(body.assignee_id).execute(&mut *tx).await?;
    if let Some(s) = &body.severity {
        if *s != cur.severity {
            timeline(
                &mut tx,
                id,
                &user,
                "severity_change",
                &format!("Severity changed from {} to {}", cur.severity, s),
            )
            .await?;
        }
    }
    if let Some(a) = body.assignee_id {
        timeline(
            &mut tx,
            id,
            &user,
            "assignment",
            &format!("Assigned to user {a}"),
        )
        .await?;
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "incident.updated",
        "incident",
        id,
        json!({"severity": body.severity, "assignee_id": body.assignee_id}),
    )
    .await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct TransitionReq {
    status: String,
    resolution_summary: Option<String>,
    note: Option<String>,
}

#[post("/incidents/<id>/status", data = "<body>")]
pub async fn transition_incident(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<TransitionReq>,
) -> ApiResult<IncidentOut> {
    user.require(Perm::ManageIncidents)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.one_of("status", &body.status, &STATUSES);
    v.opt_text("resolution_summary", &body.resolution_summary, 10_000);
    v.opt_text("note", &body.note, 2000);
    if body.status == "resolved"
        && body
            .resolution_summary
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        v.err(
            "resolution_summary",
            "is required when resolving an incident",
        );
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    let cur: IncidentRow = sqlx::query_as(&format!(
        "{INC_SELECT} WHERE i.id=$1 AND i.org_id=$2 FOR UPDATE OF i"
    ))
    .bind(id)
    .bind(org)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Incident"))?;
    // Responders and engineers only work incidents that are unassigned or assigned to them; managers/admins can act on any.
    if let Some(a) = cur.assignee_id {
        if a != user.id && !user.role.can(Perm::AssignIncident) {
            return Err(ApiError::forbidden(
                "This incident is assigned to someone else",
            ));
        }
    }
    if body.status == "closed" {
        user.require(Perm::AssignIncident)?;
    }
    if !can_transition(&cur.status, &body.status) {
        return Err(ApiError::invalid_state(format!(
            "Cannot move an incident from '{}' to '{}'",
            cur.status, body.status
        )));
    }
    // Taking the first action on an unassigned incident claims it.
    let claim = if cur.assignee_id.is_none() {
        Some(user.id)
    } else {
        None
    };
    sqlx::query("UPDATE incidents SET status=$3,assignee_id=COALESCE(assignee_id,$4),resolution_summary=COALESCE($5,resolution_summary),resolved_at=CASE WHEN $3='resolved' THEN now() WHEN $3='investigating' THEN NULL ELSE resolved_at END,closed_at=CASE WHEN $3='closed' THEN now() ELSE NULL END,version=version+1 WHERE id=$1 AND org_id=$2")
        .bind(id).bind(org).bind(&body.status).bind(claim).bind(body.resolution_summary.as_deref().map(str::trim)).execute(&mut *tx).await?;
    let msg = match &body.note {
        Some(n) if !n.trim().is_empty() => {
            format!("Status: {} -> {} ({})", cur.status, body.status, n.trim())
        }
        _ => format!("Status: {} -> {}", cur.status, body.status),
    };
    timeline(&mut tx, id, &user, "status_change", &msg).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "incident.status_changed",
        "incident",
        id,
        json!({"from": cur.status, "to": body.status}),
    )
    .await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CommentReq {
    message: String,
}

#[post("/incidents/<id>/updates", data = "<body>")]
pub async fn comment_incident(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<CommentReq>,
) -> Created<IncidentOut> {
    user.require(Perm::ManageIncidents)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("message", &body.message, 1, 5000);
    v.finish()?;
    let mut tx = pool.begin().await?;
    let st: String =
        sqlx::query_scalar("SELECT status FROM incidents WHERE id=$1 AND org_id=$2 FOR UPDATE")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::not_found("Incident"))?;
    if st == "closed" {
        return Err(ApiError::invalid_state(
            "Closed incidents cannot be modified",
        ));
    }
    timeline(&mut tx, id, &user, "comment", body.message.trim()).await?;
    let out = load(&mut tx, org, id).await?;
    tx.commit().await?;
    Ok((Status::Created, Json(out)))
}

#[cfg(test)]
mod tests {
    use super::can_transition;
    #[test]
    fn lifecycle_rules() {
        assert!(can_transition("open", "acknowledged"));
        assert!(can_transition("resolved", "closed"));
        assert!(!can_transition("open", "closed"));
        assert!(!can_transition("closed", "open"));
        assert!(!can_transition("open", "resolved"));
    }
}
