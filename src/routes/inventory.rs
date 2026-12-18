//! Sites, devices, credentials, links and topology.
use crate::auth::*;
use crate::config::AppConfig;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{delete, get, patch, post, put, State};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

// ---------------- sites ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Site {
    id: Uuid,
    org_id: Uuid,
    name: String,
    code: String,
    site_type: String,
    address: Option<String>,
    city: Option<String>,
    country: Option<String>,
    timezone: String,
    created_at: DateTime<Utc>,
    device_count: i64,
}
const SITE_SELECT: &str = "SELECT s.id,s.org_id,s.name,s.code,s.site_type,s.address,s.city,s.country,s.timezone,s.created_at,(SELECT count(*) FROM devices d WHERE d.site_id=s.id) AS device_count FROM sites s";
const SITE_TYPES: [&str; 5] = [
    "headquarters",
    "datacenter",
    "branch",
    "colocation",
    "remote",
];

#[derive(Deserialize)]
pub struct SiteReq {
    name: String,
    code: String,
    site_type: Option<String>,
    address: Option<String>,
    city: Option<String>,
    country: Option<String>,
    timezone: Option<String>,
}

fn validate_site(b: &SiteReq) -> Result<(), ApiError> {
    let mut v = Validator::new();
    v.text("name", &b.name, 1, 120);
    if !(2..=16).contains(&b.code.len())
        || !b
            .code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
    {
        v.err("code", "must be 2-16 chars: A-Z, 0-9, hyphen");
    }
    if let Some(t) = &b.site_type {
        v.one_of("site_type", t, &SITE_TYPES);
    }
    v.opt_text("address", &b.address, 300);
    v.opt_text("city", &b.city, 100);
    v.opt_text("country", &b.country, 100);
    v.opt_text("timezone", &b.timezone, 64);
    v.finish()
}

#[post("/sites", data = "<body>")]
pub async fn create_site(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<SiteReq>,
) -> Created<Site> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    validate_site(&body)?;
    let mut tx = pool.begin().await?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO sites (id,org_id,name,code,site_type,address,city,country,timezone) VALUES ($1,$2,$3,$4,COALESCE($5,'branch'),$6,$7,$8,COALESCE($9,'UTC'))")
        .bind(id).bind(org).bind(body.name.trim()).bind(&body.code).bind(&body.site_type).bind(&body.address).bind(&body.city).bind(&body.country).bind(&body.timezone).execute(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "site.created",
        "site",
        id,
        json!({"code": body.code, "name": body.name}),
    )
    .await?;
    let site: Site = sqlx::query_as(&format!("{SITE_SELECT} WHERE s.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(site)))
}

#[get("/sites?<page>&<per_page>&<q>&<site_type>")]
pub async fn list_sites(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    q: Option<String>,
    site_type: Option<String>,
) -> ApiResult<Page<Site>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let w = "WHERE s.org_id=$1 AND ($2::text IS NULL OR s.name ILIKE $2 OR s.code ILIKE $2 OR s.city ILIKE $2) AND ($3::text IS NULL OR s.site_type=$3)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM sites s {w}"))
        .bind(org)
        .bind(&like)
        .bind(&site_type)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{SITE_SELECT} {w} ORDER BY s.name LIMIT $4 OFFSET $5"
    ))
    .bind(org)
    .bind(&like)
    .bind(&site_type)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/sites/<id>")]
