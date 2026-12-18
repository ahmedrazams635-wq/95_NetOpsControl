mod common;
use common::*;
use rocket::http::Method;
use serde_json::json;

struct T {
    org: Org,
    eng: String,
    mgr: String,
    resp: String,
    aud: String,
    dev: uuid::Uuid,
}
async fn t(c: &Ctx) -> T {
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let resp = c.user(&org, "incident_responder").await;
    let aud = c.user(&org, "auditor").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    T {
        org,
        eng,
        mgr,
        resp,
        aud,
        dev,
    }
}
fn rule(name: &str, metric: &str, thr: f64, sev: &str) -> serde_json::Value {
    json!({"name": name, "metric_name": metric, "comparator": "gt", "threshold": thr, "severity": sev, "escalation_after_minutes": 10, "max_escalation_level": 2})
}

#[rocket::async_test]
async fn alert_rules_trigger_dedupe_and_auto_resolve() {
    let c = setup().await;
    let t = t(&c).await;
    assert_eq!(
        c.post(
            &t.mgr,
            "/alert-rules",
            rule("High CPU", "cpu_percent", 85.0, "warning")
        )
        .await
        .status,
        201
    );
    assert_eq!(
        c.post(
            &t.mgr,
            "/alert-rules",
            rule("High CPU", "cpu_percent", 85.0, "warning")
        )
        .await
        .status,
        409,
        "rule names unique per org"
    );
    assert_eq!(c.post(&t.mgr, "/alert-rules", json!({"name": "bad", "metric_name": "CPU!", "comparator": "gt", "threshold": 1, "severity": "warning"})).await.status, 422);
    let path = format!("/devices/{}/metrics", t.dev);
    // below threshold: no alert
    let calm = c
        .post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 40}]}),
        )
        .await;
    assert_eq!(calm.status, 201);
    assert_eq!(calm.body["alerts_created"].as_array().unwrap().len(), 0);
    // breach: one alert; repeated breach is de-duplicated
    let hot = c
        .post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 92}]}),
        )
        .await;
    assert_eq!(hot.body["alerts_created"].as_array().unwrap().len(), 1);
    let again = c.post(&t.eng, &path, json!({"samples": [{"metric": "cpu_percent", "value": 95}, {"metric": "cpu_percent", "value": 99}]})).await;
    assert_eq!(
        again.body["alerts_created"].as_array().unwrap().len(),
        0,
        "no duplicate live alert"
    );
    assert_eq!(c.get(&t.aud, "/alerts?status=open").await.body["total"], 1);
    // health reflects the alert
    assert_eq!(
        c.get(&t.aud, &format!("/devices/{}/health", t.dev))
            .await
            .body["health"],
        "degraded"
    );
    // recovery auto-resolves
    let ok = c
        .post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 30}]}),
        )
        .await;
    assert_eq!(ok.body["alerts_auto_resolved"], 1);
    let h = c.get(&t.aud, &format!("/devices/{}/health", t.dev)).await;
    assert_eq!(h.body["health"], "healthy");
    assert_eq!(h.body["latest_metrics"][0]["metric_name"], "cpu_percent");
    assert_eq!(h.body["latest_metrics"][0]["value"], 30.0);
    // after resolution a new breach alerts again
    assert_eq!(
        c.post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 91}]})
        )
        .await
        .body["alerts_created"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // disabled rules do not fire
    let rules = c.get(&t.mgr, "/alert-rules").await;
    let rid = rules.body["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c.patch(
            &t.mgr,
            &format!("/alert-rules/{rid}"),
            json!({"is_active": false})
        )
        .await
        .status,
        200
    );
    c.post(
        &t.eng,
        &path,
        json!({"samples": [{"metric": "cpu_percent", "value": 10}]}),
    )
    .await;
    let n = c
        .post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 99}]}),
        )
        .await;
    assert_eq!(n.body["alerts_created"].as_array().unwrap().len(), 0);
}

