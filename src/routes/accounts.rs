//! Authentication, organizations and users.
use crate::auth::*;
use crate::config::AppConfig;
use crate::error::*;
use crate::util::*;
use chrono::{DateTime, Utc};
use rocket::http::Status;
use rocket::serde::json::{json, Json, Value};
use rocket::{get, patch, post, State};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct LoginReq {
    email: String,
    password: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct UserOut {
    pub id: Uuid,
    pub org_id: Option<Uuid>,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}
const USER_COLS: &str = "id, org_id, email, full_name, role, is_active, created_at";

#[derive(Serialize)]
pub struct LoginOut {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    user: UserOut,
}

// A real Argon2 hash used to equalise timing when the e-mail does not exist.
static DUMMY_HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[post("/auth/login", data = "<body>")]
pub async fn login(
    pool: &State<PgPool>,
    cfg: &State<AppConfig>,
    body: Json<LoginReq>,
) -> ApiResult<LoginOut> {
    let mut v = Validator::new();
    v.email("email", &body.email);
    v.text("password", &body.password, 1, 200);
    v.finish()?;
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        org_id: Option<Uuid>,
        email: String,
        password_hash: String,
        full_name: String,
        role: String,
        is_active: bool,
        created_at: DateTime<Utc>,
        org_active: Option<bool>,
    }
    let row: Option<Row> = sqlx::query_as("SELECT u.id,u.org_id,u.email,u.password_hash,u.full_name,u.role,u.is_active,u.created_at,o.is_active AS org_active FROM users u LEFT JOIN organizations o ON o.id=u.org_id WHERE lower(u.email)=lower($1)")
        .bind(&body.email).fetch_optional(pool.inner()).await?;
    let fail = || ApiError::unauthorized("Invalid email or password");
    let Some(row) = row else {
        verify_password(
            &body.password,
            DUMMY_HASH.get_or_init(|| hash_password("dummy-password-1").unwrap_or_default()),
        );
        tracing::warn!(email = %body.email, "login failed: unknown user");
        return Err(fail());
    };
    if !verify_password(&body.password, &row.password_hash)
        || !row.is_active
        || row.org_active == Some(false)
    {
        tracing::warn!(user_id = %row.id, "login failed");
        let mut conn = pool.acquire().await?;
        let actor = AuthUser {
            id: row.id,
            email: row.email.clone(),
            role: Role::parse(&row.role).unwrap_or(Role::Auditor),
            org: row.org_id,
        };
        audit(
            &mut conn,
            &actor,
            row.org_id,
            "auth.login_failed",
            "user",
            row.id,
            json!({}),
        )
        .await?;
        return Err(fail());
    }
    let role = Role::parse(&row.role).ok_or_else(ApiError::internal)?;
    let (token, expires_in) = issue_token(cfg, row.id, role)?;
    let actor = AuthUser {
        id: row.id,
        email: row.email.clone(),
        role,
        org: row.org_id,
    };
    let mut conn = pool.acquire().await?;
    audit(
        &mut conn,
        &actor,
        row.org_id,
        "auth.login",
        "user",
        row.id,
        json!({}),
    )
    .await?;
    let user = UserOut {
        id: row.id,
        org_id: row.org_id,
        email: row.email,
        full_name: row.full_name,
        role: row.role,
        is_active: row.is_active,
        created_at: row.created_at,
    };
    Ok(Json(LoginOut {
        access_token: token,
        token_type: "Bearer",
        expires_in,
        user,
    }))
}