pub async fn get_site(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Site> {
    let org = user.org_id()?;
    sqlx::query_as(&format!("{SITE_SELECT} WHERE s.id=$1 AND s.org_id=$2"))
        .bind(id)
        .bind(org)
        .fetch_optional(pool.inner())
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Site"))
}

#[patch("/sites/<id>", data = "<body>")]
pub async fn update_site(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<SiteReq>,
) -> ApiResult<Site> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    validate_site(&body)?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("UPDATE sites SET name=$3,code=$4,site_type=COALESCE($5,site_type),address=$6,city=$7,country=$8,timezone=COALESCE($9,timezone) WHERE id=$1 AND org_id=$2")
        .bind(id).bind(org).bind(body.name.trim()).bind(&body.code).bind(&body.site_type).bind(&body.address).bind(&body.city).bind(&body.country).bind(&body.timezone).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Site"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "site.updated",
        "site",
        id,
        json!({"code": body.code}),
    )
    .await?;
    let site: Site = sqlx::query_as(&format!("{SITE_SELECT} WHERE s.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(site))
}

#[delete("/sites/<id>")]
pub async fn delete_site(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let devices: i64 =
        sqlx::query_scalar("SELECT count(*) FROM devices WHERE site_id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_one(&mut *tx)
            .await?;
    if devices > 0 {
        return Err(ApiError::conflict(
            "site_not_empty",
            format!("Site still has {devices} device(s); move or remove them first"),
        ));
    }
    let n = sqlx::query("DELETE FROM sites WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Site"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "site.deleted",
        "site",
        id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": true})))
}

// ---------------- devices ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Device {
    pub id: Uuid,
    pub org_id: Uuid,
    pub site_id: Uuid,
    pub site_name: String,
    pub name: String,
    pub hostname: Option<String>,
    pub device_type: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub serial_number: Option<String>,
    pub mgmt_ip: Option<String>,
    pub os_version: Option<String>,
    pub status: String,
    pub criticality: String,
    pub has_credentials: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
pub const DEVICE_SELECT: &str = "SELECT d.id,d.org_id,d.site_id,s.name AS site_name,d.name,d.hostname,d.device_type,d.vendor,d.model,d.serial_number,host(d.mgmt_ip) AS mgmt_ip,d.os_version,d.status,d.criticality,EXISTS(SELECT 1 FROM device_credentials c WHERE c.device_id=d.id) AS has_credentials,d.created_at,d.updated_at FROM devices d JOIN sites s ON s.id=d.site_id";
const DEVICE_TYPES: [&str; 6] = [
    "router",
    "switch",
    "firewall",
    "server",
    "access_point",
    "load_balancer",
];
const DEVICE_STATUS: [&str; 4] = ["active", "maintenance", "offline", "decommissioned"];
const CRITICALITY: [&str; 4] = ["low", "medium", "high", "critical"];

#[derive(Deserialize)]
pub struct DeviceReq {
    site_id: Option<Uuid>,
    name: Option<String>,
    hostname: Option<String>,
    device_type: Option<String>,
    vendor: Option<String>,
    model: Option<String>,
    serial_number: Option<String>,
    mgmt_ip: Option<String>,
    os_version: Option<String>,
    status: Option<String>,
    criticality: Option<String>,
}

fn validate_device(b: &DeviceReq, creating: bool) -> Result<(), ApiError> {
    let mut v = Validator::new();
    if creating {
        if b.site_id.is_none() {
            v.err("site_id", "is required");
        }
        match &b.name {
            Some(n) => v.text("name", n, 1, 120),
            None => v.err("name", "is required"),
        }
        match &b.device_type {
            Some(t) => v.one_of("device_type", t, &DEVICE_TYPES),
            None => v.err("device_type", "is required"),
        }
    } else {
        if let Some(n) = &b.name {
            v.text("name", n, 1, 120);
        }
        if let Some(t) = &b.device_type {
            v.one_of("device_type", t, &DEVICE_TYPES);
        }
    }
    if let Some(s) = &b.status {
        v.one_of("status", s, &DEVICE_STATUS);
    }
    if let Some(c) = &b.criticality {
        v.one_of("criticality", c, &CRITICALITY);
    }
    if let Some(ip) = &b.mgmt_ip {
        v.ip("mgmt_ip", ip);
    }
    for (f, val) in [
        ("hostname", &b.hostname),
        ("vendor", &b.vendor),
        ("model", &b.model),
        ("serial_number", &b.serial_number),
        ("os_version", &b.os_version),
    ] {
        v.opt_text(f, val, 120);
    }
    v.finish()
}

pub async fn ensure_site(conn: &mut PgConnection, org: Uuid, site: Uuid) -> Result<(), ApiError> {
    let ok: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM sites WHERE id=$1 AND org_id=$2")
        .bind(site)
        .bind(org)
        .fetch_optional(conn)
        .await?;
    ok.map(|_| ())
        .ok_or_else(|| ApiError::field("site_id", "site does not exist in this organization"))
}

/// Verifies every id belongs to the organization; returns them de-duplicated.
pub async fn ensure_devices(
    conn: &mut PgConnection,
    org: Uuid,
    ids: &[Uuid],
) -> Result<Vec<Uuid>, ApiError> {
    let uniq: Vec<Uuid> = ids
        .iter()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let found: i64 =
        sqlx::query_scalar("SELECT count(*) FROM devices WHERE org_id=$1 AND id = ANY($2)")
            .bind(org)
            .bind(&uniq)
            .fetch_one(conn)
            .await?;
    if found as usize != uniq.len() {
        return Err(ApiError::field(
            "device_ids",
            "one or more devices do not exist in this organization",
        ));
    }
    Ok(uniq)
}

#[post("/devices", data = "<body>")]
pub async fn create_device(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<DeviceReq>,
) -> Created<Device> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    validate_device(&body, true)?;
    let mut tx = pool.begin().await?;
    ensure_site(&mut tx, org, body.site_id.unwrap()).await?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO devices (id,org_id,site_id,name,hostname,device_type,vendor,model,serial_number,mgmt_ip,os_version,status,criticality) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10::text::inet,$11,COALESCE($12,'active'),COALESCE($13,'medium'))")
        .bind(id).bind(org).bind(body.site_id).bind(body.name.as_deref().map(str::trim)).bind(&body.hostname).bind(&body.device_type).bind(&body.vendor).bind(&body.model).bind(&body.serial_number).bind(&body.mgmt_ip).bind(&body.os_version).bind(&body.status).bind(&body.criticality)
        .execute(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "device.created",
        "device",
        id,
        json!({"name": body.name, "device_type": body.device_type, "site_id": body.site_id}),
    )
    .await?;
    let d: Device = sqlx::query_as(&format!("{DEVICE_SELECT} WHERE d.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(d)))
}

#[allow(clippy::too_many_arguments)]
#[get("/devices?<page>&<per_page>&<site_id>&<device_type>&<status>&<criticality>&<q>")]
pub async fn list_devices(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    site_id: Option<Uuid>,
    device_type: Option<String>,
    status: Option<String>,
    criticality: Option<String>,
    q: Option<String>,
) -> ApiResult<Page<Device>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let w = "WHERE d.org_id=$1 AND ($2::uuid IS NULL OR d.site_id=$2) AND ($3::text IS NULL OR d.device_type=$3) AND ($4::text IS NULL OR d.status=$4) AND ($5::text IS NULL OR d.criticality=$5) AND ($6::text IS NULL OR d.name ILIKE $6 OR d.hostname ILIKE $6 OR host(d.mgmt_ip) ILIKE $6 OR d.serial_number ILIKE $6)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM devices d {w}"))
        .bind(org)
        .bind(site_id)
        .bind(&device_type)
        .bind(&status)
        .bind(&criticality)
        .bind(&like)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{DEVICE_SELECT} {w} ORDER BY d.name LIMIT $7 OFFSET $8"
    ))
    .bind(org)
    .bind(site_id)
    .bind(&device_type)
    .bind(&status)
    .bind(&criticality)
    .bind(&like)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/devices/<id>")]
