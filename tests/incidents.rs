mod common;
use common::*;
use serde_json::json;

struct T {
    org: Org,
    eng: String,
    mgr: String,
    resp: String,
    resp2: String,
    aud: String,
    resp_id: uuid::Uuid,
    dev: uuid::Uuid,
    site: uuid::Uuid,
}

async fn setup_t(c: &Ctx) -> T {
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let (resp_id, resp) = c.user_full(&org, "incident_responder").await;
    let resp2 = c.user(&org, "incident_responder").await;
    let aud = c.user(&org, "auditor").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    T {
        org,
        eng,
        mgr,
        resp,
        resp2,
        aud,
        resp_id,
        dev,
        site,
    }
}

#[rocket::async_test]
async fn full_lifecycle_with_timeline() {
    let c = setup().await;
    let t = setup_t(&c).await;
    let r = c.post(&t.mgr, "/incidents", json!({"title": "Core router down", "severity": "sev1", "device_id": t.dev, "site_id": t.site, "description": "No ping"})).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let id = r.id();
    assert_eq!(r.body["status"], "open");
    assert!(r.body["assignee_id"].is_null());
    let step =
        |status: &'static str| json!({"status": status, "resolution_summary": "Replaced PSU"});
    // responder claims by acknowledging
    let ack = c
        .post(
            &t.resp,
            &format!("/incidents/{id}/status"),
            step("acknowledged"),
        )
        .await;
    assert_eq!(ack.status, 200, "{}", ack.body);
    assert_eq!(
        ack.body["assignee_id"],
        t.resp_id.to_string(),
        "first action claims an unassigned incident"
    );
    for s in ["investigating", "mitigated", "resolved"] {
        let r = c
            .post(&t.resp, &format!("/incidents/{id}/status"), step(s))
            .await;
        assert_eq!(r.status, 200, "{s}: {}", r.body);
    }
    let done = c.get(&t.aud, &format!("/incidents/{id}")).await;
    assert_eq!(done.body["status"], "resolved");
    assert!(done.body["resolved_at"].is_string());
    assert_eq!(done.body["resolution_summary"], "Replaced PSU");
    assert_eq!(
        done.body["timeline"].as_array().unwrap().len(),
        5,
        "opened + 4 transitions"
    );
    // comments are part of the timeline
    assert_eq!(
        c.post(
            &t.resp,
            &format!("/incidents/{id}/updates"),
            json!({"message": "Post-incident notes"})
        )
        .await
        .status,
        201
    );
    // closing requires a manager/admin
    assert_eq!(
        c.post(
            &t.resp,
            &format!("/incidents/{id}/status"),
            json!({"status": "closed"})
        )
        .await
        .status,
        403
    );
    let closed = c
        .post(
            &t.mgr,
            &format!("/incidents/{id}/status"),
            json!({"status": "closed"}),
        )
        .await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    assert!(closed.body["closed_at"].is_string());
    // closed incidents are immutable
    for r in [
        c.patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"severity": "sev4"}),
        )
        .await,
        c.post(
            &t.mgr,
            &format!("/incidents/{id}/status"),
            json!({"status": "investigating"}),
        )
        .await,
        c.post(
            &t.mgr,
            &format!("/incidents/{id}/updates"),
            json!({"message": "late"}),
        )
        .await,
    ] {
        assert_eq!(r.status, 409);
    }
}