#[get("/auth/me")]
pub async fn me(pool: &State<PgPool>, user: AuthUser) -> ApiResult<Value> {
    let u: UserOut = sqlx::query_as(&format!("SELECT {USER_COLS} FROM users WHERE id=$1"))
        .bind(user.id)
        .fetch_one(pool.inner())
        .await?;
    let perms: Vec<&str> = [
        (Perm::ManageOrganizations, "manage_organizations"),
        (Perm::ManageUsers, "manage_users"),
        (Perm::WriteInventory, "write_inventory"),
        (Perm::WriteConfig, "write_config"),
        (Perm::IngestTelemetry, "ingest_telemetry"),
        (Perm::RunDeployment, "run_deployment"),
        (Perm::ViewSecrets, "view_secrets"),
        (Perm::CreateChange, "create_change"),
        (Perm::ManageMaintenance, "manage_maintenance"),
        (Perm::WriteDocs, "write_docs"),
        (Perm::ApproveChange, "approve_change"),
        (Perm::ManageAlertRules, "manage_alert_rules"),
        (Perm::AssignIncident, "assign_incident"),
        (Perm::ManageIncidents, "manage_incidents"),
        (Perm::AckAlert, "ack_alert"),
        (Perm::ReadAudit, "read_audit"),
    ]
    .into_iter()
    .filter(|(p, _)| user.role.can(*p))
    .map(|(_, n)| n)
    .collect();
    Ok(Json(
        json!({"user": u, "effective_org_id": user.org, "permissions": perms}),
    ))
}

#[derive(Deserialize)]
pub struct ChangePasswordReq {
    current_password: String,
    new_password: String,
}

#[post("/auth/change-password", data = "<body>")]
pub async fn change_password(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<ChangePasswordReq>,
) -> ApiResult<Value> {
    validate_password_policy(&body.new_password)?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id=$1")
        .bind(user.id)
        .fetch_one(pool.inner())
        .await?;
    if !verify_password(&body.current_password, &hash) {
        return Err(ApiError::new(
            Status::Forbidden,
            "wrong_password",
            "Current password is incorrect",
        ));
    }
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE users SET password_hash=$1 WHERE id=$2")
        .bind(hash_password(&body.new_password)?)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        &user,
        user.org,
        "auth.password_changed",
        "user",
        user.id,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status": "password_changed"})))
}

// ---------------- organizations ----------------

#[derive(Serialize, sqlx::FromRow)]
pub struct OrgOut {
    id: Uuid,
    name: String,
    slug: String,
    is_active: bool,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct CreateOrgReq {
    name: String,
    slug: String,
    admin_email: String,
    admin_name: String,
    admin_password: String,
}

#[post("/organizations", data = "<body>")]
pub async fn create_org(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<CreateOrgReq>,
) -> Created<Value> {
    user.require(Perm::ManageOrganizations)?;
    let mut v = Validator::new();
    v.text("name", &body.name, 2, 120);
    let slug_ok = body.slug.len() >= 2
        && body.slug.len() <= 63
        && body
            .slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !body.slug.starts_with('-');
    if !slug_ok {
        v.err(
            "slug",
            "must be 2-63 chars of lowercase letters, digits and hyphens",
        );
    }
    v.email("admin_email", &body.admin_email);
    v.text("admin_name", &body.admin_name, 1, 120);
    v.finish()?;
    validate_password_policy(&body.admin_password)?;
    let hash = hash_password(&body.admin_password)?;
    let mut tx = pool.begin().await?;
    let org: OrgOut = sqlx::query_as("INSERT INTO organizations (id,name,slug) VALUES ($1,$2,$3) RETURNING id,name,slug,is_active,created_at")
        .bind(Uuid::new_v4()).bind(body.name.trim()).bind(&body.slug).fetch_one(&mut *tx).await?;
    let admin: UserOut = sqlx::query_as(&format!("INSERT INTO users (id,org_id,email,password_hash,full_name,role) VALUES ($1,$2,$3,$4,$5,'org_admin') RETURNING {USER_COLS}"))
        .bind(Uuid::new_v4()).bind(org.id).bind(body.admin_email.trim()).bind(hash).bind(body.admin_name.trim()).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org.id),
        "organization.created",
        "organization",
        org.id,
        json!({"slug": org.slug, "admin": admin.email}),
    )
    .await?;
    tx.commit().await?;
    Ok((
        Status::Created,
        Json(json!({"organization": org, "admin": admin})),
    ))
}