pub async fn get_device(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Device> {
    let org = user.org_id()?;
    sqlx::query_as(&format!("{DEVICE_SELECT} WHERE d.id=$1 AND d.org_id=$2"))
        .bind(id)
        .bind(org)
        .fetch_optional(pool.inner())
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Device"))
}

#[patch("/devices/<id>", data = "<body>")]
pub async fn update_device(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<DeviceReq>,
) -> ApiResult<Device> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    validate_device(&body, false)?;
    let mut tx = pool.begin().await?;
    if let Some(s) = body.site_id {
        ensure_site(&mut tx, org, s).await?;
    }
    let n = sqlx::query("UPDATE devices SET site_id=COALESCE($3,site_id),name=COALESCE($4,name),hostname=COALESCE($5,hostname),device_type=COALESCE($6,device_type),vendor=COALESCE($7,vendor),model=COALESCE($8,model),serial_number=COALESCE($9,serial_number),mgmt_ip=COALESCE($10::text::inet,mgmt_ip),os_version=COALESCE($11,os_version),status=COALESCE($12,status),criticality=COALESCE($13,criticality),updated_at=now() WHERE id=$1 AND org_id=$2")
        .bind(id).bind(org).bind(body.site_id).bind(body.name.as_deref().map(str::trim)).bind(&body.hostname).bind(&body.device_type).bind(&body.vendor).bind(&body.model).bind(&body.serial_number).bind(&body.mgmt_ip).bind(&body.os_version).bind(&body.status).bind(&body.criticality)
        .execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Device"));
    }
    audit(&mut tx, &user, Some(org), "device.updated", "device", id, json!({"status": body.status, "site_id": body.site_id, "os_version": body.os_version, "name": body.name})).await?;
    let d: Device = sqlx::query_as(&format!("{DEVICE_SELECT} WHERE d.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(d))
}

#[delete("/devices/<id>")]
pub async fn delete_device(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let st: Option<(String,)> =
        sqlx::query_as("SELECT status FROM devices WHERE id=$1 AND org_id=$2 FOR UPDATE")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?;
    let st = st.ok_or_else(|| ApiError::not_found("Device"))?.0;
    if st != "decommissioned" {
        return Err(ApiError::conflict(
            "device_not_decommissioned",
            "Only decommissioned devices can be deleted; set status to 'decommissioned' first",
        ));
    }
    sqlx::query("DELETE FROM devices WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "device.deleted",
        "device",
        id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": true})))
}

// ---------------- credentials (write-only secret) ----------------

#[derive(Deserialize)]
pub struct CredReq {
    username: String,
    secret: String,
}

#[put("/devices/<id>/credentials", data = "<body>")]
pub async fn put_credentials(
    pool: &State<PgPool>,
    cfg: &State<AppConfig>,
    user: AuthUser,
    id: Uuid,
    body: Json<CredReq>,
) -> ApiResult<Value> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("username", &body.username, 1, 120);
    v.text("secret", &body.secret, 1, 500);
    v.finish()?;
    let enc = encrypt_secret(&cfg.credential_key, &body.secret)?;
    let mut tx = pool.begin().await?;
    let exists: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?;
    exists.ok_or_else(|| ApiError::not_found("Device"))?;
    sqlx::query("INSERT INTO device_credentials (device_id,username,secret_enc) VALUES ($1,$2,$3) ON CONFLICT (device_id) DO UPDATE SET username=EXCLUDED.username, secret_enc=EXCLUDED.secret_enc, updated_at=now()")
        .bind(id).bind(body.username.trim()).bind(enc).execute(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "device.credentials_updated",
        "device",
        id,
        json!({"username": body.username}),
    )
    .await?; // never the secret
    tx.commit().await?;
    Ok(Json(
        json!({"device_id": id, "username": body.username.trim(), "has_secret": true}),
    ))
}

#[get("/devices/<id>/credentials")]
pub async fn get_credentials(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::ViewSecrets)?;
    let org = user.org_id()?;
    let row: Option<(String, DateTime<Utc>)> = sqlx::query_as("SELECT c.username,c.updated_at FROM device_credentials c JOIN devices d ON d.id=c.device_id WHERE c.device_id=$1 AND d.org_id=$2").bind(id).bind(org).fetch_optional(pool.inner()).await?;
    let (username, updated_at) = row.ok_or_else(|| ApiError::not_found("Credentials"))?;
    // The secret is deliberately never returned by the API.
    Ok(Json(
        json!({"device_id": id, "username": username, "has_secret": true, "updated_at": updated_at}),
    ))
}

