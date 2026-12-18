mod common;
use common::*;
use rocket::http::Method;
use serde_json::json;
use uuid::Uuid;

#[rocket::async_test]
async fn login_succeeds_and_rejects_bad_credentials() {
    let c = setup().await;
    let org = c.new_org().await;
    let u = uniq();
    let email = format!("eng-{u}@test.example");
    assert_eq!(c.post(&org.admin, "/users", json!({"email": email, "password": PASSWORD, "full_name": "E", "role": "network_engineer"})).await.status, 201);
    let ok = c
        .call(
            Method::Post,
            "/auth/login",
            None,
            Some(json!({"email": email.to_uppercase(), "password": PASSWORD})),
        )
        .await;
    assert_eq!(
        ok.status, 200,
        "email lookup is case-insensitive: {}",
        ok.body
    );
    assert_eq!(ok.body["token_type"], "Bearer");
    assert!(
        ok.body["user"].get("password_hash").is_none(),
        "hash must never be serialised"
    );
    let bad = c
        .call(
            Method::Post,
            "/auth/login",
            None,
            Some(json!({"email": email, "password": "WrongPass999"})),
        )
        .await;
    assert_eq!(bad.status, 401);
    assert_eq!(bad.code(), "unauthorized");
    let unknown = c
        .call(
            Method::Post,
            "/auth/login",
            None,
            Some(json!({"email": "nobody@test.example", "password": PASSWORD})),
        )
        .await;
    assert_eq!(unknown.status, 401);
    assert_eq!(
        unknown.body["error"]["message"], bad.body["error"]["message"],
        "no user enumeration"
    );
    let invalid = c
        .call(
            Method::Post,
            "/auth/login",
            None,
            Some(json!({"email": "not-an-email", "password": ""})),
        )
        .await;
    assert_eq!(invalid.status, 422);
    assert_eq!(invalid.code(), "validation_failed");
}

