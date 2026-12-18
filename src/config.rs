//! Runtime configuration loaded from environment variables.
use std::env;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub database_url: String,
    pub jwt_secret: String,
    pub jwt_ttl_minutes: i64,
    /// 32-byte AES-256-GCM key (hex encoded in the environment) protecting device credentials.
    pub credential_key: [u8; 32],
    pub cors_allowed_origin: String,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let database_url =
            env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required".to_string())?;
        let jwt_secret =
            env::var("JWT_SECRET").map_err(|_| "JWT_SECRET is required".to_string())?;
        let jwt_ttl_minutes = env::var("JWT_TTL_MINUTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let key_hex = env::var("CREDENTIAL_KEY")
            .map_err(|_| "CREDENTIAL_KEY is required (64 hex chars)".to_string())?;
        let cors_allowed_origin =
            env::var("CORS_ALLOWED_ORIGIN").unwrap_or_else(|_| "http://localhost:5173".into());
        Self::build(
            database_url,
            jwt_secret,
            jwt_ttl_minutes,
            &key_hex,
            cors_allowed_origin,
        )
    }

    pub fn build(
        database_url: String,
        jwt_secret: String,
        jwt_ttl_minutes: i64,
        key_hex: &str,
        cors_allowed_origin: String,
    ) -> Result<Self, String> {
        if jwt_secret.len() < 32 {
            return Err("JWT_SECRET must be at least 32 characters".into());
        }
        let bytes = hex::decode(key_hex).map_err(|_| "CREDENTIAL_KEY must be hex".to_string())?;
        let credential_key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "CREDENTIAL_KEY must be exactly 32 bytes (64 hex chars)".to_string())?;
        Ok(Self {
            database_url,
            jwt_secret,
            jwt_ttl_minutes,
            credential_key,
            cors_allowed_origin,
        })
    }
}