// ---------------- links & topology ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Link {
    id: Uuid,
    device_a_id: Uuid,
    device_a_name: String,
    device_b_id: Uuid,
    device_b_name: String,
    a_interface: String,
    b_interface: String,
    link_type: String,
    bandwidth_mbps: Option<i32>,
    status: String,
    created_at: DateTime<Utc>,
}
const LINK_SELECT: &str = "SELECT l.id,l.device_a_id,da.name AS device_a_name,l.device_b_id,db.name AS device_b_name,l.a_interface,l.b_interface,l.link_type,l.bandwidth_mbps,l.status,l.created_at FROM links l JOIN devices da ON da.id=l.device_a_id JOIN devices db ON db.id=l.device_b_id";
const LINK_TYPES: [&str; 5] = ["ethernet", "fiber", "wan", "vpn", "wireless"];
const LINK_STATUS: [&str; 3] = ["up", "down", "degraded"];

#[derive(Deserialize)]
pub struct LinkReq {
    device_a_id: Uuid,
    device_b_id: Uuid,
    a_interface: String,
    b_interface: String,
    link_type: Option<String>,
    bandwidth_mbps: Option<i32>,
    status: Option<String>,
}

#[post("/links", data = "<body>")]
pub async fn create_link(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<LinkReq>,
) -> Created<Link> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.text("a_interface", &body.a_interface, 1, 64);
    v.text("b_interface", &body.b_interface, 1, 64);
    if body.device_a_id == body.device_b_id {
        v.err("device_b_id", "a link must connect two different devices");
    }
    if let Some(t) = &body.link_type {
        v.one_of("link_type", t, &LINK_TYPES);
    }
    if let Some(s) = &body.status {
        v.one_of("status", s, &LINK_STATUS);
    }
    if matches!(body.bandwidth_mbps, Some(b) if b <= 0) {
        v.err("bandwidth_mbps", "must be positive");
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    ensure_devices(&mut tx, org, &[body.device_a_id, body.device_b_id]).await?;
    // Reject a duplicate cable between the same pair of devices regardless of direction.
    let dup: i64 = sqlx::query_scalar("SELECT count(*) FROM links WHERE org_id=$1 AND ((device_a_id=$2 AND device_b_id=$3 AND a_interface=$4 AND b_interface=$5) OR (device_a_id=$3 AND device_b_id=$2 AND a_interface=$5 AND b_interface=$4))")
        .bind(org).bind(body.device_a_id).bind(body.device_b_id).bind(&body.a_interface).bind(&body.b_interface).fetch_one(&mut *tx).await?;
    if dup > 0 {
        return Err(ApiError::conflict(
            "duplicate_link",
            "This link already exists",
        ));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO links (id,org_id,device_a_id,device_b_id,a_interface,b_interface,link_type,bandwidth_mbps,status) VALUES ($1,$2,$3,$4,$5,$6,COALESCE($7,'ethernet'),$8,COALESCE($9,'up'))")
        .bind(id).bind(org).bind(body.device_a_id).bind(body.device_b_id).bind(body.a_interface.trim()).bind(body.b_interface.trim()).bind(&body.link_type).bind(body.bandwidth_mbps).bind(&body.status).execute(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "link.created",
        "link",
        id,
        json!({"a": body.device_a_id, "b": body.device_b_id}),
    )
    .await?;
    let l: Link = sqlx::query_as(&format!("{LINK_SELECT} WHERE l.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(l)))
}

#[get("/links?<page>&<per_page>&<device_id>&<status>")]
pub async fn list_links(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    device_id: Option<Uuid>,
    status: Option<String>,
) -> ApiResult<Page<Link>> {
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let w = "WHERE l.org_id=$1 AND ($2::uuid IS NULL OR l.device_a_id=$2 OR l.device_b_id=$2) AND ($3::text IS NULL OR l.status=$3)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM links l {w}"))
        .bind(org)
        .bind(device_id)
        .bind(&status)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "{LINK_SELECT} {w} ORDER BY da.name, l.a_interface LIMIT $4 OFFSET $5"
    ))
    .bind(org)
    .bind(device_id)
    .bind(&status)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[derive(Deserialize)]
