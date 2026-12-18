mod common;
use common::*;
use serde_json::json;

async fn base(c: &Ctx) -> (Org, String, String, uuid::Uuid, uuid::Uuid, uuid::Uuid) {
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let site = c.site(&eng, "S").await;
    let a = c.device(&eng, site, "dev-a", "router").await;
    let b = c.device(&eng, site, "dev-b", "switch").await;
    let d = c.device(&eng, site, "dev-c", "switch").await;
    (org, eng, mgr, a, b, d)
}

#[rocket::async_test]
async fn overlapping_windows_conflict_but_adjacent_and_other_devices_do_not() {
    let c = setup().await;
    let (org, eng, mgr, a, b, _d) = base(&c).await;
    let w1 = c.post(&mgr, "/maintenance-windows", json!({"title": "Window one", "starts_at": in_hours(10), "ends_at": in_hours(12), "device_ids": [a]})).await;
    assert_eq!(w1.status, 201, "{}", w1.body);
    // partial overlap on the same device
    let x = c.post(&eng, "/maintenance-windows", json!({"title": "Overlap", "starts_at": in_hours(11), "ends_at": in_hours(13), "device_ids": [a]})).await;
    assert_eq!(x.status, 409);
    assert_eq!(x.code(), "schedule_conflict");
    let conflicts = x.body["error"]["details"]["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["device_name"], "dev-a");
    assert_eq!(conflicts[0]["window_id"], w1.body["id"]);
    // fully contained / containing windows conflict too
    assert_eq!(c.post(&eng, "/maintenance-windows", json!({"title": "Inner", "starts_at": in_hours(10) , "ends_at": in_hours(11), "device_ids": [a]})).await.status, 409);
    assert_eq!(c.post(&eng, "/maintenance-windows", json!({"title": "Outer", "starts_at": in_hours(9), "ends_at": in_hours(20), "device_ids": [a]})).await.status, 409);
    // a conflict on ANY device rejects the whole request atomically: nothing is created, b stays free
    let both = c.post(&eng, "/maintenance-windows", json!({"title": "Both devices", "starts_at": in_hours(11), "ends_at": in_hours(12), "device_ids": [b, a]})).await;
    assert_eq!(both.status, 409);
    let leaked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM maintenance_windows WHERE title='Both devices' AND org_id = $1",
    )
    .bind(org.id)
    .fetch_one(&c.pool)
    .await
    .unwrap();
    assert_eq!(leaked, 0);
    assert_eq!(c.post(&eng, "/maintenance-windows", json!({"title": "b only", "starts_at": in_hours(11), "ends_at": in_hours(12), "device_ids": [b]})).await.status, 201);
    assert_eq!(c.post(&eng, "/maintenance-windows", json!({"title": "Well after", "starts_at": in_hours(48), "ends_at": in_hours(49), "device_ids": [a]})).await.status, 201);
}

#[rocket::async_test]
async fn exact_adjacency_is_allowed() {
    let c = setup().await;
    let (_o, _e, mgr, a, _b, _d) = base(&c).await;
    let t0 = chrono::Utc::now() + chrono::Duration::hours(30);
    let t1 = t0 + chrono::Duration::hours(2);
    let t2 = t1 + chrono::Duration::hours(2);
    let w = |t: &str, s: chrono::DateTime<chrono::Utc>, e: chrono::DateTime<chrono::Utc>| json!({"title": t, "starts_at": s, "ends_at": e, "device_ids": [a]});
    assert_eq!(
        c.post(&mgr, "/maintenance-windows", w("First slot", t0, t1))
            .await
            .status,
        201
    );
    assert_eq!(
        c.post(&mgr, "/maintenance-windows", w("Second slot", t1, t2))
            .await
            .status,
        201,
        "adjacent windows must not conflict"
    );
    assert_eq!(
        c.post(
            &mgr,
            "/maintenance-windows",
            w("Squeezed", t1 - chrono::Duration::minutes(1), t1)
        )
        .await
        .status,
        409
    );
}