#[rocket::async_test]
async fn token_handling_missing_garbage_expired_and_revoked() {
    let c = setup().await;
    let org = c.new_org().await;
    assert_eq!(c.call(Method::Get, "/sites", None, None).await.status, 401);
    assert_eq!(c.get("garbage.token.value", "/sites").await.status, 401);
    // expired but correctly signed token
    let (uid, tok) = c.user_full(&org, "auditor").await;
    let claims = netops_control::auth::Claims {
        sub: uid.to_string(),
        role: "auditor".into(),
        exp: chrono::Utc::now().timestamp() - 3600,
        iat: chrono::Utc::now().timestamp() - 7200,
    };
    let expired = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(JWT_SECRET.as_bytes()),
    )
    .unwrap();
    assert_eq!(c.get(&expired, "/sites").await.status, 401);
    // token signed with another secret
    let forged = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &netops_control::auth::Claims {
            exp: chrono::Utc::now().timestamp() + 3600,
            ..claims
        },
        &jsonwebtoken::EncodingKey::from_secret(b"some-other-secret-some-other-secret-1234"),
    )
    .unwrap();
    assert_eq!(c.get(&forged, "/sites").await.status, 401);
    // deactivating the user revokes their still-valid token immediately
    assert_eq!(c.get(&tok, "/sites").await.status, 200);
    assert_eq!(
        c.patch(
            &org.admin,
            &format!("/users/{uid}"),
            json!({"is_active": false})
        )
        .await
        .status,
        200
    );
    assert_eq!(c.get(&tok, "/sites").await.status, 401);
    // and cannot log in again
    let me = c.get(&org.admin, "/auth/me").await;
    assert_eq!(me.status, 200);
    assert!(me.body["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p == "manage_users"));
}

#[rocket::async_test]
async fn role_permission_matrix_is_enforced() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let resp = c.user(&org, "incident_responder").await;
    let aud = c.user(&org, "auditor").await;
    let site = c.site(&eng, "Matrix site").await;
    let dev = c.device(&eng, site, "matrix-dev", "router").await;
    let site_body = || json!({"name": "X", "code": "XX1"});
    // (token, method, path, body, expected status)
    let cases: Vec<(&str, &str, Method, String, Option<serde_json::Value>, u16)> = vec![
        (
            "auditor create site",
            &aud,
            Method::Post,
            "/sites".into(),
            Some(site_body()),
            403,
        ),
        (
            "responder create site",
            &resp,
            Method::Post,
            "/sites".into(),
            Some(site_body()),
            403,
        ),
        (
            "manager create site",
            &mgr,
            Method::Post,
            "/sites".into(),
            Some(site_body()),
            403,
        ),
        (
            "auditor read sites",
            &aud,
            Method::Get,
            "/sites".into(),
            None,
            200,
        ),
        (
            "responder write config",
            &resp,
            Method::Post,
            format!("/devices/{dev}/configs"),
            Some(json!({"content": "x"})),
            403,
        ),
        (
            "auditor create change",
            &aud,
            Method::Post,
            "/change-requests".into(),
            Some(json!({"title": "abc", "device_ids": [dev]})),
            403,
        ),
        (
            "responder create change",
            &resp,
            Method::Post,
            "/change-requests".into(),
            Some(json!({"title": "abc", "device_ids": [dev]})),
            403,
        ),
        (
            "engineer create user",
            &eng,
            Method::Post,
            "/users".into(),
            Some(
                json!({"email": "a@b.co", "password": PASSWORD, "full_name": "n", "role": "auditor"}),
            ),
            403,
        ),
        (
            "manager create user",
            &mgr,
            Method::Post,
            "/users".into(),
            Some(
                json!({"email": "a@b.co", "password": PASSWORD, "full_name": "n", "role": "auditor"}),
            ),
            403,
        ),
        (
            "engineer create org",
            &eng,
            Method::Post,
            "/organizations".into(),
            Some(
                json!({"name": "Nope Org", "slug": "nope-org", "admin_email": "a@b.co", "admin_name": "n", "admin_password": PASSWORD}),
            ),
            403,
        ),
        (
            "engineer create alert rule",
            &eng,
            Method::Post,
            "/alert-rules".into(),
            Some(
                json!({"name": "r1", "metric_name": "cpu_percent", "comparator": "gt", "threshold": 90, "severity": "warning"}),
            ),
            403,
        ),
        (
            "manager create alert rule",
            &mgr,
            Method::Post,
            "/alert-rules".into(),
            Some(
                json!({"name": "r1", "metric_name": "cpu_percent", "comparator": "gt", "threshold": 90, "severity": "warning"}),
            ),
            201,
        ),
        (
            "responder ingest metrics",
            &resp,
            Method::Post,
            format!("/devices/{dev}/metrics"),
            Some(json!({"samples": [{"metric": "cpu_percent", "value": 1}]})),
            403,
        ),
        (
            "engineer ingest metrics",
            &eng,
            Method::Post,
            format!("/devices/{dev}/metrics"),
            Some(json!({"samples": [{"metric": "cpu_percent", "value": 1}]})),
            201,
        ),
        (
            "engineer read audit",
            &eng,
            Method::Get,
            "/audit-logs".into(),
            None,
            403,
        ),
        (
            "responder read audit",
            &resp,
            Method::Get,
            "/audit-logs".into(),
            None,
            403,
        ),
        (
            "auditor read audit",
            &aud,
            Method::Get,
            "/audit-logs".into(),
            None,
            200,
        ),
        (
            "auditor manage credentials",
            &aud,
            Method::Put,
            format!("/devices/{dev}/credentials"),
            Some(json!({"username": "a", "secret": "b"})),
            403,
        ),
        (
            "auditor write docs",
            &aud,
            Method::Post,
            "/documents".into(),
            Some(json!({"title": "abc", "content": "x"})),
            403,
        ),
        (
            "manager write docs",
            &mgr,
            Method::Post,
            "/documents".into(),
            Some(json!({"title": "abc", "content": "x"})),
            201,
        ),
        (
            "auditor delete device",
            &aud,
            Method::Delete,
            format!("/devices/{dev}"),
            None,
            403,
        ),
    ];
    for (label, tok, method, path, body, expect) in cases {
        let r = c.call(method, &path, Some(tok), body).await;
        assert_eq!(r.status, expect, "{label}: {}", r.body);
    }
}

