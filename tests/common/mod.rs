#![allow(dead_code)]
//! Shared integration-test harness. Tests run against a REAL PostgreSQL database (TEST_DATABASE_URL),
//! each test isolating itself in its own freshly created organization.
use netops_control::{auth::hash_password, build_rocket, config::AppConfig, MIGRATOR};
use rocket::http::{ContentType, Header, Method};
use rocket::local::asynchronous::Client;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

pub const PASSWORD: &str = "TestPass1234";
pub const JWT_SECRET: &str = "integration-test-secret-integration-test-secret";
pub const KEY_HEX: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

pub struct Ctx {
    pub client: Client,
    pub pool: PgPool,
    pub cfg: AppConfig,
    pub pa: String,
}
pub struct Org {
    pub id: Uuid,
    pub admin: String,
}
pub struct Resp {
    pub status: u16,
    pub body: Value,
}

impl Resp {
    pub fn id(&self) -> Uuid {
        Uuid::parse_str(
            self.body["id"]
                .as_str()
                .unwrap_or_else(|| panic!("no id in {}", self.body)),
        )
        .unwrap()
    }
    pub fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }
    pub fn s(&self, key: &str) -> &str {
        self.body[key].as_str().unwrap_or("")
    }
}

pub fn uniq() -> String {
    Uuid::new_v4().simple().to_string()[..8].to_string()
}

pub async fn setup() -> Ctx {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://netops:netops@localhost:5432/netops_test".into());
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(std::time::Duration::from_secs(30))
        .connect(&url)
        .await
        .expect("connect test db");
    MIGRATOR.run(&pool).await.expect("migrate");
    // Fault-injection hook used by the transactional-behaviour tests: an audit insert for a site literally
    // named "__fail__" raises, which must roll back the whole business transaction.
    let mut c = pool.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock(424242)")
        .execute(&mut *c)
        .await
        .unwrap();
    sqlx::query("CREATE OR REPLACE FUNCTION test_fail_audit() RETURNS trigger AS $$ BEGIN IF NEW.details->>'name' = '__fail__' THEN RAISE EXCEPTION 'injected audit failure'; END IF; RETURN NEW; END; $$ LANGUAGE plpgsql").execute(&mut *c).await.unwrap();
    sqlx::query("DROP TRIGGER IF EXISTS test_fail_audit_trg ON audit_logs")
        .execute(&mut *c)
        .await
        .unwrap();
    sqlx::query("CREATE TRIGGER test_fail_audit_trg BEFORE INSERT ON audit_logs FOR EACH ROW EXECUTE FUNCTION test_fail_audit()").execute(&mut *c).await.unwrap();
    sqlx::query("SELECT pg_advisory_unlock(424242)")
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let pa_email = "platform-admin@netops.test";
    let hash = hash_password(PASSWORD).unwrap();
    sqlx::query("INSERT INTO users (id,org_id,email,password_hash,full_name,role) VALUES ($1,NULL,$2,$3,'Test Platform Admin','platform_admin') ON CONFLICT DO NOTHING").bind(Uuid::new_v4()).bind(pa_email).bind(hash).execute(&pool).await.unwrap();
    let cfg = AppConfig::build(
        url,
        JWT_SECRET.into(),
        60,
        KEY_HEX,
        "http://localhost:5173".into(),
    )
    .unwrap();
    let client = Client::tracked(build_rocket(pool.clone(), cfg.clone()))
        .await
        .expect("rocket");
    let mut ctx = Ctx {
        client,
        pool,
        cfg,
        pa: String::new(),
    };
    ctx.pa = ctx.login(pa_email, PASSWORD).await;
    ctx
}