#[rocket::async_test]
async fn transition_rules_and_resolution_requirements() {
    let c = setup().await;
    let t = setup_t(&c).await;
    let id = c
        .post(
            &t.mgr,
            "/incidents",
            json!({"title": "Flapping link", "severity": "sev3"}),
        )
        .await
        .id();
    let p = format!("/incidents/{id}/status");
    for bad in ["closed", "resolved", "mitigated", "open"] {
        let r = c
            .post(
                &t.mgr,
                &p,
                json!({"status": bad, "resolution_summary": "x"}),
            )
            .await;
        assert!(
            r.status == 409 || r.status == 422,
            "open -> {bad} must be rejected, got {}",
            r.status
        );
    }
    assert_eq!(
        c.post(&t.mgr, &p, json!({"status": "bogus"})).await.status,
        422
    );
    assert_eq!(
        c.post(&t.mgr, &p, json!({"status": "investigating"}))
            .await
            .status,
        200
    );
    let no_summary = c.post(&t.mgr, &p, json!({"status": "resolved"})).await;
    assert_eq!(no_summary.status, 422, "a resolution summary is mandatory");
    assert_eq!(
        c.post(
            &t.mgr,
            &p,
            json!({"status": "resolved", "resolution_summary": "Reseated cable"})
        )
        .await
        .status,
        200
    );
    // reopening clears the resolved timestamp
    let reopened = c
        .post(
            &t.mgr,
            &p,
            json!({"status": "investigating", "note": "recurred"}),
        )
        .await;
    assert_eq!(reopened.status, 200);
    assert!(reopened.body["resolved_at"].is_null());
    // DB invariant: resolved/closed rows must carry a summary
    let bad =
        sqlx::query("UPDATE incidents SET status='resolved', resolution_summary=NULL WHERE id=$1")
            .bind(id)
            .execute(&c.pool)
            .await;
    assert!(bad.is_err());
}

#[rocket::async_test]
async fn permissions_assignment_and_ownership() {
    let c = setup().await;
    let t = setup_t(&c).await;
    // auditors cannot create or comment, but can read
    assert_eq!(
        c.post(
            &t.aud,
            "/incidents",
            json!({"title": "Nope nope", "severity": "sev4"})
        )
        .await
        .status,
        403
    );
    let id = c
        .post(
            &t.resp,
            "/incidents",
            json!({"title": "Owned by responder", "severity": "sev2"}),
        )
        .await
        .id();
    assert_eq!(c.get(&t.aud, &format!("/incidents/{id}")).await.status, 200);
    assert_eq!(
        c.post(
            &t.aud,
            &format!("/incidents/{id}/updates"),
            json!({"message": "hi"})
        )
        .await
        .status,
        403
    );
    assert_eq!(
        c.post(
            &t.aud,
            &format!("/incidents/{id}/status"),
            json!({"status": "acknowledged"})
        )
        .await
        .status,
        403
    );
    // responder assigns to self on creation is fine; assigning others is not
    let me = c
        .post(
            &t.resp,
            "/incidents",
            json!({"title": "Self assigned", "severity": "sev3", "assignee_id": t.resp_id}),
        )
        .await;
    assert_eq!(me.status, 201);
    let other = c.post(&t.resp, "/incidents", json!({"title": "Assign other", "severity": "sev3", "assignee_id": uuid::Uuid::new_v4()})).await;
    assert_eq!(other.status, 403);
    // a different responder cannot work an incident assigned to someone else; managers can
    assert_eq!(
        c.post(
            &t.resp,
            &format!("/incidents/{id}/status"),
            json!({"status": "acknowledged"})
        )
        .await
        .status,
        200
    );
    let blocked = c
        .post(
            &t.resp2,
            &format!("/incidents/{id}/status"),
            json!({"status": "investigating"}),
        )
        .await;
    assert_eq!(blocked.status, 403);
    assert_eq!(
        c.post(
            &t.mgr,
            &format!("/incidents/{id}/status"),
            json!({"status": "investigating"})
        )
        .await
        .status,
        200
    );
    // assignment needs the assign permission and an eligible user
    assert_eq!(
        c.patch(
            &t.resp2,
            &format!("/incidents/{id}"),
            json!({"assignee_id": t.resp_id})
        )
        .await
        .status,
        403
    );
    let (aud_id, _) = c.user_full(&t.org, "auditor").await;
    assert_eq!(
        c.patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"assignee_id": aud_id})
        )
        .await
        .status,
        422,
        "auditors are not assignable"
    );
    assert_eq!(
        c.patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"assignee_id": uuid::Uuid::new_v4()})
        )
        .await
        .status,
        422
    );
    let ok = c
        .patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"assignee_id": t.resp_id, "severity": "sev1"}),
        )
        .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["severity"], "sev1");
    let kinds: Vec<&str> = ok.body["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"assignment") && kinds.contains(&"severity_change"));
    // optimistic concurrency
    let v = ok.body["version"].as_i64().unwrap();
    assert_eq!(
        c.patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"title": "Renamed", "expected_version": v})
        )
        .await
        .status,
        200
    );
    let stale = c
        .patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"title": "Stale write", "expected_version": v}),
        )
        .await;
    assert_eq!(stale.status, 409);
    assert_eq!(stale.code(), "version_conflict");
    // cross-org users cannot be assigned
    let other_org = c.new_org().await;
    let (foreign, _) = c.user_full(&other_org, "incident_responder").await;
    assert_eq!(
        c.patch(
            &t.mgr,
            &format!("/incidents/{id}"),
            json!({"assignee_id": foreign})
        )
        .await
        .status,
        422
    );
}