#[rocket::async_test]
async fn organizations_are_fully_isolated() {
    let c = setup().await;
    let a = c.new_org().await;
    let b = c.new_org().await;
    let a_eng = c.user(&a, "network_engineer").await;
    let b_eng = c.user(&b, "network_engineer").await;
    let a_site = c.site(&a_eng, "A site").await;
    let b_site = c.site(&b_eng, "B site").await;
    let a_dev = c.device(&a_eng, a_site, "a-router", "router").await;
    let b_dev = c.device(&b_eng, b_site, "b-router", "router").await;

    // reads: 404, never 403, so existence is not leaked
    for path in [
        format!("/devices/{a_dev}"),
        format!("/sites/{a_site}"),
        format!("/devices/{a_dev}/health"),
        format!("/devices/{a_dev}/neighbors"),
        format!("/devices/{a_dev}/configs"),
    ] {
        assert_eq!(c.get(&b_eng, &path).await.status, 404, "{path}");
    }
    // lists contain only own data
    let list = c.get(&b.admin, "/devices?per_page=100").await;
    let ids: Vec<&str> = list.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![b_dev.to_string()]);
    // writes against foreign objects fail
    assert_eq!(
        c.patch(
            &b_eng,
            &format!("/devices/{a_dev}"),
            json!({"status": "offline"})
        )
        .await
        .status,
        404
    );
    assert_eq!(
        c.delete(&b_eng, &format!("/sites/{a_site}")).await.status,
        404
    );
    // cannot attach to another org's site / device
    assert_eq!(
        c.post(
            &b_eng,
            "/devices",
            json!({"site_id": a_site, "name": "x", "device_type": "router"})
        )
        .await
        .status,
        422
    );
    assert_eq!(c.post(&b_eng, "/links", json!({"device_a_id": b_dev, "device_b_id": a_dev, "a_interface": "e0", "b_interface": "e0"})).await.status, 422);
    assert_eq!(
        c.post(
            &b_eng,
            "/change-requests",
            json!({"title": "cross org", "device_ids": [a_dev]})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &b_eng,
            &format!("/devices/{a_dev}/metrics"),
            json!({"samples": [{"metric": "cpu_percent", "value": 1}]})
        )
        .await
        .status,
        404
    );
    // the database itself refuses cross-organization links (composite foreign keys)
    let bad = sqlx::query("INSERT INTO links (id,org_id,device_a_id,device_b_id,a_interface,b_interface) VALUES ($1,$2,$3,$4,'e1','e1')").bind(Uuid::new_v4()).bind(b.id).bind(b_dev).bind(a_dev).execute(&c.pool).await;
    assert!(bad.is_err(), "cross-org link must violate the composite FK");
    // users and audit are scoped too
    let users = c.get(&b.admin, "/users?per_page=100").await;
    assert!(users.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|u| u["org_id"] == b.id.to_string()));
    assert_eq!(
        c.get(&b.admin, &format!("/users/{}", Uuid::new_v4()))
            .await
            .status,
        404
    );
    let audit = c.get(&b.admin, "/audit-logs?per_page=100").await;
    assert!(audit.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["org_id"] == b.id.to_string()));
    // topology only shows own nodes
    let topo = c.get(&b.admin, "/topology").await;
    assert_eq!(topo.body["nodes"].as_array().unwrap().len(), 1);
}

#[rocket::async_test]
async fn platform_admin_context_and_org_admin_limits() {
    let c = setup().await;
    let org = c.new_org().await;
    // platform admin without context cannot hit org-scoped endpoints
    let r = c.get(&c.pa, "/sites").await;
    assert_eq!(r.status, 400);
    // with context it works, and unknown org is 404
    let r = c
        .call_h(Method::Get, "/sites", Some(&c.pa), None, Some(org.id))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        c.call_h(
            Method::Get,
            "/sites",
            Some(&c.pa),
            None,
            Some(Uuid::new_v4())
        )
        .await
        .status,
        404
    );
    // org admins cannot spoof the header to enter another organization
    let other = c.new_org().await;
    let other_site = {
        let eng = c.user(&other, "network_engineer").await;
        c.site(&eng, "Other").await
    };
    let spoof = c
        .call_h(
            Method::Get,
            "/sites",
            Some(&org.admin),
            None,
            Some(other.id),
        )
        .await;
    assert!(spoof.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["id"] != other_site.to_string()));
    // org admin cannot manage organizations or create platform admins
    assert_eq!(c.get(&org.admin, "/organizations").await.status, 403);
    let pa = c.post(&org.admin, "/users", json!({"email": format!("pa-{}@x.co", uniq()), "password": PASSWORD, "full_name": "x", "role": "platform_admin"})).await;
    assert_eq!(pa.status, 422);
    // deactivating an organization blocks its users
    assert_eq!(
        c.patch(
            &c.pa,
            &format!("/organizations/{}", org.id),
            json!({"is_active": false})
        )
        .await
        .status,
        200
    );
    assert_eq!(c.get(&org.admin, "/sites").await.status, 401);
}

