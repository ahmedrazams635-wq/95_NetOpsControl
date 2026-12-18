//! Metrics, device health, events, alert rules, alerts, acknowledgement and escalation.
use super::incidents::insert_incident;
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Duration, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{delete, get, patch, post, State};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

async fn ensure_device(conn: &mut PgConnection, org: Uuid, id: Uuid) -> Result<(), ApiError> {
    let r: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .fetch_optional(conn)
        .await?;
    r.map(|_| ()).ok_or_else(|| ApiError::not_found("Device"))
}

fn metric_name_ok(n: &str) -> bool {
    (2..=64).contains(&n.len())
        && n.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

// ---------------- metrics ----------------

#[derive(Deserialize)]
pub struct Sample {
    metric: String,
    value: f64,
    recorded_at: Option<DateTime<Utc>>,
}
#[derive(Deserialize)]
pub struct IngestReq {
    samples: Vec<Sample>,
}

#[derive(sqlx::FromRow)]
struct RuleRow {
    id: Uuid,
    name: String,
    comparator: String,
    threshold: f64,
    severity: String,
}

fn breaches(cmp: &str, value: f64, threshold: f64) -> bool {
    match cmp {
        "gt" => value > threshold,
        "gte" => value >= threshold,
        "lt" => value < threshold,
        "lte" => value <= threshold,
        _ => false,
    }
}

/// Stores a batch atomically and evaluates alert rules against it. If any sample is invalid nothing is stored.
#[post("/devices/<id>/metrics", data = "<body>")]
pub async fn ingest_metrics(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<IngestReq>,
) -> Created<Value> {
    user.require(Perm::IngestTelemetry)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    if body.samples.is_empty() || body.samples.len() > 500 {
        v.err("samples", "must contain between 1 and 500 samples");
    }
    for (i, s) in body.samples.iter().enumerate() {
        if !metric_name_ok(&s.metric) {
            v.err(
                &format!("samples[{i}].metric"),
                "must be 2-64 chars of a-z, 0-9, '_' or '.'",
            );
        }
        if !s.value.is_finite() {
            v.err(&format!("samples[{i}].value"), "must be a finite number");
        }
        if matches!(s.recorded_at, Some(t) if t > Utc::now() + Duration::minutes(5)) {
            v.err(
                &format!("samples[{i}].recorded_at"),
                "must not be in the future",
            );
        }
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    ensure_device(&mut tx, org, id).await?;
    let (mut created, mut resolved) = (Vec::new(), 0u64);
    for s in &body.samples {
        sqlx::query("INSERT INTO metrics (org_id,device_id,metric_name,value,recorded_at) VALUES ($1,$2,$3,$4,COALESCE($5,now()))").bind(org).bind(id).bind(&s.metric).bind(s.value).bind(s.recorded_at).execute(&mut *tx).await?;
        let rules: Vec<RuleRow> = sqlx::query_as("SELECT id,name,comparator,threshold,severity FROM alert_rules WHERE org_id=$1 AND metric_name=$2 AND is_active").bind(org).bind(&s.metric).fetch_all(&mut *tx).await?;
        for r in rules {
            if breaches(&r.comparator, s.value, r.threshold) {
                let msg = format!(
                    "{}: {} = {} (threshold {} {})",
                    r.name, s.metric, s.value, r.comparator, r.threshold
                );
                // the partial unique index guarantees one live alert per rule+device
                let row: Option<(Uuid,)> = sqlx::query_as("INSERT INTO alerts (id,org_id,rule_id,device_id,severity,message,metric_value) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING RETURNING id")
                    .bind(Uuid::new_v4()).bind(org).bind(r.id).bind(id).bind(&r.severity).bind(msg).bind(s.value).fetch_optional(&mut *tx).await?;
                if let Some((aid,)) = row {
                    created.push(aid);
                    audit(
                        &mut tx,
                        &user,
                        Some(org),
                        "alert.triggered",
                        "alert",
                        aid,
                        json!({"rule": r.name, "device_id": id, "value": s.value}),
                    )
                    .await?;
                }
            } else {
                resolved += sqlx::query("UPDATE alerts SET status='resolved',resolved_at=now() WHERE rule_id=$1 AND device_id=$2 AND status<>'resolved'").bind(r.id).bind(id).execute(&mut *tx).await?.rows_affected();
            }
        }
    }
    tx.commit().await?;
    Ok((
        Status::Created,
        Json(
            json!({"ingested": body.samples.len(), "alerts_created": created, "alerts_auto_resolved": resolved}),
        ),
    ))
}

#[derive(Serialize, sqlx::FromRow)]
struct MetricPoint {
    metric_name: String,
    value: f64,
    recorded_at: DateTime<Utc>,
}

#[get("/devices/<id>/metrics?<metric>&<from>&<to>&<limit>")]
pub async fn list_metrics(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    metric: Option<String>,
    from: Option<String>,
    to: Option<String>,
    limit: Option<i64>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    ensure_device(&mut *pool.acquire().await?, org, id).await?;
    let (from, to) = (parse_ts("from", &from)?, parse_ts("to", &to)?);
    let limit = limit.unwrap_or(200).clamp(1, 1000);
    let rows: Vec<MetricPoint> = sqlx::query_as("SELECT metric_name,value,recorded_at FROM metrics WHERE device_id=$1 AND org_id=$2 AND ($3::text IS NULL OR metric_name=$3) AND ($4::timestamptz IS NULL OR recorded_at>=$4) AND ($5::timestamptz IS NULL OR recorded_at<=$5) ORDER BY recorded_at DESC LIMIT $6")
        .bind(id).bind(org).bind(&metric).bind(from).bind(to).bind(limit).fetch_all(pool.inner()).await?;
    Ok(Json(json!({"device_id": id, "points": rows})))
}

/// Latest value per metric plus a derived health status.
#[get("/devices/<id>/health")]
pub async fn device_health(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    let org = user.org_id()?;
    let dev: Option<(String,)> =
        sqlx::query_as("SELECT status FROM devices WHERE id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_optional(pool.inner())
            .await?;
    let dev_status = dev.ok_or_else(|| ApiError::not_found("Device"))?.0;
    let latest: Vec<MetricPoint> = sqlx::query_as("SELECT DISTINCT ON (metric_name) metric_name,value,recorded_at FROM metrics WHERE device_id=$1 ORDER BY metric_name, recorded_at DESC").bind(id).fetch_all(pool.inner()).await?;
    let counts: Vec<(String, i64)> = sqlx::query_as("SELECT severity,count(*) FROM alerts WHERE device_id=$1 AND status<>'resolved' GROUP BY severity").bind(id).fetch_all(pool.inner()).await?;
    let get = |s: &str| counts.iter().find(|c| c.0 == s).map(|c| c.1).unwrap_or(0);
    let (crit, warn) = (get("critical"), get("warning"));
    let health = if dev_status == "offline" || crit > 0 {
        "critical"
    } else if dev_status == "decommissioned" {
        "unknown"
    } else if warn > 0 {
        "degraded"
    } else if latest.is_empty() {
        "unknown"
    } else {
        "healthy"
    };
    let last_seen = latest.iter().map(|m| m.recorded_at).max();
    Ok(Json(
        json!({"device_id": id, "device_status": dev_status, "health": health, "open_alerts": {"critical": crit, "warning": warn, "info": get("info")}, "last_seen": last_seen, "latest_metrics": latest}),
    ))
}

// ---------------- events ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct EventRow {
    id: Uuid,
    device_id: Uuid,
    device_name: String,
    event_type: String,
    severity: String,
    message: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct EventReq {
    event_type: String,
    severity: Option<String>,
    message: String,
}

#[post("/devices/<id>/events", data = "<body>")]
pub async fn create_event(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<EventReq>,
) -> Created<Value> {
    user.require(Perm::IngestTelemetry)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("event_type", &body.event_type, 2, 64);
    v.text("message", &body.message, 1, 2000);
    if let Some(s) = &body.severity {
        v.one_of("severity", s, &["info", "warning", "error", "critical"]);
    }
    v.finish()?;
    let mut conn = pool.acquire().await?;
    ensure_device(&mut conn, org, id).await?;
    let eid = Uuid::new_v4();
    sqlx::query("INSERT INTO device_events (id,org_id,device_id,event_type,severity,message) VALUES ($1,$2,$3,$4,COALESCE($5,'info'),$6)").bind(eid).bind(org).bind(id).bind(body.event_type.trim()).bind(&body.severity).bind(body.message.trim()).execute(&mut *conn).await?;
    Ok((Status::Created, Json(json!({"id": eid}))))
}

#[get("/events?<page>&<per_page>&<device_id>&<severity>&<event_type>")]
pub async fn list_events(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    device_id: Option<Uuid>,
    severity: Option<String>,
    event_type: Option<String>,
) -> ApiResult<Page<EventRow>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let w = "WHERE e.org_id=$1 AND ($2::uuid IS NULL OR e.device_id=$2) AND ($3::text IS NULL OR e.severity=$3) AND ($4::text IS NULL OR e.event_type=$4)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM device_events e {w}"))
        .bind(org)
        .bind(device_id)
        .bind(&severity)
        .bind(&event_type)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!("SELECT e.id,e.device_id,d.name AS device_name,e.event_type,e.severity,e.message,e.created_at FROM device_events e JOIN devices d ON d.id=e.device_id {w} ORDER BY e.created_at DESC LIMIT $5 OFFSET $6")).bind(org).bind(device_id).bind(&severity).bind(&event_type).bind(per_page).bind(offset).fetch_all(pool.inner()).await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