#[get("/organizations?<page>&<per_page>")]
pub async fn list_orgs(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
) -> ApiResult<Page<OrgOut>> {
    user.require(Perm::ManageOrganizations)?;
    let (page, per_page, offset) = paging(page, per_page);
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as("SELECT id,name,slug,is_active,created_at FROM organizations ORDER BY name LIMIT $1 OFFSET $2").bind(per_page).bind(offset).fetch_all(pool.inner()).await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/organizations/current")]
pub async fn current_org(pool: &State<PgPool>, user: AuthUser) -> ApiResult<OrgOut> {
    let org = user.org_id()?;
    Ok(Json(
        sqlx::query_as("SELECT id,name,slug,is_active,created_at FROM organizations WHERE id=$1")
            .bind(org)
            .fetch_one(pool.inner())
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct UpdateOrgReq {
    name: Option<String>,
    is_active: Option<bool>,
}

#[patch("/organizations/<id>", data = "<body>")]
pub async fn update_org(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<UpdateOrgReq>,
) -> ApiResult<OrgOut> {
    user.require(Perm::ManageOrganizations)?;
    if let Some(n) = &body.name {
        let mut v = Validator::new();
        v.text("name", n, 2, 120);
        v.finish()?;
    }
    let mut tx = pool.begin().await?;
    let org: OrgOut = sqlx::query_as("UPDATE organizations SET name=COALESCE($2,name), is_active=COALESCE($3,is_active) WHERE id=$1 RETURNING id,name,slug,is_active,created_at")
        .bind(id).bind(body.name.as_deref().map(str::trim)).bind(body.is_active).fetch_optional(&mut *tx).await?.ok_or_else(|| ApiError::not_found("Organization"))?;
    audit(
        &mut tx,
        &user,
        Some(id),
        "organization.updated",
        "organization",
        id,
        json!({"name": body.name, "is_active": body.is_active}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(org))
}

// ---------------- users ----------------

#[derive(Deserialize)]
pub struct CreateUserReq {
    email: String,
    password: String,
    full_name: String,
    role: String,
}

const ORG_ROLES: [&str; 5] = [
    "org_admin",
    "network_engineer",
    "operations_manager",
    "incident_responder",
    "auditor",
];

#[post("/users", data = "<body>")]
pub async fn create_user(
    pool: &State<PgPool>,
    user: AuthUser,
    body: Json<CreateUserReq>,
) -> Created<UserOut> {
    user.require(Perm::ManageUsers)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    v.email("email", &body.email);
    v.text("full_name", &body.full_name, 1, 120);
    v.one_of("role", &body.role, &ORG_ROLES);
    v.finish()?;
    validate_password_policy(&body.password)?;
    let hash = hash_password(&body.password)?;
    let mut tx = pool.begin().await?;
    let u: UserOut = sqlx::query_as(&format!("INSERT INTO users (id,org_id,email,password_hash,full_name,role) VALUES ($1,$2,$3,$4,$5,$6) RETURNING {USER_COLS}"))
        .bind(Uuid::new_v4()).bind(org).bind(body.email.trim()).bind(hash).bind(body.full_name.trim()).bind(&body.role).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        &user,
        Some(org),
        "user.created",
        "user",
        u.id,
        json!({"email": u.email, "role": u.role}),
    )
    .await?;
    tx.commit().await?;
    Ok((Status::Created, Json(u)))
}

#[get("/users?<page>&<per_page>&<role>&<is_active>&<q>")]
pub async fn list_users(
    pool: &State<PgPool>,
    user: AuthUser,
    page: Option<i64>,
    per_page: Option<i64>,
    role: Option<String>,
    is_active: Option<bool>,
    q: Option<String>,
) -> ApiResult<Page<UserOut>> {
    // Everyone in an organization may see the directory (needed for assignment pickers); no hashes are exposed.
    let org = user.org_id()?;
    let (page, per_page, offset) = paging(page, per_page);
    let like = like_pattern(&q);
    let where_sql = "WHERE org_id=$1 AND ($2::text IS NULL OR role=$2) AND ($3::bool IS NULL OR is_active=$3) AND ($4::text IS NULL OR full_name ILIKE $4 OR email ILIKE $4)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM users {where_sql}"))
        .bind(org)
        .bind(&role)
        .bind(is_active)
        .bind(&like)
        .fetch_one(pool.inner())
        .await?;
    let items = sqlx::query_as(&format!(
        "SELECT {USER_COLS} FROM users {where_sql} ORDER BY full_name LIMIT $5 OFFSET $6"
    ))
    .bind(org)
    .bind(&role)
    .bind(is_active)
    .bind(&like)
    .bind(per_page)
    .bind(offset)
    .fetch_all(pool.inner())
    .await?;
    Ok(Json(page_of(items, total, page, per_page)))
}

#[get("/users/<id>")]
pub async fn get_user(pool: &State<PgPool>, user: AuthUser, id: Uuid) -> ApiResult<UserOut> {
    let org = user.org_id()?;
    sqlx::query_as(&format!(
        "SELECT {USER_COLS} FROM users WHERE id=$1 AND org_id=$2"
    ))
    .bind(id)
    .bind(org)
    .fetch_optional(pool.inner())
    .await?
    .map(Json)
    .ok_or_else(|| ApiError::not_found("User"))
}

#[derive(Deserialize)]
pub struct UpdateUserReq {
    full_name: Option<String>,
    role: Option<String>,
    is_active: Option<bool>,
    password: Option<String>,
}

#[patch("/users/<id>", data = "<body>")]
pub async fn update_user(
    pool: &State<PgPool>,
    user: AuthUser,
    id: Uuid,
    body: Json<UpdateUserReq>,
) -> ApiResult<UserOut> {
    user.require(Perm::ManageUsers)?;
    let org = user.org_id()?;
    let mut v = Validator::new();
    if let Some(n) = &body.full_name {
        v.text("full_name", n, 1, 120);
    }
    if let Some(r) = &body.role {
        v.one_of("role", r, &ORG_ROLES);
    }
    v.finish()?;
    let new_hash = match &body.password {
        Some(p) => {
            validate_password_policy(p)?;
            Some(hash_password(p)?)
        }
        None => None,
    };
    if id == user.id && (body.role.is_some() || body.is_active == Some(false)) {
        return Err(ApiError::conflict(
            "self_modification",
            "You cannot change your own role or deactivate yourself",
        ));
    }
    let mut tx = pool.begin().await?;
    let current: (String, bool) =
        sqlx::query_as("SELECT role, is_active FROM users WHERE id=$1 AND org_id=$2 FOR UPDATE")
            .bind(id)
            .bind(org)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::not_found("User"))?;
    let removes_admin = current.0 == "org_admin"
        && current.1
        && (body
            .role
            .as_deref()
            .map(|r| r != "org_admin")
            .unwrap_or(false)
            || body.is_active == Some(false));
    if removes_admin {
        let admins: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE org_id=$1 AND role='org_admin' AND is_active",
        )
        .bind(org)
        .fetch_one(&mut *tx)
        .await?;
        if admins <= 1 {
            return Err(ApiError::conflict(
                "last_admin",
                "An organization must keep at least one active organization admin",
            ));
        }
    }
    let u: UserOut = sqlx::query_as(&format!("UPDATE users SET full_name=COALESCE($3,full_name), role=COALESCE($4,role), is_active=COALESCE($5,is_active), password_hash=COALESCE($6,password_hash) WHERE id=$1 AND org_id=$2 RETURNING {USER_COLS}"))
        .bind(id).bind(org).bind(body.full_name.as_deref().map(str::trim)).bind(&body.role).bind(body.is_active).bind(new_hash).fetch_one(&mut *tx).await?;
    audit(&mut tx, &user, Some(org), "user.updated", "user", id, json!({"role": body.role, "is_active": body.is_active, "full_name": body.full_name, "password_reset": body.password.is_some()})).await?;
    tx.commit().await?;
    Ok(Json(u))
}