pub struct LinkPatch {
    status: Option<String>,
    bandwidth_mbps: Option<i32>,
    link_type: Option<String>,
}

#[patch("/links/<id>", data = "<body>")]
pub async fn update_link(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<LinkPatch>,
) -> ApiResult<Link> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    if let Some(s) = &body.status {
        v.one_of("status", s, &LINK_STATUS);
    }
    if let Some(t) = &body.link_type {
        v.one_of("link_type", t, &LINK_TYPES);
    }
    if matches!(body.bandwidth_mbps, Some(b) if b <= 0) {
        v.err("bandwidth_mbps", "must be positive");
    }
    v.finish()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("UPDATE links SET status=COALESCE($3,status),bandwidth_mbps=COALESCE($4,bandwidth_mbps),link_type=COALESCE($5,link_type) WHERE id=$1 AND org_id=$2").bind(id).bind(org).bind(&body.status).bind(body.bandwidth_mbps).bind(&body.link_type).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Link"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "link.updated",
        "link",
        id,
        json!({"status": body.status}),
    )
    .await?;
    let l: Link = sqlx::query_as(&format!("{LINK_SELECT} WHERE l.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(l))
}

#[delete("/links/<id>")]
pub async fn delete_link(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    user.require(Perm::WriteInventory)?;
    let org = user.org_id()?;
    let mut tx = pool.begin().await?;
    let n = sqlx::query("DELETE FROM links WHERE id=$1 AND org_id=$2")
        .bind(id)
        .bind(org)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("Link"));
    }
    audit(
        &mut tx,
        &user,
        Some(org),
        "link.deleted",
        "link",
        id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": true})))
}

#[derive(Serialize, sqlx::FromRow)]
struct Node {
    id: Uuid,
    name: String,
    device_type: String,
    status: String,
    criticality: String,
    site_id: Uuid,
}
#[derive(Serialize, sqlx::FromRow)]
struct Edge {
    id: Uuid,
    source: Uuid,
    target: Uuid,
    a_interface: String,
    b_interface: String,
    link_type: String,
    bandwidth_mbps: Option<i32>,
    status: String,
}