// ---------------- alert rules ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Rule {
    id: Uuid,
    name: String,
    metric_name: String,
    comparator: String,
    threshold: f64,
    severity: String,
    escalation_after_minutes: i32,
    max_escalation_level: i32,
    is_active: bool,
    created_at: DateTime<Utc>,
}
const RULE_COLS: &str = "id,name,metric_name,comparator,threshold,severity,escalation_after_minutes,max_escalation_level,is_active,created_at";

#[derive(Deserialize)]
pub struct RuleReq {
    name: Option<String>,
    metric_name: Option<String>,
    comparator: Option<String>,
    threshold: Option<f64>,
    severity: Option<String>,
    escalation_after_minutes: Option<i32>,
    max_escalation_level: Option<i32>,
    is_active: Option<bool>,
}

fn validate_rule(b: &RuleReq, creating: bool) -> Result<(), ApiError> {
    let mut v = Validator::new();
    if creating {
        if b.name.is_none() {
            v.err("name", "is required");
        }
        if b.metric_name.is_none() {
            v.err("metric_name", "is required");
        }
        if b.comparator.is_none() {
            v.err("comparator", "is required");
        }
        if b.threshold.is_none() {
            v.err("threshold", "is required");
        }
        if b.severity.is_none() {
            v.err("severity", "is required");
        }
    }
    if let Some(n) = &b.name {
        v.text("name", n, 2, 120);
    }
    if let Some(m) = &b.metric_name {
        if !metric_name_ok(m) {
            v.err("metric_name", "must be 2-64 chars of a-z, 0-9, '_' or '.'");
        }
    }
    if let Some(c) = &b.comparator {
        v.one_of("comparator", c, &["gt", "gte", "lt", "lte"]);
    }
    if let Some(s) = &b.severity {
        v.one_of("severity", s, &SEVERITIES_ALERT);
    }
    if matches!(b.threshold, Some(t) if !t.is_finite()) {
        v.err("threshold", "must be finite");
    }
    if matches!(b.escalation_after_minutes, Some(m) if !(1..=10080).contains(&m)) {
        v.err("escalation_after_minutes", "must be between 1 and 10080");
    }
    if matches!(b.max_escalation_level, Some(m) if !(1..=5).contains(&m)) {
        v.err("max_escalation_level", "must be between 1 and 5");
    }
    v.finish()
}