impl Ctx {
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Resp {
        self.call_h(method, path, token, body, None).await
    }
    pub async fn call_h(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
        org_header: Option<Uuid>,
    ) -> Resp {
        let full = if path.starts_with('/')
            && !path.starts_with("/api/")
            && !matches!(path, "/health" | "/ready")
        {
            format!("/api/v1{path}")
        } else {
            path.to_string()
        };
        let mut req = self.client.req(method, full);
        if let Some(t) = token {
            req = req.header(Header::new("Authorization", format!("Bearer {t}")));
        }
        if let Some(o) = org_header {
            req = req.header(Header::new("X-Organization-Id", o.to_string()));
        }
        if let Some(b) = body {
            req = req.header(ContentType::JSON).body(b.to_string());
        }
        let resp = req.dispatch().await;
        let status = resp.status().code;
        let text = resp.into_string().await.unwrap_or_default();
        Resp {
            status,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
        }
    }
    pub async fn get(&self, t: &str, p: &str) -> Resp {
        self.call(Method::Get, p, Some(t), None).await
    }
    pub async fn post(&self, t: &str, p: &str, b: Value) -> Resp {
        self.call(Method::Post, p, Some(t), Some(b)).await
    }
    pub async fn post_empty(&self, t: &str, p: &str) -> Resp {
        self.call(Method::Post, p, Some(t), None).await
    }
    pub async fn patch(&self, t: &str, p: &str, b: Value) -> Resp {
        self.call(Method::Patch, p, Some(t), Some(b)).await
    }
    pub async fn put(&self, t: &str, p: &str, b: Value) -> Resp {
        self.call(Method::Put, p, Some(t), Some(b)).await
    }
    pub async fn delete(&self, t: &str, p: &str) -> Resp {
        self.call(Method::Delete, p, Some(t), None).await
    }

    pub async fn login(&self, email: &str, pw: &str) -> String {
        let r = self
            .call(
                Method::Post,
                "/auth/login",
                None,
                Some(json!({"email": email, "password": pw})),
            )
            .await;
        assert_eq!(r.status, 200, "login failed for {email}: {}", r.body);
        r.body["access_token"].as_str().unwrap().to_string()
    }

    /// New isolated organization with its admin.
    pub async fn new_org(&self) -> Org {
        let u = uniq();
        let r = self.post(&self.pa, "/organizations", json!({"name": format!("Org {u}"), "slug": format!("org-{u}"), "admin_email": format!("admin-{u}@test.example"), "admin_name": "Org Admin", "admin_password": PASSWORD})).await;
        assert_eq!(r.status, 201, "{}", r.body);
        let id = Uuid::parse_str(r.body["organization"]["id"].as_str().unwrap()).unwrap();
        let admin = self
            .login(&format!("admin-{u}@test.example"), PASSWORD)
            .await;
        Org { id, admin }
    }

    /// Creates a user with `role` through the API and returns their token.
    pub async fn user(&self, org: &Org, role: &str) -> String {
        let (_, t) = self.user_full(org, role).await;
        t
    }
    pub async fn user_full(&self, org: &Org, role: &str) -> (Uuid, String) {
        let email = format!("{role}-{}@test.example", uniq());
        let r = self.post(&org.admin, "/users", json!({"email": email, "password": PASSWORD, "full_name": format!("Test {role}"), "role": role})).await;
        assert_eq!(r.status, 201, "{}", r.body);
        (r.id(), self.login(&email, PASSWORD).await)
    }

    pub async fn site(&self, tok: &str, name: &str) -> Uuid {
        let code = format!("S{}", uniq().to_uppercase());
        let r = self
            .post(tok, "/sites", json!({"name": name, "code": code}))
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
        r.id()
    }
    pub async fn device(&self, tok: &str, site: Uuid, name: &str, ty: &str) -> Uuid {
        let r = self
            .post(
                tok,
                "/devices",
                json!({"site_id": site, "name": name, "device_type": ty}),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
        r.id()
    }
    /// Approved change request (engineer requests, manager approves) covering `devices`.
    pub async fn approved_change(
        &self,
        eng: &str,
        mgr: &str,
        devices: &[Uuid],
        change_type: &str,
    ) -> Uuid {
        let r = self.post(eng, "/change-requests", json!({"title": "Test change", "device_ids": devices, "change_type": change_type, "rollback_plan": "revert"})).await;
        assert_eq!(r.status, 201, "{}", r.body);
        let id = r.id();
        assert_eq!(
            self.post_empty(eng, &format!("/change-requests/{id}/submit"))
                .await
                .status,
            200
        );
        let a = self
            .post(mgr, &format!("/change-requests/{id}/approve"), json!({}))
            .await;
        assert_eq!(a.status, 200, "{}", a.body);
        id
    }
}

pub fn in_hours(h: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::hours(h)).to_rfc3339()
}
