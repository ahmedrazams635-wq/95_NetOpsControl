mod common;
use common::*;
use serde_json::json;

async fn actors(c: &Ctx) -> (Org, String, String, String) {
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let aud = c.user(&org, "auditor").await;
    (org, eng, mgr, aud)
}

#[rocket::async_test]
async fn approval_happy_path_with_audit_trail() {
    let c = setup().await;
    let (org, eng, mgr, aud) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d1 = c.device(&eng, site, "r1", "router").await;
    let d2 = c.device(&eng, site, "r2", "router").await;
    let r = c.post(&eng, "/change-requests", json!({"title": "Upgrade routers", "description": "IOS upgrade", "risk_level": "medium", "device_ids": [d1, d2, d1]})).await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["status"], "draft");
    assert_eq!(
        r.body["devices"].as_array().unwrap().len(),
        2,
        "duplicate device ids collapse"
    );
    let id = r.id();
    assert_eq!(
        c.post_empty(&eng, &format!("/change-requests/{id}/submit"))
            .await
            .body["status"],
        "pending_approval"
    );
    let ap = c
        .post(
            &mgr,
            &format!("/change-requests/{id}/approve"),
            json!({"comment": "LGTM"}),
        )
        .await;
    assert_eq!(ap.status, 200, "{}", ap.body);
    assert_eq!(ap.body["status"], "approved");
    assert_eq!(ap.body["decision_comment"], "LGTM");
    assert!(ap.body["decided_by"].is_string() && ap.body["decided_at"].is_string());
    // audit: created, submitted, approved - attributed to the right actors
    let a = c
        .get(
            &aud,
            &format!("/audit-logs?entity_type=change_request&entity_id={id}"),
        )
        .await;
    let actions: Vec<&str> = a.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        vec!["change.approved", "change.submitted", "change.created"]
    );
    assert!(a.body["items"][0]["actor_email"]
        .as_str()
        .unwrap()
        .starts_with("operations_manager-"));
    let _ = org;
}

#[rocket::async_test]
async fn rejection_requires_reason_and_is_final() {
    let c = setup().await;
    let (_o, eng, mgr, _a) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    let id = c
        .post(
            &eng,
            "/change-requests",
            json!({"title": "Risky change", "device_ids": [d]}),
        )
        .await
        .id();
    // cannot decide a draft
    let early = c
        .post(&mgr, &format!("/change-requests/{id}/approve"), json!({}))
        .await;
    assert_eq!(early.status, 409);
    assert_eq!(early.code(), "invalid_state");
    c.post_empty(&eng, &format!("/change-requests/{id}/submit"))
        .await;
    assert_eq!(
        c.post(&mgr, &format!("/change-requests/{id}/reject"), json!({}))
            .await
            .status,
        422,
        "reason is mandatory"
    );
    let rej = c
        .post(
            &mgr,
            &format!("/change-requests/{id}/reject"),
            json!({"comment": "Conflicts with freeze"}),
        )
        .await;
    assert_eq!(rej.status, 200);
    assert_eq!(rej.body["status"], "rejected");
    // terminal: no more decisions, no edits, no resubmission, no deployment
    assert_eq!(
        c.post(&mgr, &format!("/change-requests/{id}/approve"), json!({}))
            .await
            .status,
        409
    );
    assert_eq!(
        c.post(
            &mgr,
            &format!("/change-requests/{id}/reject"),
            json!({"comment": "again"})
        )
        .await
        .status,
        409
    );
    assert_eq!(
        c.post_empty(&eng, &format!("/change-requests/{id}/submit"))
            .await
            .status,
        409
    );
    assert_eq!(
        c.patch(
            &eng,
            &format!("/change-requests/{id}"),
            json!({"title": "edited"})
        )
        .await
        .status,
        409
    );
    assert_eq!(
        c.post_empty(&eng, &format!("/change-requests/{id}/cancel"))
            .await
            .status,
        409
    );
    assert_eq!(
        c.post(
            &eng,
            &format!("/change-requests/{id}/deployments"),
            json!({})
        )
        .await
        .status,
        409
    );
}