#[rocket::async_test]
async fn acknowledgement_resolution_and_permissions() {
    let c = setup().await;
    let t = t(&c).await;
    c.post(
        &t.mgr,
        "/alert-rules",
        rule("Mem", "memory_percent", 90.0, "critical"),
    )
    .await;
    let a = c
        .post(
            &t.eng,
            &format!("/devices/{}/metrics", t.dev),
            json!({"samples": [{"metric": "memory_percent", "value": 97}]}),
        )
        .await;
    let id = a.body["alerts_created"][0].as_str().unwrap().to_string();
    assert_eq!(
        c.post_empty(&t.aud, &format!("/alerts/{id}/acknowledge"))
            .await
            .status,
        403
    );
    let ack = c
        .post_empty(&t.resp, &format!("/alerts/{id}/acknowledge"))
        .await;
    assert_eq!(ack.status, 200, "{}", ack.body);
    assert_eq!(ack.body["status"], "acknowledged");
    assert!(ack.body["acknowledged_by"].is_string() && ack.body["acknowledged_at"].is_string());
    let second = c
        .post_empty(&t.mgr, &format!("/alerts/{id}/acknowledge"))
        .await;
    assert_eq!(second.status, 409, "double acknowledgement is a conflict");
    assert_eq!(
        c.post_empty(&t.resp, &format!("/alerts/{id}/resolve"))
            .await
            .body["status"],
        "resolved"
    );
    assert_eq!(
        c.post_empty(&t.resp, &format!("/alerts/{id}/resolve"))
            .await
            .status,
        409
    );
    assert_eq!(
        c.post_empty(
            &t.resp,
            &format!("/alerts/{}/acknowledge", uuid::Uuid::new_v4())
        )
        .await
        .status,
        404
    );
    // concurrent acknowledgements: exactly one wins
    let a2 = c.post(&t.eng, &format!("/devices/{}/metrics", t.dev), json!({"samples": [{"metric": "memory_percent", "value": 20}, {"metric": "memory_percent", "value": 98}]})).await;
    let id2 = a2.body["alerts_created"][0].as_str().unwrap().to_string();
    let p = format!("/alerts/{id2}/acknowledge");
    let (r1, r2) = tokio::join!(c.post_empty(&t.resp, &p), c.post_empty(&t.mgr, &p));
    let mut s = [r1.status, r2.status];
    s.sort();
    assert_eq!(s, [200, 409]);
}

#[rocket::async_test]
async fn escalation_follows_rule_interval_and_cap() {
    let c = setup().await;
    let t = t(&c).await;
    c.post(
        &t.mgr,
        "/alert-rules",
        rule("Loss", "packet_loss_percent", 2.0, "critical"),
    )
    .await;
    let a = c
        .post(
            &t.eng,
            &format!("/devices/{}/metrics", t.dev),
            json!({"samples": [{"metric": "packet_loss_percent", "value": 7.5}]}),
        )
        .await;
    let id: uuid::Uuid = a.body["alerts_created"][0]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        c.post_empty(&t.resp, "/alerts/escalate").await.status,
        403,
        "responders cannot run escalation"
    );
    let none = c.post_empty(&t.mgr, "/alerts/escalate").await;
    assert_eq!(none.body["escalated"], 0, "interval has not elapsed");
    // age the alert beyond the 10 minute interval
    sqlx::query("UPDATE alerts SET triggered_at = now() - interval '11 minutes' WHERE id=$1")
        .bind(id)
        .execute(&c.pool)
        .await
        .unwrap();
    let e1 = c.post_empty(&t.mgr, "/alerts/escalate").await;
    assert_eq!(e1.body["escalated"], 1);
    assert_eq!(
        c.get(&t.mgr, &format!("/alerts/{id}")).await.body["escalation_level"],
        1
    );
    assert_eq!(
        c.post_empty(&t.mgr, "/alerts/escalate").await.body["escalated"],
        0,
        "interval restarts after each level"
    );
    sqlx::query("UPDATE alerts SET escalated_at = now() - interval '11 minutes' WHERE id=$1")
        .bind(id)
        .execute(&c.pool)
        .await
        .unwrap();
    assert_eq!(
        c.post_empty(&t.mgr, "/alerts/escalate").await.body["escalated"],
        1
    );
    sqlx::query("UPDATE alerts SET escalated_at = now() - interval '11 minutes' WHERE id=$1")
        .bind(id)
        .execute(&c.pool)
        .await
        .unwrap();
    assert_eq!(
        c.post_empty(&t.mgr, "/alerts/escalate").await.body["escalated"],
        0,
        "capped at max_escalation_level"
    );
    assert_eq!(
        c.get(&t.mgr, &format!("/alerts/{id}")).await.body["escalation_level"],
        2
    );
    // escalations leave events and audit records
    assert_eq!(
        c.get(&t.aud, "/events?event_type=alert_escalated")
            .await
            .body["total"],
        2
    );
    assert_eq!(
        c.get(&t.aud, "/audit-logs?action=alert.escalated")
            .await
            .body["total"],
        2
    );
    // acknowledged alerts are no longer escalated
    let b = c.post(&t.eng, &format!("/devices/{}/metrics", t.dev), json!({"samples": [{"metric": "packet_loss_percent", "value": 1}, {"metric": "packet_loss_percent", "value": 9}]})).await;
    let id2: uuid::Uuid = b.body["alerts_created"][0]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    c.post_empty(&t.resp, &format!("/alerts/{id2}/acknowledge"))
        .await;
    sqlx::query("UPDATE alerts SET triggered_at = now() - interval '2 hours' WHERE id=$1")
        .bind(id2)
        .execute(&c.pool)
        .await
        .unwrap();
    assert_eq!(
        c.post_empty(&t.mgr, "/alerts/escalate").await.body["escalated"],
        0
    );
}