#[rocket::async_test]
async fn concurrent_bookings_cannot_double_book_a_device() {
    let c = setup().await;
    let (org, eng, mgr, a, _b, _d) = base(&c).await;
    let t0 = chrono::Utc::now() + chrono::Duration::hours(60);
    for round in 0..3 {
        let s = t0 + chrono::Duration::hours(round * 10);
        let body = |t: &str| json!({"title": t, "starts_at": s, "ends_at": s + chrono::Duration::hours(2), "device_ids": [a]});
        let (r1, r2, r3) = tokio::join!(
            c.post(
                &mgr,
                "/maintenance-windows",
                body(&format!("race-{round}-a"))
            ),
            c.post(
                &eng,
                "/maintenance-windows",
                body(&format!("race-{round}-b"))
            ),
            c.post(
                &mgr,
                "/maintenance-windows",
                body(&format!("race-{round}-c"))
            ),
        );
        let wins = [&r1, &r2, &r3].iter().filter(|r| r.status == 201).count();
        let losses = [&r1, &r2, &r3].iter().filter(|r| r.status == 409).count();
        assert_eq!(
            (wins, losses),
            (1, 2),
            "{} / {} / {}",
            r1.body,
            r2.body,
            r3.body
        );
        // transactional rollback: losers leave no window rows behind (the exclusion constraint aborted them)
        let rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM maintenance_windows WHERE title LIKE $1 AND org_id = $2",
        )
        .bind(format!("race-{round}-%"))
        .bind(org.id)
        .fetch_one(&c.pool)
        .await
        .unwrap();
        assert_eq!(rows, 1);
    }
}

#[rocket::async_test]
async fn lifecycle_cancel_start_complete_and_slot_release() {
    let c = setup().await;
    let (_o, eng, mgr, a, b, _d) = base(&c).await;
    let w = c.post(&mgr, "/maintenance-windows", json!({"title": "Lifecycle", "starts_at": in_hours(2), "ends_at": in_hours(4), "device_ids": [a, b]})).await;
    let id = w.id();
    assert_eq!(w.body["status"], "scheduled");
    assert_eq!(w.body["devices"].as_array().unwrap().len(), 2);
    // cannot complete before starting
    assert_eq!(
        c.post_empty(&mgr, &format!("/maintenance-windows/{id}/complete"))
            .await
            .status,
        409
    );
    let st = c
        .post_empty(&eng, &format!("/maintenance-windows/{id}/start"))
        .await;
    assert_eq!(st.status, 200, "{}", st.body);
    assert_eq!(
        c.get(&eng, &format!("/devices/{a}")).await.body["status"],
        "maintenance"
    );
    assert_eq!(
        c.post_empty(&eng, &format!("/maintenance-windows/{id}/start"))
            .await
            .status,
        409
    );
    let done = c
        .post_empty(&mgr, &format!("/maintenance-windows/{id}/complete"))
        .await;
    assert_eq!(done.status, 200);
    assert_eq!(
        c.get(&eng, &format!("/devices/{a}")).await.body["status"],
        "active"
    );
    assert_eq!(
        c.post_empty(&mgr, &format!("/maintenance-windows/{id}/cancel"))
            .await
            .status,
        409,
        "completed windows are final"
    );
    // slot freed early: the same period can be re-booked
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "Reuse", "starts_at": in_hours(2), "ends_at": in_hours(4), "device_ids": [a]})).await.status, 201);
    // cancel flow
    let w2 = c.post(&mgr, "/maintenance-windows", json!({"title": "To cancel", "starts_at": in_hours(70), "ends_at": in_hours(71), "device_ids": [b]})).await.id();
    assert_eq!(
        c.post_empty(&mgr, &format!("/maintenance-windows/{w2}/cancel"))
            .await
            .body["status"],
        "cancelled"
    );
    assert_eq!(
        c.post_empty(&mgr, &format!("/maintenance-windows/{w2}/start"))
            .await
            .status,
        409
    );
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "After cancel", "starts_at": in_hours(70), "ends_at": in_hours(71), "device_ids": [b]})).await.status, 201);
}

