//! Network documentation and the audit trail.
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{delete, get, patch, post, State};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Serialize, sqlx::FromRow)]
pub struct Doc {
    id: Uuid,
    title: String,
    category: String,
    content: String,
    site_id: Option<Uuid>,
    device_id: Option<Uuid>,
    author_id: Uuid,
    version: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}
const DOC_COLS: &str =
    "id,title,category,content,site_id,device_id,author_id,version,created_at,updated_at";
const CATEGORIES: [&str; 6] = [
    "general",
    "runbook",
    "topology",
    "policy",
    "vendor",
    "postmortem",
];

#[derive(Deserialize)]
pub struct DocReq {
    title: Option<String>,
    category: Option<String>,
    content: Option<String>,
    site_id: Option<Uuid>,
    device_id: Option<Uuid>,
    expected_version: Option<i32>,
}

fn validate_doc(b: &DocReq, creating: bool) -> Result<(), ApiError> {
    let mut v = Validator::new();
    match (&b.title, creating) {
        (Some(t), _) => v.text("title", t, 2, 200),
        (None, true) => v.err("title", "is required"),
        _ => {}
    }
    match (&b.content, creating) {
        (Some(c), _) => {
            if c.len() > 200_000 {
                v.err("content", "must be at most 200 KB");
            }
        }
        (None, true) => v.err("content", "is required"),
        _ => {}
    }
    if let Some(c) = &b.category {
        v.one_of("category", c, &CATEGORIES);
    }
    v.finish()
}

async fn check_refs(conn: &mut sqlx::PgConnection, org: Uuid, b: &DocReq) -> Result<(), ApiError> {
    if let Some(s) = b.site_id {
        let r: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM sites WHERE id=$1 AND org_id=$2")
            .bind(s)
            .bind(org)
            .fetch_optional(&mut *conn)
            .await?;
        r.ok_or_else(|| ApiError::field("site_id", "site does not exist in this organization"))?;
    }
    if let Some(d) = b.device_id {
        let r: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
            .bind(d)
            .bind(org)
            .fetch_optional(&mut *conn)
            .await?;
        r.ok_or_else(|| {
            ApiError::field("device_id", "device does not exist in this organization")
        })?;
    }
    Ok(())
}

#[post("/documents", data = "<body>")]
pub async fn create_doc(pool: &State<PgPool>, user: AuthUser, body: Json<DocReq>) -> Created<Doc> {
    user.require(Perm::WriteDocs)?;
    let org = user.org_id()?;
    validate_doc(&body, true)?;
    let mut tx = pool.begin().await?;
    check_refs(&mut tx, org, &body).await?;
    let d: Doc = sqlx::query_as(&format!("INSERT INTO documents (id,org_id,title,category,content,site_id,device_id,author_id) VALUES ($1,$2,$3,COALESCE($4,'general'),$5,$6,$7,$8) RETURNING {DOC_COLS}"))
        .bind(Uuid::new_v4()).bind(org).bind(body.title.as_deref().map(str::trim)).bind(&body.category).bind(&body.content).bind(body.site_id).bind(body.device_id).bind(user.id).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "document.created",
        "document",
        d.id,
        json!({"title": d.title, "category": d.category}),
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(d)))
}

#[get("/documents?<page>&<per_page>&<category>&<site_id>&<device_id>&<q>")]
pub async fn list_docs(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    category: Option<String>,
    site_id: Option<Uuid>,
    device_id: Option<Uuid>,
    q: Option<String>,
) -> ApiResult<Page<Doc>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let w = "WHERE org_id=$1 AND ($2::text IS NULL OR category=$2) AND ($3::uuid IS NULL OR site_id=$3) AND ($4::uuid IS NULL OR device_id=$4) AND ($5::text IS NULL OR title ILIKE $5 OR content ILIKE $5)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM documents {w}"))
        .bind(org)
        .bind(&category)
        .bind(site_id)
        .bind(device_id)
        .bind(&like)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT {DOC_COLS} FROM documents {w} ORDER BY updated_at DESC LIMIT $6 OFFSET $7"
    ))
    .bind(org)
    .bind(&category)
    .bind(site_id)
    .bind(device_id)
    .bind(&like)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/documents/<id>")]