#[post("/alert-rules", data = "<body>")]
pub async fn create_rule(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<RuleReq>,
) -> Created<Rule> {
    user.require(Perm::ManageAlertRules)?;
    let org = user.org_id()?;
    validate_rule(&body, true)?;
    let mut tx = pool.begin().await?;
    let r: Rule = sqlx::query_as(&format!("INSERT INTO alert_rules (id,org_id,name,metric_name,comparator,threshold,severity,escalation_after_minutes,max_escalation_level,is_active) VALUES ($1,$2,$3,$4,$5,$6,$7,COALESCE($8,30),COALESCE($9,2),COALESCE($10,true)) RETURNING {RULE_COLS}"))
        .bind(Uuid::new_v4()).bind(org).bind(body.name.as_deref().map(str::trim)).bind(&body.metric_name).bind(&body.comparator).bind(body.threshold).bind(&body.severity).bind(body.escalation_after_minutes).bind(body.max_escalation_level).bind(body.is_active).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "alert_rule.created",
        "alert_rule",
        r.id,
        json!({"name": r.name, "metric": r.metric_name}),
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(r)))
}

#[get("/alert-rules?<page>&<per_page>")]
pub async fn list_rules(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
) -> ApiResult<Page<Rule>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM alert_rules WHERE org_id=$1")
        .bind(org)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT {RULE_COLS} FROM alert_rules WHERE org_id=$1 ORDER BY name LIMIT $2 OFFSET $3"
    ))
    .bind(org)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[patch("/alert-rules/<id>", data = "<body>")]