#[rocket::async_test]
async fn separation_of_duties_and_permissions() {
    let c = setup().await;
    let (org, eng, mgr, aud) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    // a manager's own request cannot be approved by that manager
    let id = c
        .post(
            &mgr,
            "/change-requests",
            json!({"title": "Manager change", "device_ids": [d]}),
        )
        .await
        .id();
    c.post_empty(&mgr, &format!("/change-requests/{id}/submit"))
        .await;
    let selfap = c
        .post(&mgr, &format!("/change-requests/{id}/approve"), json!({}))
        .await;
    assert_eq!(selfap.status, 403);
    assert_eq!(selfap.code(), "self_approval_forbidden");
    // engineers and auditors cannot approve; an org admin (different person) can
    assert_eq!(
        c.post(&eng, &format!("/change-requests/{id}/approve"), json!({}))
            .await
            .status,
        403
    );
    assert_eq!(
        c.post(&aud, &format!("/change-requests/{id}/approve"), json!({}))
            .await
            .status,
        403
    );
    assert_eq!(
        c.post(
            &org.admin,
            &format!("/change-requests/{id}/approve"),
            json!({})
        )
        .await
        .status,
        200
    );
    // the database independently enforces four-eyes
    let other = c
        .post(
            &eng,
            "/change-requests",
            json!({"title": "Another change", "device_ids": [d]}),
        )
        .await
        .id();
    let direct = sqlx::query("UPDATE change_requests SET status='approved', decided_by=requester_id, decided_at=now() WHERE id=$1").bind(other).execute(&c.pool).await;
    assert!(
        direct.is_err(),
        "CHECK constraint must block self-approval even via SQL"
    );
    // others cannot edit/submit/cancel somebody else's draft
    let eng2 = c.user(&org, "network_engineer").await;
    assert_eq!(
        c.patch(
            &eng2,
            &format!("/change-requests/{other}"),
            json!({"title": "hijack"})
        )
        .await
        .status,
        403
    );
    assert_eq!(
        c.post_empty(&eng2, &format!("/change-requests/{other}/submit"))
            .await
            .status,
        403
    );
    assert_eq!(
        c.post_empty(&eng2, &format!("/change-requests/{other}/cancel"))
            .await
            .status,
        403
    );
}

#[rocket::async_test]
async fn submit_validation_rules() {
    let c = setup().await;
    let (_o, eng, _m, _a) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    let none = c
        .post(&eng, "/change-requests", json!({"title": "No devices"}))
        .await
        .id();
    let r = c
        .post_empty(&eng, &format!("/change-requests/{none}/submit"))
        .await;
    assert_eq!(r.status, 422);
    let high = c
        .post(
            &eng,
            "/change-requests",
            json!({"title": "High risk", "risk_level": "high", "device_ids": [d]}),
        )
        .await
        .id();
    let r = c
        .post_empty(&eng, &format!("/change-requests/{high}/submit"))
        .await;
    assert_eq!(r.status, 422);
    assert!(r.body["error"]["details"]
        .to_string()
        .contains("rollback_plan"));
    c.patch(
        &eng,
        &format!("/change-requests/{high}"),
        json!({"rollback_plan": "restore backup"}),
    )
    .await;
    assert_eq!(
        c.post_empty(&eng, &format!("/change-requests/{high}/submit"))
            .await
            .status,
        200
    );
    assert_eq!(
        c.post(&eng, "/change-requests", json!({"title": "x"}))
            .await
            .status,
        422,
        "title too short"
    );
    assert_eq!(
        c.post(
            &eng,
            "/change-requests",
            json!({"title": "Valid title", "risk_level": "extreme"})
        )
        .await
        .status,
        422
    );
}

#[rocket::async_test]
async fn conflicting_concurrent_decisions_have_exactly_one_winner() {
    let c = setup().await;
    let (org, eng, mgr, _a) = actors(&c).await;
    let mgr2 = c.user(&org, "operations_manager").await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    for _ in 0..4 {
        let id = c
            .post(
                &eng,
                "/change-requests",
                json!({"title": "Race", "device_ids": [d]}),
            )
            .await
            .id();
        c.post_empty(&eng, &format!("/change-requests/{id}/submit"))
            .await;
        let (p_ok, p_no) = (
            format!("/change-requests/{id}/approve"),
            format!("/change-requests/{id}/reject"),
        );
        let (a, b) = tokio::join!(
            c.post(&mgr, &p_ok, json!({})),
            c.post(&mgr2, &p_no, json!({"comment": "no"}))
        );
        let mut statuses = [a.status, b.status];
        statuses.sort();
        assert_eq!(statuses, [200, 409], "approve={} reject={}", a.body, b.body);
        let final_status = c.get(&eng, &format!("/change-requests/{id}")).await.body["status"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            final_status,
            if a.status == 200 {
                "approved"
            } else {
                "rejected"
            },
            "stored state matches the winner"
        );
        let decisions: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE entity_id=$1 AND action IN ('change.approved','change.rejected')").bind(id.to_string()).fetch_one(&c.pool).await.unwrap();
        assert_eq!(decisions, 1, "only the winning decision is audited");
    }
}

