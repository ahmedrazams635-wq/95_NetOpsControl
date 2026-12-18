//! Pagination, request validation and audit helpers shared by all route modules.
use crate::auth::AuthUser;
use crate::error::ApiError;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgConnection;
use std::net::IpAddr;
use uuid::Uuid;

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: i64,
    pub per_page: i64,
    pub total: i64,
    pub total_pages: i64,
}

/// Returns (page, per_page, offset) with sane bounds (per_page 1..=100, default 25).
pub fn paging(page: Option<i64>, per_page: Option<i64>) -> (i64, i64, i64) {
    let per_page = per_page.unwrap_or(25).clamp(1, 100);
    let page = page.unwrap_or(1).max(1);
    (page, per_page, (page - 1) * per_page)
}

pub fn page_of<T>(items: Vec<T>, total: i64, page: i64, per_page: i64) -> Page<T> {
    Page {
        items,
        page,
        per_page,
        total,
        total_pages: (total + per_page - 1) / per_page,
    }
}

pub fn like_pattern(q: &Option<String>) -> Option<String> {
    q.as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.replace('%', "\\%").replace('_', "\\_")))
}

pub fn parse_ts(field: &str, v: &Option<String>) -> Result<Option<DateTime<Utc>>, ApiError> {
    match v {
        None => Ok(None),
        Some(s) => DateTime::parse_from_rfc3339(s)
            .map(|d| Some(d.with_timezone(&Utc)))
            .map_err(|_| ApiError::field(field, "must be an RFC 3339 timestamp")),
    }
}

/// Accumulates field errors so a request reports every problem at once.
#[derive(Default)]
pub struct Validator {
    errors: Vec<(String, String)>,
}

impl Validator {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn err(&mut self, field: &str, msg: &str) {
        self.errors.push((field.into(), msg.into()));
    }
    pub fn text(&mut self, field: &str, v: &str, min: usize, max: usize) {
        let n = v.trim().chars().count();
        if n < min || n > max {
            self.err(
                field,
                &format!("must be between {min} and {max} characters"),
            );
        }
    }
    pub fn opt_text(&mut self, field: &str, v: &Option<String>, max: usize) {
        if let Some(s) = v {
            if s.chars().count() > max {
                self.err(field, &format!("must be at most {max} characters"));
            }
        }
    }
    pub fn one_of(&mut self, field: &str, v: &str, allowed: &[&str]) {
        if !allowed.contains(&v) {
            self.err(field, &format!("must be one of: {}", allowed.join(", ")));
        }
    }
    pub fn email(&mut self, field: &str, v: &str) {
        let ok = v.len() <= 254
            && v.split_once('@')
                .map(|(l, d)| {
                    !l.is_empty()
                        && d.contains('.')
                        && !d.starts_with('.')
                        && !d.ends_with('.')
                        && !v.contains(' ')
                })
                .unwrap_or(false);
        if !ok {
            self.err(field, "must be a valid email address");
        }
    }
    pub fn ip(&mut self, field: &str, v: &str) {
        if v.parse::<IpAddr>().is_err() {
            self.err(field, "must be a valid IPv4/IPv6 address");
        }
    }
    pub fn finish(self) -> Result<(), ApiError> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::validation(self.errors))
        }
    }
}

pub const SEVERITIES_ALERT: [&str; 3] = ["info", "warning", "critical"];

/// Writes an audit record on the caller's connection/transaction so it commits or rolls back with the change.
pub async fn audit(
    conn: &mut PgConnection,
    user: &AuthUser,
    org: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: impl ToString,
    details: Value,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO audit_logs (org_id, actor_id, actor_email, action, entity_type, entity_id, details) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(org)
        .bind(user.id)
        .bind(&user.email)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id.to_string())
        .bind(details)
        .execute(conn)
        .await?;
    Ok(())
}

/// Masks secrets in configuration text for roles that may not see them.
pub fn redact_config(content: &str) -> String {
    const KEYWORDS: [&str; 6] = [
        "password",
        "secret",
        "community",
        "token",
        "key-string",
        "pre-shared-key",
    ];
    content
        .lines()
        .map(|line| {
            let lower = line.to_lowercase();
            // use the EARLIEST keyword so "community topsecret" is cut after "community", not inside the value
            match KEYWORDS
                .iter()
                .filter_map(|kw| lower.find(kw).map(|p| p + kw.len()))
                .min()
            {
                Some(end) if line.is_char_boundary(end) => format!("{} ********", &line[..end]),
                _ => line.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redacts_secret_lines() {
        let out = redact_config(
            "hostname r1\nenable secret 5 $1$abc\nsnmp-server community public RO\ninterface Gi0/1",
        );
        assert!(!out.contains("$1$abc") && !out.contains("public RO"));
        assert_eq!(
            redact_config("snmp-server community topsecret RO"),
            "snmp-server community ********"
        );
        assert!(out.contains("hostname r1") && out.contains("interface Gi0/1"));
    }
    #[test]
    fn paging_is_bounded() {
        assert_eq!(paging(Some(0), Some(1000)), (1, 100, 0));
        assert_eq!(paging(Some(3), Some(10)), (3, 10, 20));
    }
    #[test]
    fn validator_collects() {
        let mut v = Validator::new();
        v.email("email", "nope");
        v.ip("ip", "999.1.1.1");
        assert!(v.finish().is_err());
    }
}