#[rocket::async_test]
async fn validation_permissions_dry_run_and_filters() {
    let c = setup().await;
    let (org, eng, mgr, a, b, d) = base(&c).await;
    let aud = c.user(&org, "auditor").await;
    let resp = c.user(&org, "incident_responder").await;
    let ok = json!({"title": "Perm check", "starts_at": in_hours(100), "ends_at": in_hours(101), "device_ids": [a]});
    assert_eq!(
        c.post(&aud, "/maintenance-windows", ok.clone())
            .await
            .status,
        403
    );
    assert_eq!(
        c.post(&resp, "/maintenance-windows", ok.clone())
            .await
            .status,
        403
    );
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "Reversed", "starts_at": in_hours(5), "ends_at": in_hours(4), "device_ids": [a]})).await.status, 422);
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "In the past", "starts_at": in_hours(-5), "ends_at": in_hours(-4), "device_ids": [a]})).await.status, 422);
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "Too long", "starts_at": in_hours(1), "ends_at": in_hours(24 * 9), "device_ids": [a]})).await.status, 422);
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "No devices", "starts_at": in_hours(1), "ends_at": in_hours(2), "device_ids": []})).await.status, 422);
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "Ghost device", "starts_at": in_hours(1), "ends_at": in_hours(2), "device_ids": [uuid::Uuid::new_v4()]})).await.status, 422);
    // unapproved change requests cannot be scheduled
    let draft = c
        .post(
            &eng,
            "/change-requests",
            json!({"title": "Unapproved", "device_ids": [a]}),
        )
        .await
        .id();
    let r = c.post(&mgr, "/maintenance-windows", json!({"title": "Needs approval", "starts_at": in_hours(1), "ends_at": in_hours(2), "device_ids": [a], "change_request_id": draft})).await;
    assert_eq!(r.status, 409);
    // decommissioned devices are not schedulable
    c.patch(
        &eng,
        &format!("/devices/{d}"),
        json!({"status": "decommissioned"}),
    )
    .await;
    assert_eq!(c.post(&mgr, "/maintenance-windows", json!({"title": "Retired dev", "starts_at": in_hours(1), "ends_at": in_hours(2), "device_ids": [d]})).await.status, 422);
    // dry-run + filters
    let w = c.post(&mgr, "/maintenance-windows", ok).await;
    assert_eq!(w.status, 201);
    let check = c
        .post(
            &aud,
            "/maintenance-windows/check",
            json!({"starts_at": in_hours(100), "ends_at": in_hours(102), "device_ids": [a, b]}),
        )
        .await;
    assert_eq!(check.status, 200, "read-only roles may run the dry-run");
    assert_eq!(check.body["has_conflicts"], true);
    assert_eq!(check.body["conflicts"].as_array().unwrap().len(), 1);
    let free = c
        .post(
            &mgr,
            "/maintenance-windows/check",
            json!({"starts_at": in_hours(200), "ends_at": in_hours(202), "device_ids": [a]}),
        )
        .await;
    assert_eq!(free.body["has_conflicts"], false);
    assert_eq!(
        c.get(&aud, &format!("/maintenance-windows?device_id={a}"))
            .await
            .body["total"],
        1
    );
    assert_eq!(
        c.get(&aud, &format!("/maintenance-windows?device_id={b}"))
            .await
            .body["total"],
        0
    );
    assert_eq!(
        c.get(&aud, "/maintenance-windows?status=scheduled")
            .await
            .body["total"],
        1
    );
    let from = urlenc(&in_hours(99));
    let to = urlenc(&in_hours(103));
    assert_eq!(
        c.get(&aud, &format!("/maintenance-windows?from={from}&to={to}"))
            .await
            .body["total"],
        1
    );
    assert_eq!(
        c.get(&aud, "/maintenance-windows?from=yesterday")
            .await
            .status,
        422
    );
}

fn urlenc(s: &str) -> String {
    s.replace('+', "%2B").replace(':', "%3A")
}
