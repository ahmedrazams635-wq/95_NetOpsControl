//! Authentication (JWT + Argon2), role based permissions and credential encryption.
use crate::config::AppConfig;
use crate::error::{ApiError, ErrorSlot};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use chrono::Utc;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use rocket::http::Status;
use rocket::request::{FromRequest, Outcome, Request};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    PlatformAdmin,
    OrgAdmin,
    NetworkEngineer,
    OperationsManager,
    IncidentResponder,
    Auditor,
}

impl Role {
    pub const ALL: [Role; 6] = [
        Role::PlatformAdmin,
        Role::OrgAdmin,
        Role::NetworkEngineer,
        Role::OperationsManager,
        Role::IncidentResponder,
        Role::Auditor,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Role::PlatformAdmin => "platform_admin",
            Role::OrgAdmin => "org_admin",
            Role::NetworkEngineer => "network_engineer",
            Role::OperationsManager => "operations_manager",
            Role::IncidentResponder => "incident_responder",
            Role::Auditor => "auditor",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.as_str() == s)
    }
    pub fn can(self, p: Perm) -> bool {
        use Perm::*;
        use Role::*;
        match p {
            ManageOrganizations => matches!(self, PlatformAdmin),
            ManageUsers => matches!(self, PlatformAdmin | OrgAdmin),
            WriteInventory | WriteConfig | IngestTelemetry | RunDeployment | ViewSecrets => {
                matches!(self, PlatformAdmin | OrgAdmin | NetworkEngineer)
            }
            CreateChange | ManageMaintenance | WriteDocs => matches!(
                self,
                PlatformAdmin | OrgAdmin | NetworkEngineer | OperationsManager
            ),
            ApproveChange | ManageAlertRules | AssignIncident => {
                matches!(self, PlatformAdmin | OrgAdmin | OperationsManager)
            }
            ManageIncidents | AckAlert => matches!(
                self,
                PlatformAdmin | OrgAdmin | NetworkEngineer | OperationsManager | IncidentResponder
            ),
            ReadAudit => matches!(self, PlatformAdmin | OrgAdmin | Auditor),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Perm {
    ManageOrganizations,
    ManageUsers,
    WriteInventory,
    WriteConfig,
    IngestTelemetry,
    RunDeployment,
    ViewSecrets,
    CreateChange,
    ManageMaintenance,
    WriteDocs,
    ApproveChange,
    ManageAlertRules,
    AssignIncident,
    ManageIncidents,
    AckAlert,
    ReadAudit,
}

// ---------- passwords ----------

pub fn hash_password(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiError::internal())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

pub fn validate_password_policy(password: &str) -> Result<(), ApiError> {
    if password.len() < 10
        || !password.chars().any(|c| c.is_alphabetic())
        || !password.chars().any(|c| c.is_ascii_digit())
    {
        return Err(ApiError::field(
            "password",
            "must be at least 10 characters and contain a letter and a digit",
        ));
    }
    Ok(())
}

// ---------- JWT ----------

#[derive(Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub role: String,
    pub exp: i64,
    pub iat: i64,
}

pub fn issue_token(cfg: &AppConfig, user_id: Uuid, role: Role) -> Result<(String, i64), ApiError> {
    let now = Utc::now().timestamp();
    let exp = now + cfg.jwt_ttl_minutes * 60;
    let claims = Claims {
        sub: user_id.to_string(),
        role: role.as_str().into(),
        exp,
        iat: now,
    };
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
    )
    .map_err(|_| ApiError::internal())?;
    Ok((token, cfg.jwt_ttl_minutes * 60))
}

pub fn decode_token(cfg: &AppConfig, token: &str) -> Result<Claims, ApiError> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(cfg.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .map(|d| d.claims)
    .map_err(|_| ApiError::unauthorized("Invalid or expired token"))
}

// ---------- credential encryption (AES-256-GCM, random nonce prepended) ----------

pub fn encrypt_secret(key: &[u8; 32], plaintext: &str) -> Result<Vec<u8>, ApiError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| ApiError::internal())?;
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|_| ApiError::internal())?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(out)
}

