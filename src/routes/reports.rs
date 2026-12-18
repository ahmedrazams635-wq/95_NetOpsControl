//! Operational dashboard and reports.
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use rocket::serde::json::{json, Json, Value};
use rocket::{get, State};
use sqlx::PgPool;

fn counts(rows: Vec<(String, i64)>) -> Value {
    Value::Object(rows.into_iter().map(|(k, v)| (k, json!(v))).collect())
}

#[get("/dashboard/summary")]
pub async fn dashboard(pool: &State<PgPool>, user: AuthUser) -> ApiResult<Value> {
    let org = user.org_id()?;
    let p = pool.inner();
    let devices_by_status = counts(
        sqlx::query_as("SELECT status, count(*) FROM devices WHERE org_id=$1 GROUP BY status")
            .bind(org)
            .fetch_all(p)
            .await?,
    );
    let devices_by_type = counts(
        sqlx::query_as(
            "SELECT device_type, count(*) FROM devices WHERE org_id=$1 GROUP BY device_type",
        )
        .bind(org)
        .fetch_all(p)
        .await?,
    );
    let open_incidents = counts(sqlx::query_as("SELECT severity, count(*) FROM incidents WHERE org_id=$1 AND status NOT IN ('resolved','closed') GROUP BY severity").bind(org).fetch_all(p).await?);
    let active_alerts = counts(sqlx::query_as("SELECT severity, count(*) FROM alerts WHERE org_id=$1 AND status<>'resolved' GROUP BY severity").bind(org).fetch_all(p).await?);
    let changes = counts(
        sqlx::query_as(
            "SELECT status, count(*) FROM change_requests WHERE org_id=$1 GROUP BY status",
        )
        .bind(org)
        .fetch_all(p)
        .await?,
    );
    let links = counts(
        sqlx::query_as("SELECT status, count(*) FROM links WHERE org_id=$1 GROUP BY status")
            .bind(org)
            .fetch_all(p)
            .await?,
    );
    let sites: i64 = sqlx::query_scalar("SELECT count(*) FROM sites WHERE org_id=$1")
        .bind(org)
        .fetch_one(p)
        .await?;
    let upcoming: Vec<(uuid::Uuid, String, chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>, String)> = sqlx::query_as("SELECT id,title,starts_at,ends_at,status FROM maintenance_windows WHERE org_id=$1 AND status IN ('scheduled','in_progress') AND ends_at>now() ORDER BY starts_at LIMIT 5").bind(org).fetch_all(p).await?;
    let pending_approvals: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM change_requests WHERE org_id=$1 AND status='pending_approval'",
    )
    .bind(org)
    .fetch_one(p)
    .await?;
    let unack_critical: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alerts WHERE org_id=$1 AND status='open' AND severity='critical'",
    )
    .bind(org)
    .fetch_one(p)
    .await?;
    let up: Vec<Value> = upcoming.into_iter().map(|(id, t, s, e, st)| json!({"id": id, "title": t, "starts_at": s, "ends_at": e, "status": st})).collect();
    Ok(Json(json!({
        "sites": sites, "devices_by_status": devices_by_status, "devices_by_type": devices_by_type, "links_by_status": links,
        "open_incidents_by_severity": open_incidents, "active_alerts_by_severity": active_alerts, "unacknowledged_critical_alerts": unack_critical,
        "changes_by_status": changes, "pending_approvals": pending_approvals, "upcoming_maintenance": up,
    })))
}

#[get("/reports/incidents?<from>&<to>")]
pub async fn incident_report(
    pool: &State<PgPool>,
    user: AuthUser,
    from: Option<String>,
    to: Option<String>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let (from, to) = (parse_ts("from", &from)?, parse_ts("to", &to)?);
    let w = "org_id=$1 AND ($2::timestamptz IS NULL OR opened_at>=$2) AND ($3::timestamptz IS NULL OR opened_at<=$3)";
    let by_sev: Vec<(String, i64, Option<f64>)> = sqlx::query_as(&format!("SELECT severity, count(*), (avg(extract(epoch FROM (resolved_at-opened_at))/60.0) FILTER (WHERE resolved_at IS NOT NULL))::float8 FROM incidents WHERE {w} GROUP BY severity ORDER BY severity")).bind(org).bind(from).bind(to).fetch_all(pool.inner()).await?;
    let by_status = counts(
        sqlx::query_as(&format!(
            "SELECT status, count(*) FROM incidents WHERE {w} GROUP BY status"
        ))
        .bind(org)
        .bind(from)
        .bind(to)
        .fetch_all(pool.inner())
        .await?,
    );
    let top: Vec<(String, i64)> = sqlx::query_as(&format!("SELECT d.name, count(*) FROM incidents i JOIN devices d ON d.id=i.device_id WHERE i.{} GROUP BY d.name ORDER BY count(*) DESC, d.name LIMIT 5", w)).bind(org).bind(from).bind(to).fetch_all(pool.inner()).await?;
    let sev: Vec<Value> = by_sev.into_iter().map(|(s, c, m)| json!({"severity": s, "count": c, "mean_time_to_resolve_minutes": m.map(|x| (x * 10.0).round() / 10.0)})).collect();
    let top: Vec<Value> = top
        .into_iter()
        .map(|(n, c)| json!({"device": n, "incidents": c}))
        .collect();
    Ok(Json(
        json!({"by_severity": sev, "by_status": by_status, "most_affected_devices": top}),
    ))
}

#[get("/reports/changes?<from>&<to>")]
pub async fn change_report(
    pool: &State<PgPool>,
    user: AuthUser,
    from: Option<String>,
    to: Option<String>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let (from, to) = (parse_ts("from", &from)?, parse_ts("to", &to)?);
    let w = "org_id=$1 AND ($2::timestamptz IS NULL OR created_at>=$2) AND ($3::timestamptz IS NULL OR created_at<=$3)";
    let by_status = counts(
        sqlx::query_as(&format!(
            "SELECT status, count(*) FROM change_requests WHERE {w} GROUP BY status"
        ))
        .bind(org)
        .bind(from)
        .bind(to)
        .fetch_all(pool.inner())
        .await?,
    );
    let by_risk = counts(
        sqlx::query_as(&format!(
            "SELECT risk_level, count(*) FROM change_requests WHERE {w} GROUP BY risk_level"
        ))
        .bind(org)
        .bind(from)
        .bind(to)
        .fetch_all(pool.inner())
        .await?,
    );
    let (approved, rejected, avg_hours): (i64, i64, Option<f64>) = sqlx::query_as(&format!("SELECT count(*) FILTER (WHERE decided_by IS NOT NULL AND status IN ('approved','implemented','failed')), count(*) FILTER (WHERE status='rejected'), avg(extract(epoch FROM (decided_at-created_at))/3600.0)::float8 FROM change_requests WHERE {w}")).bind(org).bind(from).bind(to).fetch_one(pool.inner()).await?;
    let (ok, bad): (i64, i64) = sqlx::query_as("SELECT count(*) FILTER (WHERE status='succeeded'), count(*) FILTER (WHERE status IN ('failed','rolled_back')) FROM deployments WHERE org_id=$1").bind(org).fetch_one(pool.inner()).await?;
    let decided = approved + rejected;
    Ok(Json(json!({
        "by_status": by_status, "by_risk": by_risk,
        "approval_rate": if decided > 0 { json!(((approved as f64 / decided as f64) * 1000.0).round() / 1000.0) } else { Value::Null },
        "average_hours_to_decision": avg_hours.map(|h| (h * 10.0).round() / 10.0),
        "deployments": {"succeeded": ok, "failed_or_rolled_back": bad},
    })))
}