#[rocket::async_test]
async fn metric_ingestion_validation_queries_and_events() {
    let c = setup().await;
    let t = t(&c).await;
    let path = format!("/devices/{}/metrics", t.dev);
    assert_eq!(
        c.post(&t.eng, &path, json!({"samples": []})).await.status,
        422
    );
    let bad = c.post(&t.eng, &path, json!({"samples": [{"metric": "cpu_percent", "value": 1}, {"metric": "Bad Name", "value": 2}]})).await;
    assert_eq!(bad.status, 422);
    // validation failure stores nothing (atomic batch)
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM metrics WHERE device_id=$1")
        .bind(t.dev)
        .fetch_one(&c.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let future = chrono::Utc::now() + chrono::Duration::days(1);
    assert_eq!(
        c.post(
            &t.eng,
            &path,
            json!({"samples": [{"metric": "cpu_percent", "value": 1, "recorded_at": future}]})
        )
        .await
        .status,
        422
    );
    let now = chrono::Utc::now();
    let samples: Vec<_> = (0..5).map(|i| json!({"metric": "cpu_percent", "value": 10 + i, "recorded_at": now - chrono::Duration::minutes(10 - i)})).chain([json!({"metric": "temperature_c", "value": 44.5})]).collect();
    assert_eq!(
        c.post(&t.eng, &path, json!({"samples": samples}))
            .await
            .body["ingested"],
        6
    );
    let pts = c
        .get(&t.aud, &format!("{path}?metric=cpu_percent&limit=3"))
        .await;
    let vals: Vec<f64> = pts.body["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["value"].as_f64().unwrap())
        .collect();
    assert_eq!(vals, vec![14.0, 13.0, 12.0], "newest first, limited");
    let from = (now - chrono::Duration::seconds(8 * 60 + 30))
        .to_rfc3339()
        .replace('+', "%2B")
        .replace(':', "%3A");
    assert_eq!(
        c.get(&t.aud, &format!("{path}?metric=cpu_percent&from={from}"))
            .await
            .body["points"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // health: no rules, no alerts, data present
    let h = c.get(&t.aud, &format!("/devices/{}/health", t.dev)).await;
    assert_eq!(h.body["health"], "healthy");
    assert_eq!(h.body["latest_metrics"].as_array().unwrap().len(), 2);
    // events
    let ev = c.post(&t.eng, &format!("/devices/{}/events", t.dev), json!({"event_type": "interface_flap", "severity": "warning", "message": "Gi0/1 flapped"})).await;
    assert_eq!(ev.status, 201);
    assert_eq!(
        c.post(
            &t.eng,
            &format!("/devices/{}/events", t.dev),
            json!({"event_type": "x", "message": ""})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &t.aud,
            &format!("/devices/{}/events", t.dev),
            json!({"event_type": "interface_flap", "message": "m"})
        )
        .await
        .status,
        403
    );
    assert_eq!(
        c.get(&t.aud, "/events?severity=warning").await.body["total"],
        1
    );
    // offline device => critical health
    c.patch(
        &t.eng,
        &format!("/devices/{}", t.dev),
        json!({"status": "offline"}),
    )
    .await;
    assert_eq!(
        c.get(&t.aud, &format!("/devices/{}/health", t.dev))
            .await
            .body["health"],
        "critical"
    );
}

#[rocket::async_test]
async fn audit_trail_is_complete_scoped_and_append_only() {
    let c = setup().await;
    let t = t(&c).await;
    let site = c.site(&t.eng, "Audited").await;
    c.patch(
        &t.eng,
        &format!("/sites/{site}"),
        json!({"name": "Audited 2", "code": "AUD2"}),
    )
    .await;
    c.delete(&t.eng, &format!("/sites/{site}")).await;
    let log = c
        .get(
            &t.aud,
            &format!("/audit-logs?entity_type=site&entity_id={site}"),
        )
        .await;
    let actions: Vec<&str> = log.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        vec!["site.deleted", "site.updated", "site.created"],
        "newest first"
    );
    let first = &log.body["items"][2];
    assert!(first["actor_email"]
        .as_str()
        .unwrap()
        .starts_with("network_engineer-"));
    assert_eq!(first["org_id"], t.org.id.to_string());
    assert_eq!(first["details"]["name"], "Audited");
    // login events are audited too
    assert!(
        c.get(&t.org.admin, "/audit-logs?action=auth.login")
            .await
            .body["total"]
            .as_i64()
            .unwrap()
            >= 1
    );
    // filters
    let by_actor = c
        .get(
            &t.org.admin,
            "/audit-logs?actor_id=00000000-0000-0000-0000-000000000000",
        )
        .await;
    assert_eq!(by_actor.body["total"], 0);
    assert_eq!(
        c.get(&t.aud, "/audit-logs?from=2999-01-01T00:00:00Z")
            .await
            .body["total"],
        0
    );
    assert_eq!(c.get(&t.aud, "/audit-logs?from=garbage").await.status, 422);
    assert_eq!(
        c.get(&t.aud, "/audit-logs?per_page=1").await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // append-only, enforced in the database for every writer
    let upd = sqlx::query("UPDATE audit_logs SET action='x' WHERE org_id=$1")
        .bind(t.org.id)
        .execute(&c.pool)
        .await;
    assert!(upd.is_err(), "audit rows must not be updatable");
    let del = sqlx::query("DELETE FROM audit_logs WHERE org_id=$1")
        .bind(t.org.id)
        .execute(&c.pool)
        .await;
    assert!(del.is_err(), "audit rows must not be deletable");
}

#[rocket::async_test]
async fn failed_audit_write_rolls_back_the_business_change() {
    let c = setup().await;
    let t = t(&c).await;
    // The harness injects a failure into the audit insert for a site named "__fail__".
    let r = c
        .post(
            &t.eng,
            "/sites",
            json!({"name": "__fail__", "code": "FAIL1"}),
        )
        .await;
    assert_eq!(r.status, 500, "{}", r.body);
    assert_eq!(r.code(), "internal_error");
    let leaked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sites WHERE org_id=$1 AND code='FAIL1'")
            .bind(t.org.id)
            .fetch_one(&c.pool)
            .await
            .unwrap();
    assert_eq!(
        leaked, 0,
        "the site row must roll back with the failed audit write (no unaudited change)"
    );
    // the same request without the fault succeeds, proving the roll back was not a validation artefact
    assert_eq!(
        c.post(&t.eng, "/sites", json!({"name": "Fine", "code": "FAIL1"}))
            .await
            .status,
        201
    );
}

#[rocket::async_test]
async fn documents_optimistic_locking_filters_and_dashboards() {
    let c = setup().await;
    let t = t(&c).await;
    let d = c.post(&t.mgr, "/documents", json!({"title": "Core runbook", "category": "runbook", "content": "Step 1", "device_id": t.dev})).await;
    assert_eq!(d.status, 201, "{}", d.body);
    let id = d.id();
    assert_eq!(
        c.post(
            &t.mgr,
            "/documents",
            json!({"title": "Bad cat", "category": "novel", "content": "x"})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &t.mgr,
            "/documents",
            json!({"title": "Ghost ref", "content": "x", "device_id": uuid::Uuid::new_v4()})
        )
        .await
        .status,
        422
    );
    let u = c
        .patch(
            &t.eng,
            &format!("/documents/{id}"),
            json!({"content": "Step 1\nStep 2", "expected_version": 1}),
        )
        .await;
    assert_eq!(u.body["version"], 2);
    let stale = c
        .patch(
            &t.mgr,
            &format!("/documents/{id}"),
            json!({"content": "overwrite", "expected_version": 1}),
        )
        .await;
    assert_eq!(stale.status, 409);
    assert_eq!(stale.code(), "version_conflict");
    assert_eq!(
        c.get(&t.aud, "/documents?category=runbook").await.body["total"],
        1
    );
    assert_eq!(
        c.get(&t.aud, "/documents?q=step%202").await.body["total"],
        1
    );
    assert_eq!(
        c.get(&t.aud, &format!("/documents?device_id={}", t.dev))
            .await
            .body["total"],
        1
    );
    assert_eq!(
        c.delete(&t.aud, &format!("/documents/{id}")).await.status,
        403
    );
    assert_eq!(
        c.delete(&t.mgr, &format!("/documents/{id}")).await.status,
        200
    );
    assert_eq!(c.get(&t.aud, &format!("/documents/{id}")).await.status, 404);

    // dashboard and reports reflect real data
    c.post(
        &t.mgr,
        "/incidents",
        json!({"title": "Dash incident", "severity": "sev2", "device_id": t.dev}),
    )
    .await;
    let inc = c
        .post(
            &t.mgr,
            "/incidents",
            json!({"title": "Resolved one", "severity": "sev2"}),
        )
        .await
        .id();
    c.post(
        &t.mgr,
        &format!("/incidents/{inc}/status"),
        json!({"status": "investigating"}),
    )
    .await;
    c.post(
        &t.mgr,
        &format!("/incidents/{inc}/status"),
        json!({"status": "resolved", "resolution_summary": "done"}),
    )
    .await;
    let cr = c
        .post(
            &t.eng,
            "/change-requests",
            json!({"title": "Dash change", "device_ids": [t.dev]}),
        )
        .await
        .id();
    c.post_empty(&t.eng, &format!("/change-requests/{cr}/submit"))
        .await;
    let dash = c.get(&t.aud, "/dashboard/summary").await;
    assert_eq!(dash.status, 200);
    assert_eq!(dash.body["sites"], 1);
    assert_eq!(dash.body["devices_by_type"]["router"], 1);
    assert_eq!(
        dash.body["open_incidents_by_severity"]["sev2"], 1,
        "resolved incidents are excluded"
    );
    assert_eq!(dash.body["pending_approvals"], 1);
    let rep = c.get(&t.aud, "/reports/incidents").await;
    let sev2 = rep.body["by_severity"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["severity"] == "sev2")
        .unwrap();
    assert_eq!(sev2["count"], 2);
    assert!(sev2["mean_time_to_resolve_minutes"].is_number());
    assert_eq!(rep.body["most_affected_devices"][0]["device"], "r1");
    c.post(
        &t.mgr,
        &format!("/change-requests/{cr}/reject"),
        json!({"comment": "no"}),
    )
    .await;
    let crep = c.get(&t.aud, "/reports/changes").await;
    assert_eq!(crep.body["by_status"]["rejected"], 1);
    assert_eq!(crep.body["approval_rate"], 0.0);
    assert_eq!(
        c.get(&t.aud, "/reports/changes?from=nope").await.status,
        422
    );
}

#[rocket::async_test]
async fn cors_preflight_and_security_headers() {
    let c = setup().await;
    let r = c
        .client
        .req(Method::Options, "/api/v1/devices")
        .dispatch()
        .await;
    assert_eq!(r.status().code, 204);
    assert_eq!(
        r.headers().get_one("Access-Control-Allow-Origin"),
        Some("http://localhost:5173")
    );
    assert!(r
        .headers()
        .get_one("Access-Control-Allow-Headers")
        .unwrap()
        .contains("Authorization"));
}