pub fn decrypt_secret(key: &[u8; 32], blob: &[u8]) -> Result<String, ApiError> {
    if blob.len() < 13 {
        return Err(ApiError::internal());
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| ApiError::internal())?;
    let pt = cipher
        .decrypt(Nonce::from_slice(&blob[..12]), &blob[12..])
        .map_err(|_| ApiError::internal())?;
    String::from_utf8(pt).map_err(|_| ApiError::internal())
}

// ---------- request guard ----------

/// The authenticated caller. `org` is the effective organization: the user's own for org-bound
/// roles, or the one named in `X-Organization-Id` for platform admins.
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
    pub role: Role,
    pub org: Option<Uuid>,
}

impl AuthUser {
    pub fn org_id(&self) -> Result<Uuid, ApiError> {
        self.org.ok_or_else(|| ApiError::bad_request("Platform admins must supply the X-Organization-Id header for organization-scoped endpoints").with_details(serde_json::json!({"header": "X-Organization-Id"})))
    }
    pub fn require(&self, p: Perm) -> Result<(), ApiError> {
        if self.role.can(p) {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "Role '{}' is not permitted to perform this action",
                self.role.as_str()
            )))
        }
    }
}

#[derive(sqlx::FromRow)]
struct GuardRow {
    id: Uuid,
    email: String,
    role: String,
    org_id: Option<Uuid>,
    is_active: bool,
    org_active: Option<bool>,
}

async fn authenticate(req: &Request<'_>) -> Result<AuthUser, ApiError> {
    let cfg = req
        .rocket()
        .state::<AppConfig>()
        .ok_or_else(ApiError::internal)?;
    let pool = req
        .rocket()
        .state::<PgPool>()
        .ok_or_else(ApiError::internal)?;
    let header = req
        .headers()
        .get_one("Authorization")
        .ok_or_else(|| ApiError::unauthorized("Missing Authorization header"))?;
    let token = header
        .strip_prefix("Bearer ")
        .ok_or_else(|| ApiError::unauthorized("Authorization header must be 'Bearer <token>'"))?;
    let claims = decode_token(cfg, token)?;
    let uid = Uuid::parse_str(&claims.sub)
        .map_err(|_| ApiError::unauthorized("Invalid token subject"))?;
    // The role and active flags always come from the database so revocations take effect immediately.
    let row: GuardRow = sqlx::query_as(
        "SELECT u.id, u.email, u.role, u.org_id, u.is_active, o.is_active AS org_active FROM users u LEFT JOIN organizations o ON o.id = u.org_id WHERE u.id = $1",
    )
    .bind(uid)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::unauthorized("User no longer exists"))?;
    if !row.is_active || row.org_active == Some(false) {
        return Err(ApiError::unauthorized("Account is disabled"));
    }
    let role = Role::parse(&row.role).ok_or_else(ApiError::internal)?;
    let mut org = row.org_id;
    if role == Role::PlatformAdmin {
        if let Some(h) = req.headers().get_one("X-Organization-Id") {
            let oid = Uuid::parse_str(h)
                .map_err(|_| ApiError::bad_request("X-Organization-Id must be a UUID"))?;
            let exists: Option<(Uuid,)> =
                sqlx::query_as("SELECT id FROM organizations WHERE id = $1")
                    .bind(oid)
                    .fetch_optional(pool)
                    .await?;
            if exists.is_none() {
                return Err(ApiError::not_found("Organization"));
            }
            org = Some(oid);
        }
    }
    Ok(AuthUser {
        id: row.id,
        email: row.email,
        role,
        org,
    })
}

#[rocket::async_trait]
impl<'r> FromRequest<'r> for AuthUser {
    type Error = ApiError;
    async fn from_request(req: &'r Request<'_>) -> Outcome<Self, Self::Error> {
        match authenticate(req).await {
            Ok(u) => Outcome::Success(u),
            Err(e) => {
                let status: Status = e.status;
                req.local_cache(|| ErrorSlot(Some(e.clone())));
                Outcome::Error((status, e))
            }
        }
    }
}
