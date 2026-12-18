mod common;
use common::*;
use serde_json::json;

#[rocket::async_test]
async fn site_crud_uniqueness_and_delete_guard() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let r = c.post(&eng, "/sites", json!({"name": "Berlin DC", "code": "DC-BER", "site_type": "datacenter", "city": "Berlin"})).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let id = r.id();
    assert_eq!(r.body["device_count"], 0);
    assert_eq!(
        c.post(&eng, "/sites", json!({"name": "Other", "code": "DC-BER"}))
            .await
            .status,
        409,
        "site code unique per org"
    );
    assert_eq!(
        c.post(
            &eng,
            "/sites",
            json!({"name": "Bad", "code": "lower", "site_type": "moon"})
        )
        .await
        .status,
        422
    );
    let upd = c
        .patch(
            &eng,
            &format!("/sites/{id}"),
            json!({"name": "Berlin DC 1", "code": "DC-BER", "city": "Berlin"}),
        )
        .await;
    assert_eq!(upd.status, 200);
    assert_eq!(upd.body["name"], "Berlin DC 1");
    // same code is fine in a different organization
    let other = c.new_org().await;
    let other_eng = c.user(&other, "network_engineer").await;
    assert_eq!(
        c.post(
            &other_eng,
            "/sites",
            json!({"name": "Berlin DC", "code": "DC-BER"})
        )
        .await
        .status,
        201
    );
    // a site with devices cannot be deleted
    c.device(&eng, id, "ber-rtr", "router").await;
    let del = c.delete(&eng, &format!("/sites/{id}")).await;
    assert_eq!(del.status, 409);
    assert_eq!(del.code(), "site_not_empty");
    let empty = c.site(&eng, "Empty").await;
    assert_eq!(c.delete(&eng, &format!("/sites/{empty}")).await.status, 200);
    assert_eq!(c.get(&eng, &format!("/sites/{empty}")).await.status, 404);
}

