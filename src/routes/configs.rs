//! Configuration versioning, comparison and restore.
use crate::auth::*;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{get, post, State};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use similar::{ChangeTag, TextDiff};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

const MAX_CONFIG_BYTES: usize = 1_000_000;

#[derive(Serialize, sqlx::FromRow)]
pub struct ConfigMeta {
    id: Uuid,
    device_id: Uuid,
    version: i32,
    checksum: String,
    comment: Option<String>,
    author_id: Uuid,
    author_name: String,
    change_request_id: Option<Uuid>,
    size_bytes: i32,
    line_count: i32,
    created_at: DateTime<Utc>,
}
const META_SELECT: &str = "SELECT c.id,c.device_id,c.version,c.checksum,c.comment,c.author_id,u.full_name AS author_name,c.change_request_id,octet_length(c.content) AS size_bytes,(length(c.content)-length(replace(c.content,E'\\n','')) + 1)::int AS line_count,c.created_at FROM config_versions c JOIN users u ON u.id=c.author_id";

#[derive(Serialize, sqlx::FromRow)]
pub struct ConfigFull {
    id: Uuid,
    device_id: Uuid,
    version: i32,
    checksum: String,
    comment: Option<String>,
    author_id: Uuid,
    change_request_id: Option<Uuid>,
    content: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct NewConfig {
    content: String,
    comment: Option<String>,
    change_request_id: Option<Uuid>,
}

fn checksum(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}

async fn ensure_device(conn: &mut PgConnection, org: Uuid, id: Uuid) -> Result<(), ApiError> {
    let r: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .fetch_optional(conn)
        .await?;
    r.map(|_| ()).ok_or_else(|| ApiError::not_found("Device"))
}

/// Appends a new immutable version. The device row is locked so concurrent writers get distinct, gap-free numbers.
async fn append_version(
    tx: &mut PgConnection,
    user: &AuthUser,
    org: Uuid,
    device: Uuid,
    content: &str,
    comment: Option<&str>,
    cr: Option<Uuid>,
    action: &str,
) -> Result<ConfigFull, ApiError> {
    sqlx::query("SELECT id FROM devices WHERE id=$1 AND org_id=$2 FOR UPDATE")
        .bind(device)
        .bind(org)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("Device"))?;
    if let Some(cr) = cr {
        let ok: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM change_requests WHERE id=$1 AND org_id=$2")
                .bind(cr)
                .bind(org)
                .fetch_optional(&mut *tx)
                .await?;
        ok.ok_or_else(|| {
            ApiError::field(
                "change_request_id",
                "change request does not exist in this organization",
            )
        })?;
    }
    let latest: Option<(i32, String)> = sqlx::query_as("SELECT version, checksum FROM config_versions WHERE device_id=$1 ORDER BY version DESC LIMIT 1").bind(device).fetch_optional(&mut *tx).await?;
    let sum = checksum(content);
    if let Some((v, s)) = &latest {
        if *s == sum {
            return Err(ApiError::conflict(
                "config_unchanged",
                format!("Content is identical to the latest version (v{v}); nothing to record"),
            ));
        }
    }
    let next = latest.map(|l| l.0 + 1).unwrap_or(1);
    let row: ConfigFull = sqlx::query_as("INSERT INTO config_versions (id,org_id,device_id,version,content,checksum,comment,author_id,change_request_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id,device_id,version,checksum,comment,author_id,change_request_id,content,created_at")
        .bind(Uuid::new_v4()).bind(org).bind(device).bind(next).bind(content).bind(&sum).bind(comment).bind(user.id).bind(cr).fetch_one(&mut *tx).await?;
    audit(
        &mut *tx,
        user,
        Some(org),
        action,
        "device",
        device,
        json!({"version": next, "checksum": sum, "change_request_id": cr}),
    )
    .await?;
    Ok(row)
}

#[post("/devices/<id>/configs", data = "<body>")]
pub async fn create_config(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<NewConfig>,
) -> Created<ConfigFull> {
    user.require(Perm::WriteConfig)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    if body.content.trim().is_empty() {
        v.err("content", "must not be empty");
    }
    if body.content.len() > MAX_CONFIG_BYTES {
        v.err("content", "must be at most 1 MB");
    }
    v.opt_text("comment", &body.comment, 500);
    v.finish()?;
    let mut tx = pool.begin().await?;
    let row = append_version(
        &mut tx,
        &user,
        org,
        id,
        &body.content,
        body.comment.as_deref(),
        body.change_request_id,
        "config.version_created",
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(row)))
}