pub async fn update_rule(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<RuleReq>,
) -> ApiResult<Rule> {
    user.require(Perm::ManageAlertRules)?;
    let org = user.org_id()?;
    validate_rule(&body, false)?;
    let mut tx = pool.begin().await?;
    let r: Rule = sqlx::query_as(&format!("UPDATE alert_rules SET name=COALESCE($3,name),metric_name=COALESCE($4,metric_name),comparator=COALESCE($5,comparator),threshold=COALESCE($6,threshold),severity=COALESCE($7,severity),escalation_after_minutes=COALESCE($8,escalation_after_minutes),max_escalation_level=COALESCE($9,max_escalation_level),is_active=COALESCE($10,is_active) WHERE id=$1 AND org_id=$2 RETURNING {RULE_COLS}"))
        .bind(id).bind(org).bind(body.name.as_deref().map(str::trim)).bind(&body.metric_name).bind(&body.comparator).bind(body.threshold).bind(&body.severity).bind(body.escalation_after_minutes).bind(body.max_escalation_level).bind(body.is_active).fetch_optional(&mut *tx).await?.ok_or_else(|| ApiError::not_found("Alert rule"))?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "alert_rule.updated",
        "alert_rule",
        id,
        json!({"is_active": body.is_active, "threshold": body.threshold}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(r))
}

#[delete("/alert-rules/<id>")]
pub async fn delete_rule(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::ManageAlertRules)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("DELETE FROM alert_rules WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Alert rule"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "alert_rule.deleted",
        "alert_rule",
        id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": true})))
}

// ---------------- alerts ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct AlertRow {
    id: Uuid,
    rule_id: Option<Uuid>,
    device_id: Uuid,
    device_name: String,
    severity: String,
    status: String,
    message: String,
    metric_value: Option<f64>,
    triggered_at: DateTime<Utc>,
    acknowledged_by: Option<Uuid>,
    acknowledged_at: Option<DateTime<Utc>>,
    resolved_at: Option<DateTime<Utc>>,
    escalation_level: i32,
    escalated_at: Option<DateTime<Utc>>,
    incident_id: Option<Uuid>,
}
const ALERT_SELECT: &str = "SELECT a.id,a.rule_id,a.device_id,d.name AS device_name,a.severity,a.status,a.message,a.metric_value,a.triggered_at,a.acknowledged_by,a.acknowledged_at,a.resolved_at,a.escalation_level,a.escalated_at,a.incident_id FROM alerts a JOIN devices d ON d.id=a.device_id";

#[get("/alerts?<page>&<per_page>&<status>&<severity>&<device_id>")]
pub async fn list_alerts(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    status: Option<String>,
    severity: Option<String>,
    device_id: Option<Uuid>,
) -> ApiResult<Page<AlertRow>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let w = "WHERE a.org_id=$1 AND ($2::text IS NULL OR a.status=$2) AND ($3::text IS NULL OR a.severity=$3) AND ($4::uuid IS NULL OR a.device_id=$4)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM alerts a {w}"))
        .bind(org)
        .bind(&status)
        .bind(&severity)
        .bind(device_id)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{ALERT_SELECT} {w} ORDER BY a.triggered_at DESC LIMIT $5 OFFSET $6"
    ))
    .bind(org)
    .bind(&status)
    .bind(&severity)
    .bind(device_id)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/alerts/<id>")]