#[rocket::async_test]
async fn listing_filters_validation_and_alert_conversion() {
    let c = setup().await;
    let t = setup_t(&c).await;
    for (title, sev) in [("Inc A", "sev1"), ("Inc B", "sev2"), ("Inc C", "sev2")] {
        c.post(
            &t.mgr,
            "/incidents",
            json!({"title": title, "severity": sev, "device_id": t.dev}),
        )
        .await;
    }
    assert_eq!(
        c.get(&t.aud, "/incidents?severity=sev2").await.body["total"],
        2
    );
    assert_eq!(
        c.get(&t.aud, &format!("/incidents?device_id={}", t.dev))
            .await
            .body["total"],
        3
    );
    assert_eq!(c.get(&t.aud, "/incidents?q=inc%20a").await.body["total"], 1);
    assert_eq!(
        c.get(&t.aud, "/incidents?open_only=true").await.body["total"],
        3
    );
    assert_eq!(
        c.get(&t.aud, "/incidents?per_page=2").await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        c.post(
            &t.mgr,
            "/incidents",
            json!({"title": "ab", "severity": "sev9"})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &t.mgr,
            "/incidents",
            json!({"title": "Ghost site", "severity": "sev3", "site_id": uuid::Uuid::new_v4()})
        )
        .await
        .status,
        422
    );
    // alert -> incident, exactly once
    let rule = c.post(&t.mgr, "/alert-rules", json!({"name": "cpu hi", "metric_name": "cpu_percent", "comparator": "gt", "threshold": 90, "severity": "critical"})).await;
    assert_eq!(rule.status, 201);
    let ing = c
        .post(
            &t.eng,
            &format!("/devices/{}/metrics", t.dev),
            json!({"samples": [{"metric": "cpu_percent", "value": 97.5}]}),
        )
        .await;
    let alert = ing.body["alerts_created"][0].as_str().unwrap().to_string();
    let inc = c
        .post_empty(&t.resp, &format!("/alerts/{alert}/incident"))
        .await;
    assert_eq!(inc.status, 201, "{}", inc.body);
    assert_eq!(inc.body["severity"], "sev1");
    assert_eq!(
        c.post_empty(&t.resp, &format!("/alerts/{alert}/incident"))
            .await
            .status,
        409
    );
    let iid = inc.body["incident_id"].as_str().unwrap();
    let got = c.get(&t.aud, &format!("/incidents/{iid}")).await;
    assert_eq!(got.body["device_id"], t.dev.to_string());
    assert_eq!(
        c.get(&t.aud, &format!("/alerts/{alert}")).await.body["incident_id"],
        iid
    );
}