#[get("/devices/<id>/configs?<page>&<per_page>")]
pub async fn list_configs(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    page: Option<i64>,
    per_page: Option<i64>,
) -> ApiResult<Page<ConfigMeta>> {
    let org = user.org_id()?;
    ensure_device(&mut *pool.acquire().await?, org, id).await?;
    let (page, per_page, offset) = paging(page, per_page);
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM config_versions WHERE device_id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_one(pool.inner())
            .await?;
    let items = sqlx::query_as(&format!("{META_SELECT} WHERE c.device_id=$1 AND c.org_id=$2 ORDER BY c.version DESC LIMIT $3 OFFSET $4")).bind(id).bind(org).bind(per_page).bind(offset).fetch_all(pool.inner()).await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

async fn load_version(
    pool: &PgPool,
    org: Uuid,
    device: Uuid,
    version: Option<i32>,
) -> Result<ConfigFull, ApiError> {
    let sql = "SELECT id,device_id,version,checksum,comment,author_id,change_request_id,content,created_at FROM config_versions WHERE device_id=$1 AND org_id=$2 AND ($3::int IS NULL OR version=$3) ORDER BY version DESC LIMIT 1";
    sqlx::query_as(sql)
        .bind(device)
        .bind(org)
        .bind(version)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("Configuration version"))
}

fn visible(user: &AuthUser, mut c: ConfigFull) -> ConfigFull {
    if !user.role.can(Perm::ViewSecrets) {
        c.content = redact_config(&c.content);
    }
    c
}

#[get("/devices/<id>/configs/latest", rank = 1)]
pub async fn latest_config(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
) -> ApiResult<ConfigFull> {
    let org = user.org_id()?;
    Ok(Json(visible(
        &user,
        load_version(pool, org, id, None).await?,
    )))
}

#[get("/devices/<id>/configs/<version>", rank = 3)]
pub async fn get_config(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    version: i32,
) -> ApiResult<ConfigFull> {
    let org = user.org_id()?;
    Ok(Json(visible(
        &user,
        load_version(pool, org, id, Some(version)).await?,
    )))
}

/// Compare two versions. Defaults: `to` = latest, `from` = the version before `to`.
#[get("/devices/<id>/configs/diff?<from>&<to>", rank = 2)]
pub async fn diff_configs(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    from: Option<i32>,
    to: Option<i32>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let b = visible(&user, load_version(pool, org, id, to).await?);
    let from_v = match from {
        Some(f) => f,
        None if b.version > 1 => b.version - 1,
        None => {
            return Err(ApiError::conflict(
                "no_previous_version",
                "There is no earlier version to compare against",
            ))
        }
    };
    let a = visible(&user, load_version(pool, org, id, Some(from_v)).await?);
    let diff = TextDiff::from_lines(&a.content, &b.content);
    let (mut added, mut removed, mut unchanged) = (0, 0, 0);
    let mut changes = Vec::new();
    for ch in diff.iter_all_changes() {
        match ch.tag() {
            ChangeTag::Insert => {
                added += 1;
                changes.push(json!({"type": "added", "old_line": null, "new_line": ch.new_index().map(|i| i + 1), "text": ch.value().trim_end_matches('\n')}));
            }
            ChangeTag::Delete => {
                removed += 1;
                changes.push(json!({"type": "removed", "old_line": ch.old_index().map(|i| i + 1), "new_line": null, "text": ch.value().trim_end_matches('\n')}));
            }
            ChangeTag::Equal => unchanged += 1,
        }
    }
    let unified = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("v{}", a.version), &format!("v{}", b.version))
        .to_string();
    Ok(Json(json!({
        "device_id": id, "from_version": a.version, "to_version": b.version, "identical": a.checksum == b.checksum,
        "stats": {"added": added, "removed": removed, "unchanged": unchanged}, "changes": changes, "unified": unified,
        "redacted": !user.role.can(Perm::ViewSecrets),
    })))
}

/// Rollback helper: records an old version's content as a brand-new latest version (history is never rewritten).
#[post("/devices/<id>/configs/<version>/restore")]
pub async fn restore_config(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    version: i32,
) -> Created<ConfigFull> {
    user.require(Perm::WriteConfig)?;
    let org = user.org_id()?;
    let old = load_version(pool, org, id, Some(version)).await?;
    let mut tx = pool.begin().await?;
    let row = append_version(
        &mut tx,
        &user,
        org,
        id,
        &old.content,
        Some(&format!("Restore of v{version}")),
        None,
        "config.version_restored",
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(row)))
}