/// Graph payload (nodes + edges) for the topology view; optionally limited to one site.
#[get("/topology?<site_id>")]
pub async fn topology(
    pool: &State<PgPool>,
    user: AuthUser,
    site_id: Option<Uuid>,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let nodes: Vec<Node> = sqlx::query_as("SELECT id,name,device_type,status,criticality,site_id FROM devices WHERE org_id=$1 AND ($2::uuid IS NULL OR site_id=$2) ORDER BY name").bind(org).bind(site_id).fetch_all(pool.inner()).await?;
    let ids: Vec<Uuid> = nodes.iter().map(|n| n.id).collect();
    let edges: Vec<Edge> = sqlx::query_as("SELECT id,device_a_id AS source,device_b_id AS target,a_interface,b_interface,link_type,bandwidth_mbps,status FROM links WHERE org_id=$1 AND device_a_id = ANY($2) AND device_b_id = ANY($2)").bind(org).bind(&ids).fetch_all(pool.inner()).await?;
    Ok(Json(json!({"nodes": nodes, "edges": edges})))
}

#[derive(Serialize, sqlx::FromRow)]
struct Neighbor {
    link_id: Uuid,
    local_interface: String,
    remote_interface: String,
    link_status: String,
    neighbor_id: Uuid,
    neighbor_name: String,
    neighbor_type: String,
    neighbor_status: String,
}

#[get("/devices/<id>/neighbors")]
pub async fn neighbors(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<Value> {
    let org = user.org_id()?;
    let exists: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM devices WHERE id=$1 AND org_id=$2")
            .bind(id)
            .bind(org)
            .fetch_optional(pool.inner())
            .await?;
    exists.ok_or_else(|| ApiError::not_found("Device"))?;
    let rows: Vec<Neighbor> = sqlx::query_as(
        "SELECT l.id AS link_id, CASE WHEN l.device_a_id=$1 THEN l.a_interface ELSE l.b_interface END AS local_interface, CASE WHEN l.device_a_id=$1 THEN l.b_interface ELSE l.a_interface END AS remote_interface, l.status AS link_status, n.id AS neighbor_id, n.name AS neighbor_name, n.device_type AS neighbor_type, n.status AS neighbor_status
         FROM links l JOIN devices n ON n.id = CASE WHEN l.device_a_id=$1 THEN l.device_b_id ELSE l.device_a_id END WHERE l.org_id=$2 AND (l.device_a_id=$1 OR l.device_b_id=$1) ORDER BY n.name")
        .bind(id).bind(org).fetch_all(pool.inner()).await?;
    Ok(Json(json!({"device_id": id, "neighbors": rows})))
}

/// Shortest hop path over links that are 'up' (BFS).
#[get("/topology/path?<from>&<to>")]
pub async fn topology_path(
    pool: &State<PgPool>,
    user: AuthUser,
    from: Uuid,
    to: Uuid,
) -> ApiResult<Value> {
    let org = user.org_id()?;
    let devs: Vec<(Uuid, String)> = sqlx::query_as("SELECT id,name FROM devices WHERE org_id=$1")
        .bind(org)
        .fetch_all(pool.inner())
        .await?;
    let names: HashMap<Uuid, String> = devs.into_iter().collect();
    if !names.contains_key(&from) || !names.contains_key(&to) {
        return Err(ApiError::not_found("Device"));
    }
    let links: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT device_a_id,device_b_id FROM links WHERE org_id=$1 AND status='up'")
            .bind(org)
            .fetch_all(pool.inner())
            .await?;
    let mut adj: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (a, b) in links {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let mut prev: HashMap<Uuid, Uuid> = HashMap::new();
    let mut seen: HashSet<Uuid> = HashSet::from([from]);
    let mut q = VecDeque::from([from]);
    while let Some(cur) = q.pop_front() {
        if cur == to {
            break;
        }
        for &n in adj.get(&cur).into_iter().flatten() {
            if seen.insert(n) {
                prev.insert(n, cur);
                q.push_back(n);
            }
        }
    }
    if !seen.contains(&to) {
        return Ok(Json(json!({"reachable": false, "hops": null, "path": []})));
    }
    let mut path = vec![to];
    while let Some(&p) = prev.get(path.last().unwrap()) {
        path.push(p);
    }
    path.reverse();
    let out: Vec<Value> = path
        .iter()
        .map(|id| json!({"id": id, "name": names[id]}))
        .collect();
    Ok(Json(
        json!({"reachable": true, "hops": path.len() - 1, "path": out}),
    ))
}