pub async fn get_doc(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Doc> {
    let org = user.org_id()?;
    sqlx::query_as(&format!(
        "SELECT {DOC_COLS} FROM documents WHERE id=$1 AND org_id=$2"
    ))
    .bind(id)
    .bind(org)
    .fetch_optional(pool.inner())
    .await?
    .map(Json)
    .ok_or_else(|| ApiError::not_found("Document"))
}

#[patch("/documents/<id>", data = "<body>")]
pub async fn update_doc(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<DocReq>,
) -> ApiResult<Doc> {
    user.require(Perm::WriteDocs)?;
    let org = user.org_id()?;
    validate_doc(&body, false)?;
    let mut tx = pool.begin().await?;
    check_refs(&mut tx, org, &body).await?;
    let ver: i32 =
        sqlx::query_scalar("SELECT version FROM documents WHERE id=$1 AND org_id=$2 FOR UPDATE")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::not_found("Document"))?;
    if matches!(body.expected_version, Some(e) if e != ver) {
        return Err(ApiError::conflict(
            "version_conflict",
            format!("Document was modified by someone else (current version {ver})"),
        ));
    }
    let d: Doc = sqlx::query_as(&format!("UPDATE documents SET title=COALESCE($3,title),category=COALESCE($4,category),content=COALESCE($5,content),site_id=COALESCE($6,site_id),device_id=COALESCE($7,device_id),version=version+1,updated_at=now() WHERE id=$1 AND org_id=$2 RETURNING {DOC_COLS}"))
        .bind(id).bind(org).bind(body.title.as_deref().map(str::trim)).bind(&body.category).bind(&body.content).bind(body.site_id).bind(body.device_id).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "document.updated",
        "document",
        id,
        json!({"version": d.version}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(d))
}

#[delete("/documents/<id>")]
pub async fn delete_doc(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::WriteDocs)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("DELETE FROM documents WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Document"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "document.deleted",
        "document",
        id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": true})))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AuditRow {
    id: i64,
    org_id: Option<Uuid>,
    actor_id: Option<Uuid>,
    actor_email: Option<String>,
    action: String,
    entity_type: String,
    entity_id: Option<String>,
    details: Value,
    created_at: DateTime<Utc>,
}

#[allow(clippy::too_many_arguments)]
#[get("/audit-logs?<page>&<per_page>&<entity_type>&<entity_id>&<action>&<actor_id>&<from>&<to>")]
pub async fn list_audit(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    entity_type: Option<String>,
    entity_id: Option<String>,
    action: Option<String>,
    actor_id: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
) -> ApiResult<Page<AuditRow>> {
    user.require(Perm::ReadAudit)?;
    // org-bound users only ever see their own organization; a platform admin without a context sees everything.
    let org = user.org;
    let (page, per_page, offset) = paging(page, per_page);
    let (from, to) = (parse_ts("from", &from)?, parse_ts("to", &to)?);
    let action_like = action.as_ref().map(|a| format!("{a}%"));
    let w = "WHERE ($1::uuid IS NULL OR org_id=$1) AND ($2::text IS NULL OR entity_type=$2) AND ($3::text IS NULL OR entity_id=$3) AND ($4::text IS NULL OR action LIKE $4) AND ($5::uuid IS NULL OR actor_id=$5) AND ($6::timestamptz IS NULL OR created_at>=$6) AND ($7::timestamptz IS NULL OR created_at<=$7)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM audit_logs {w}"))
        .bind(org)
        .bind(&entity_type)
        .bind(&entity_id)
        .bind(&action_like)
        .bind(actor_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!("SELECT id,org_id,actor_id,actor_email,action,entity_type,entity_id,details,created_at FROM audit_logs {w} ORDER BY id DESC LIMIT $8 OFFSET $9")).bind(org).bind(&entity_type).bind(&entity_id).bind(&action_like).bind(actor_id).bind(from).bind(to).bind(per_page).bind(offset).fetch_all(pool.inner()).await?;
    Ok(Json(page_of(items, total, page, per_page)))
}