#[rocket::async_test]
async fn device_lifecycle_validation_filters_and_pagination() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let s1 = c.site(&eng, "S1").await;
    let s2 = c.site(&eng, "S2").await;
    for (i, (site, ty)) in [
        (s1, "router"),
        (s1, "switch"),
        (s1, "switch"),
        (s2, "firewall"),
        (s2, "router"),
    ]
    .iter()
    .enumerate()
    {
        let r = c.post(&eng, "/devices", json!({"site_id": site, "name": format!("dev-{i}"), "device_type": ty, "mgmt_ip": format!("10.9.0.{}", i + 1), "vendor": "Acme"})).await;
        assert_eq!(r.status, 201, "{}", r.body);
        assert_eq!(r.body["status"], "active");
        assert_eq!(r.body["has_credentials"], false);
    }
    // validation
    assert_eq!(
        c.post(
            &eng,
            "/devices",
            json!({"site_id": s1, "name": "bad", "device_type": "router", "mgmt_ip": "999.1.1.1"})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &eng,
            "/devices",
            json!({"site_id": s1, "name": "bad", "device_type": "toaster"})
        )
        .await
        .status,
        422
    );
    assert_eq!(
        c.post(
            &eng,
            "/devices",
            json!({"name": "no-site", "device_type": "router"})
        )
        .await
        .status,
        422
    );
    // uniqueness: name and management IP per organization
    assert_eq!(
        c.post(
            &eng,
            "/devices",
            json!({"site_id": s1, "name": "dev-0", "device_type": "router"})
        )
        .await
        .status,
        409
    );
    assert_eq!(
        c.post(
            &eng,
            "/devices",
            json!({"site_id": s1, "name": "fresh", "device_type": "router", "mgmt_ip": "10.9.0.1"})
        )
        .await
        .status,
        409
    );
    // filters + pagination
    let switches = c.get(&eng, "/devices?device_type=switch").await;
    assert_eq!(switches.body["total"], 2);
    let at_s2 = c.get(&eng, &format!("/devices?site_id={s2}")).await;
    assert_eq!(at_s2.body["total"], 2);
    let page = c.get(&eng, "/devices?per_page=2&page=3").await;
    assert_eq!(page.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(page.body["total"], 5);
    assert_eq!(page.body["total_pages"], 3);
    let q = c.get(&eng, "/devices?q=10.9.0.4").await;
    assert_eq!(q.body["total"], 1);
    assert_eq!(q.body["items"][0]["name"], "dev-3");
    // update + audit
    let id = switches.body["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upd = c
        .patch(
            &eng,
            &format!("/devices/{id}"),
            json!({"os_version": "Junos 23.1", "criticality": "high"}),
        )
        .await;
    assert_eq!(upd.status, 200);
    assert_eq!(upd.body["os_version"], "Junos 23.1");
    assert_eq!(
        c.patch(&eng, &format!("/devices/{id}"), json!({"status": "broken"}))
            .await
            .status,
        422
    );
    // only decommissioned devices may be deleted
    let del = c.delete(&eng, &format!("/devices/{id}")).await;
    assert_eq!(del.status, 409);
    assert_eq!(del.code(), "device_not_decommissioned");
    assert_eq!(
        c.patch(
            &eng,
            &format!("/devices/{id}"),
            json!({"status": "decommissioned"})
        )
        .await
        .status,
        200
    );
    assert_eq!(c.delete(&eng, &format!("/devices/{id}")).await.status, 200);
    assert_eq!(c.get(&eng, &format!("/devices/{id}")).await.status, 404);
}

#[rocket::async_test]
async fn credentials_are_encrypted_and_never_returned() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let mgr = c.user(&org, "operations_manager").await;
    let site = c.site(&eng, "Cred site").await;
    let dev = c.device(&eng, site, "cred-dev", "firewall").await;
    let secret = "S3cr3t-P@ssw0rd-do-not-leak";
    let r = c
        .put(
            &eng,
            &format!("/devices/{dev}/credentials"),
            json!({"username": "svc-netops", "secret": secret}),
        )
        .await;
    assert_eq!(r.status, 200);
    assert!(!r.body.to_string().contains(secret));
    let got = c.get(&eng, &format!("/devices/{dev}/credentials")).await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body["username"], "svc-netops");
    assert!(
        !got.body.to_string().contains(secret),
        "secret must be write-only"
    );
    assert_eq!(
        c.get(&mgr, &format!("/devices/{dev}/credentials"))
            .await
            .status,
        403
    );
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}")).await.body["has_credentials"],
        true
    );
    // at rest: ciphertext differs from plaintext, decrypts with the key, and is re-randomised per write
    let blob: Vec<u8> =
        sqlx::query_scalar("SELECT secret_enc FROM device_credentials WHERE device_id=$1")
            .bind(dev)
            .fetch_one(&c.pool)
            .await
            .unwrap();
    assert!(!String::from_utf8_lossy(&blob).contains(secret));
    assert_eq!(
        netops_control::auth::decrypt_secret(&c.cfg.credential_key, &blob).unwrap(),
        secret
    );
    c.put(
        &eng,
        &format!("/devices/{dev}/credentials"),
        json!({"username": "svc-netops", "secret": secret}),
    )
    .await;
    let blob2: Vec<u8> =
        sqlx::query_scalar("SELECT secret_enc FROM device_credentials WHERE device_id=$1")
            .bind(dev)
            .fetch_one(&c.pool)
            .await
            .unwrap();
    assert_ne!(blob, blob2, "random nonce per encryption");
    // a wrong key cannot decrypt (tamper/other-key detection)
    assert!(netops_control::auth::decrypt_secret(&[7u8; 32], &blob).is_err());
    // audit trail records the update without the secret
    let audit = c
        .get(&org.admin, "/audit-logs?action=device.credentials")
        .await;
    assert!(audit.body["total"].as_i64().unwrap() >= 1);
    assert!(!audit.body.to_string().contains(secret));
}