#[rocket::async_test]
async fn user_management_rules() {
    let c = setup().await;
    let org = c.new_org().await;
    let email = format!("dup-{}@test.example", uniq());
    let body = json!({"email": email, "password": PASSWORD, "full_name": "Dup", "role": "auditor"});
    assert_eq!(c.post(&org.admin, "/users", body.clone()).await.status, 201);
    let dup = c.post(&org.admin, "/users", body).await;
    assert_eq!(dup.status, 409);
    assert_eq!(dup.code(), "duplicate");
    // weak passwords and bad input
    let weak = c.post(&org.admin, "/users", json!({"email": "w@test.example", "password": "short1", "full_name": "W", "role": "auditor"})).await;
    assert_eq!(weak.status, 422);
    let bad_role = c.post(&org.admin, "/users", json!({"email": "r@test.example", "password": PASSWORD, "full_name": "W", "role": "god"})).await;
    assert_eq!(bad_role.status, 422);
    assert!(bad_role.body["error"]["details"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["field"] == "role"));
    // admin cannot demote or deactivate themselves; last admin is protected
    let me = c.get(&org.admin, "/auth/me").await;
    let my_id = me.body["user"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c.patch(
            &org.admin,
            &format!("/users/{my_id}"),
            json!({"role": "auditor"})
        )
        .await
        .status,
        409
    );
    let (second_id, second) = c.user_full(&org, "org_admin").await;
    // second admin demotes first admin -> allowed (still one admin left); then cannot remove the last
    assert_eq!(
        c.patch(
            &second,
            &format!("/users/{my_id}"),
            json!({"role": "auditor"})
        )
        .await
        .status,
        200
    );
    let last = c
        .patch(
            &c.pa.clone(),
            &format!("/users/{second_id}"),
            json!({"is_active": false}),
        )
        .await;
    assert_eq!(last.status, 400, "platform admin needs org context");
    let last = c
        .call_h(
            Method::Patch,
            &format!("/users/{second_id}"),
            Some(&c.pa),
            Some(json!({"is_active": false})),
            Some(org.id),
        )
        .await;
    assert_eq!(last.status, 409);
    assert_eq!(last.code(), "last_admin");
    // password change
    let wrong = c
        .post(
            &second,
            "/auth/change-password",
            json!({"current_password": "nope", "new_password": "NewPass12345"}),
        )
        .await;
    assert_eq!(wrong.status, 403);
    assert_eq!(
        c.post(
            &second,
            "/auth/change-password",
            json!({"current_password": PASSWORD, "new_password": "NewPass12345"})
        )
        .await
        .status,
        200
    );
}

#[rocket::async_test]
async fn api_errors_are_consistent_json() {
    let c = setup().await;
    let org = c.new_org().await;
    let r = c
        .call(
            Method::Post,
            "/sites",
            Some(&org.admin),
            Some(json!({"name": 5})),
        )
        .await;
    assert!(r.status == 422 || r.status == 400);
    assert_eq!(
        r.body["error"]["code"].is_string(),
        true,
        "malformed body still yields the JSON error envelope: {}",
        r.body
    );
    let nf = c.get(&org.admin, "/does-not-exist").await;
    assert_eq!(nf.status, 404);
    assert_eq!(nf.code(), "not_found");
    let bad_uuid = c.get(&org.admin, "/devices/not-a-uuid").await;
    assert_eq!(
        bad_uuid.status, 422,
        "malformed path ids are rejected as unparsable input"
    );
    assert_eq!(bad_uuid.code(), "validation_failed");
    let v = c
        .post(
            &org.admin,
            "/sites",
            json!({"name": "", "code": "bad code"}),
        )
        .await;
    assert_eq!(v.status, 422);
    assert_eq!(
        v.body["error"]["details"].as_array().unwrap().len(),
        2,
        "all field errors reported together"
    );
    let h = c.call(Method::Get, "/health", None, None).await;
    assert_eq!(h.status, 200);
    let rd = c.call(Method::Get, "/ready", None, None).await;
    assert_eq!(rd.status, 200);
    assert!(rd.body["migrations_applied"].as_i64().unwrap() >= 1);
}