#[rocket::async_test]
async fn deployment_tracking_updates_change_window_and_devices() {
    let c = setup().await;
    let (_o, eng, mgr, _a) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    let cr = c.approved_change(&eng, &mgr, &[d], "normal").await;
    // a deployment needs a window for non-emergency changes
    let nowin = c
        .post(
            &eng,
            &format!("/change-requests/{cr}/deployments"),
            json!({}),
        )
        .await;
    assert_eq!(nowin.status, 422);
    let w = c.post(&mgr, "/maintenance-windows", json!({"title": "Router upgrade", "starts_at": in_hours(1), "ends_at": in_hours(3), "device_ids": [d], "change_request_id": cr})).await;
    assert_eq!(w.status, 201, "{}", w.body);
    let wid = w.id();
    // responders/auditors cannot deploy
    let resp = c.user(&_o, "incident_responder").await;
    assert_eq!(
        c.post(
            &resp,
            &format!("/change-requests/{cr}/deployments"),
            json!({"window_id": wid})
        )
        .await
        .status,
        403
    );
    let dep = c
        .post(
            &eng,
            &format!("/change-requests/{cr}/deployments"),
            json!({"window_id": wid, "notes": "starting"}),
        )
        .await;
    assert_eq!(dep.status, 201, "{}", dep.body);
    assert_eq!(dep.body["status"], "running");
    assert_eq!(
        c.get(&eng, &format!("/devices/{d}")).await.body["status"],
        "maintenance"
    );
    assert_eq!(
        c.get(&eng, &format!("/maintenance-windows/{wid}"))
            .await
            .body["status"],
        "in_progress"
    );
    // only one running deployment per change
    assert_eq!(
        c.post(
            &eng,
            &format!("/change-requests/{cr}/deployments"),
            json!({"window_id": wid})
        )
        .await
        .status,
        409
    );
    let did = dep.id();
    assert_eq!(
        c.patch(
            &eng,
            &format!("/deployments/{did}"),
            json!({"status": "running"})
        )
        .await
        .status,
        422
    );
    let fin = c
        .patch(
            &eng,
            &format!("/deployments/{did}"),
            json!({"status": "succeeded", "notes": "all good"}),
        )
        .await;
    assert_eq!(fin.status, 200, "{}", fin.body);
    assert!(fin.body["finished_at"].is_string());
    assert_eq!(
        c.get(&eng, &format!("/change-requests/{cr}")).await.body["status"],
        "implemented"
    );
    assert_eq!(
        c.get(&eng, &format!("/devices/{d}")).await.body["status"],
        "active",
        "device returns to service"
    );
    assert_eq!(
        c.get(&eng, &format!("/maintenance-windows/{wid}"))
            .await
            .body["status"],
        "completed"
    );
    assert_eq!(
        c.patch(
            &eng,
            &format!("/deployments/{did}"),
            json!({"status": "failed"})
        )
        .await
        .status,
        409,
        "finished deployments are final"
    );
    let list = c
        .get(&eng, &format!("/deployments?change_request_id={cr}"))
        .await;
    assert_eq!(list.body["total"], 1);
}

#[rocket::async_test]
async fn failed_deployment_and_emergency_change_without_window() {
    let c = setup().await;
    let (_o, eng, mgr, _a) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    let cr = c.approved_change(&eng, &mgr, &[d], "emergency").await;
    let dep = c
        .post(
            &eng,
            &format!("/change-requests/{cr}/deployments"),
            json!({"notes": "hotfix"}),
        )
        .await;
    assert_eq!(
        dep.status, 201,
        "emergency changes may deploy without a window: {}",
        dep.body
    );
    let fin = c
        .patch(
            &eng,
            &format!("/deployments/{}", dep.id()),
            json!({"status": "rolled_back", "notes": "reverted"}),
        )
        .await;
    assert_eq!(fin.status, 200);
    assert_eq!(
        c.get(&eng, &format!("/change-requests/{cr}")).await.body["status"],
        "failed"
    );
}

#[rocket::async_test]
async fn cancel_releases_scheduled_maintenance_and_lists_filter() {
    let c = setup().await;
    let (_o, eng, mgr, _a) = actors(&c).await;
    let site = c.site(&eng, "S").await;
    let d = c.device(&eng, site, "r1", "router").await;
    let cr = c.approved_change(&eng, &mgr, &[d], "normal").await;
    let w = c.post(&mgr, "/maintenance-windows", json!({"title": "Planned work", "starts_at": in_hours(5), "ends_at": in_hours(6), "device_ids": [d], "change_request_id": cr})).await;
    assert_eq!(w.status, 201);
    let cancel = c
        .post_empty(&mgr, &format!("/change-requests/{cr}/cancel"))
        .await;
    assert_eq!(cancel.status, 200);
    assert_eq!(
        c.get(&eng, &format!("/maintenance-windows/{}", w.id()))
            .await
            .body["status"],
        "cancelled"
    );
    // the slot is free again
    let again = c.post(&mgr, "/maintenance-windows", json!({"title": "Replacement", "starts_at": in_hours(5), "ends_at": in_hours(6), "device_ids": [d]})).await;
    assert_eq!(again.status, 201, "{}", again.body);
    // filters
    assert_eq!(
        c.get(&eng, "/change-requests?status=cancelled").await.body["total"],
        1
    );
    assert_eq!(
        c.get(&eng, &format!("/change-requests?device_id={d}"))
            .await
            .body["total"],
        1
    );
    assert_eq!(
        c.get(&eng, "/change-requests?status=draft").await.body["total"],
        0
    );
    assert_eq!(
        c.get(&eng, "/change-requests?q=test").await.body["total"],
        1
    );
}