pub async fn get_alert(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<AlertRow> {
    let org = user.org_id()?;
    sqlx::query_as(&format!("{ALERT_SELECT} WHERE a.id=$1 AND a.org_id=$2"))
        .bind(id)
        .bind(org)
        .fetch_optional(pool.inner())
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Alert"))
}

#[post("/alerts/<id>/acknowledge")]
pub async fn ack_alert(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<AlertRow> {
    user.require(Perm::AckAlert)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("UPDATE alerts SET status='acknowledged',acknowledged_by=$3,acknowledged_at=now() WHERE id=$1 AND org_id=$2 AND status='open'").bind(id).bind(org).bind(user.id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        let st: Option<String> =
            sqlx::query_scalar("SELECT status FROM alerts WHERE id=$1 AND org_id=$2")
                .bind(id)
                .bind(org)
                .fetch_optional(&mut *tx)
                .await?;
        return Err(match st {
            None => ApiError::not_found("Alert"),
            Some(s) => ApiError::invalid_state(format!("Alert is already {s}")),
        });
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "alert.acknowledged",
        "alert",
        id,
        json!({}),
    )
    .await?;
    let a = sqlx::query_as(&format!("{ALERT_SELECT} WHERE a.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(a))
}

#[post("/alerts/<id>/resolve")]
pub async fn resolve_alert(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<AlertRow> {
    user.require(Perm::AckAlert)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("UPDATE alerts SET status='resolved',resolved_at=now() WHERE id=$1 AND org_id=$2 AND status<>'resolved'").bind(id).bind(org).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        let st: Option<String> =
            sqlx::query_scalar("SELECT status FROM alerts WHERE id=$1 AND org_id=$2")
                .bind(id)
                .bind(org)
                .fetch_optional(&mut *tx)
                .await?;
        return Err(match st {
            None => ApiError::not_found("Alert"),
            Some(s) => ApiError::invalid_state(format!("Alert is already {s}")),
        });
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "alert.resolved",
        "alert",
        id,
        json!({}),
    )
    .await?;
    let a = sqlx::query_as(&format!("{ALERT_SELECT} WHERE a.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(a))
}

/// Escalation sweep (call from a scheduler/cron): any still-unacknowledged alert whose rule's
/// escalation interval has elapsed moves up one level, up to the rule's maximum.
#[post("/alerts/escalate")]
pub async fn escalate_alerts(pool: &State<PgPool>, user: AuthUser) -> ApiResult<Value> {
    user.require(Perm::ManageAlertRules)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let rows: Vec<(Uuid, Uuid, i32, String)> = sqlx::query_as(
        "UPDATE alerts a SET escalation_level=a.escalation_level+1, escalated_at=now() FROM alert_rules r
         WHERE a.rule_id=r.id AND a.org_id=$1 AND a.status='open' AND a.escalation_level < r.max_escalation_level
           AND COALESCE(a.escalated_at,a.triggered_at) + (r.escalation_after_minutes * interval '1 minute') <= now()
         RETURNING a.id, a.device_id, a.escalation_level, a.message").bind(org).fetch_all(&mut *tx).await?;
    for (aid, did, level, msg) in &rows {
        sqlx::query("INSERT INTO device_events (id,org_id,device_id,event_type,severity,message) VALUES ($1,$2,$3,'alert_escalated','critical',$4)").bind(Uuid::new_v4()).bind(org).bind(did).bind(format!("Escalated to level {level}: {msg}")).execute(&mut *tx).await?;
        audit(
            &mut tx,
            &user,
            Some(org),
            "alert.escalated",
            "alert",
            aid,
            json!({"level": level}),
        )
        .await?;
    }
    tx.commit().await?;
    let out: Vec<Value> = rows
        .iter()
        .map(|(a, _, l, _)| json!({"alert_id": a, "level": l}))
        .collect();
    Ok(Json(json!({"escalated": out.len(), "alerts": out})))
}

#[post("/alerts/<id>/incident")]
pub async fn alert_to_incident(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> Created<Value> {
    user.require(Perm::ManageIncidents)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let a: (Uuid, String, String, Option<Uuid>, String, Uuid) = sqlx::query_as("SELECT a.device_id,a.severity,a.message,a.incident_id,d.name,d.site_id FROM alerts a JOIN devices d ON d.id=a.device_id WHERE a.id=$1 AND a.org_id=$2 FOR UPDATE OF a").bind(id).bind(org).fetch_optional(&mut *tx).await?.ok_or_else(|| ApiError::not_found("Alert"))?;
    if a.3.is_some() {
        return Err(ApiError::conflict(
            "incident_exists",
            "An incident has already been created for this alert",
        ));
    }
    let sev = match a.1.as_str() {
        "critical" => "sev1",
        "warning" => "sev3",
        _ => "sev4",
    };
    let iid = insert_incident(
        &mut tx,
        &user,
        org,
        &format!("{} - {}", a.4, a.2.chars().take(120).collect::<String>()),
        &format!("Created from alert {id}: {}", a.2),
        sev,
        Some(a.5),
        Some(a.0),
        None,
    )
    .await?;
    sqlx::query("UPDATE alerts SET incident_id=$2 WHERE id=$1")
        .bind(id)
        .bind(iid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((
        Status::Created,
        Json(json!({"incident_id": iid, "alert_id": id, "severity": sev})),
    ))
}