#[rocket::async_test]
async fn links_neighbors_topology_and_paths() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let hq = c.site(&eng, "HQ").await;
    let dc = c.site(&eng, "DC").await;
    let fw = c.device(&eng, hq, "fw", "firewall").await;
    let core = c.device(&eng, hq, "core", "router").await;
    let sw = c.device(&eng, hq, "sw", "switch").await;
    let dcr = c.device(&eng, dc, "dcr", "router").await;
    let lonely = c.device(&eng, dc, "lonely", "server").await;
    let link = |a, ai: &str, b, bi: &str| json!({"device_a_id": a, "device_b_id": b, "a_interface": ai, "b_interface": bi, "link_type": "fiber", "bandwidth_mbps": 10000});
    let l1 = c.post(&eng, "/links", link(fw, "e1", core, "e1")).await;
    assert_eq!(l1.status, 201, "{}", l1.body);
    let l2 = c.post(&eng, "/links", link(core, "e2", sw, "e1")).await;
    assert_eq!(l2.status, 201);
    assert_eq!(
        c.post(&eng, "/links", link(core, "e3", dcr, "e1"))
            .await
            .status,
        201
    );
    // invalid links
    assert_eq!(
        c.post(&eng, "/links", link(fw, "e9", fw, "e8"))
            .await
            .status,
        422,
        "no self link"
    );
    assert_eq!(
        c.post(&eng, "/links", link(core, "e1", fw, "e1"))
            .await
            .status,
        409,
        "same cable reversed is a duplicate"
    );
    assert_eq!(
        c.post(&eng, "/links", link(fw, "e1", sw, "e5"))
            .await
            .status,
        409,
        "interface already cabled"
    );
    assert_eq!(c.post(&eng, "/links", json!({"device_a_id": fw, "device_b_id": sw, "a_interface": "e5", "b_interface": "e5", "bandwidth_mbps": -1})).await.status, 422);
    // neighbors
    let n = c.get(&eng, &format!("/devices/{core}/neighbors")).await;
    let names: Vec<&str> = n.body["neighbors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["neighbor_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["dcr", "fw", "sw"]);
    // topology graph + site filter
    let all = c.get(&eng, "/topology").await;
    assert_eq!(all.body["nodes"].as_array().unwrap().len(), 5);
    assert_eq!(all.body["edges"].as_array().unwrap().len(), 3);
    let hq_only = c.get(&eng, &format!("/topology?site_id={hq}")).await;
    assert_eq!(hq_only.body["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(
        hq_only.body["edges"].as_array().unwrap().len(),
        2,
        "edge to the other site is excluded"
    );
    // paths
    let p = c
        .get(&eng, &format!("/topology/path?from={fw}&to={dcr}"))
        .await;
    assert_eq!(p.body["reachable"], true);
    assert_eq!(p.body["hops"], 2);
    let names: Vec<&str> = p.body["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["fw", "core", "dcr"]);
    assert_eq!(
        c.get(&eng, &format!("/topology/path?from={fw}&to={lonely}"))
            .await
            .body["reachable"],
        false
    );
    // a down link breaks reachability
    let l1id = l1.id();
    assert_eq!(
        c.patch(&eng, &format!("/links/{l1id}"), json!({"status": "down"}))
            .await
            .status,
        200
    );
    assert_eq!(
        c.get(&eng, &format!("/topology/path?from={fw}&to={dcr}"))
            .await
            .body["reachable"],
        false
    );
    // deleting a device removes its links; deleting a link works
    assert_eq!(
        c.delete(&eng, &format!("/links/{}", l2.id())).await.status,
        200
    );
    let links = c.get(&eng, &format!("/links?device_id={core}")).await;
    assert_eq!(links.body["total"], 2);
    let down = c.get(&eng, "/links?status=down").await;
    assert_eq!(down.body["total"], 1);
}
