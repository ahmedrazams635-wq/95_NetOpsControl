mod common;
use common::*;
use serde_json::json;

const V1: &str = "hostname r1\nenable secret 9 $9$abcdef\nsnmp-server community topsecret RO\ninterface Gi0/1\n description uplink\nrouter ospf 1\n";
const V2: &str = "hostname r1\nenable secret 9 $9$abcdef\nsnmp-server community topsecret RO\ninterface Gi0/1\n description uplink to core\n mtu 9000\nrouter ospf 1\n";

#[rocket::async_test]
async fn versioning_is_sequential_deduplicated_and_immutable() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    let v1 = c
        .post(
            &eng,
            &format!("/devices/{dev}/configs"),
            json!({"content": V1, "comment": "baseline"}),
        )
        .await;
    assert_eq!(v1.status, 201, "{}", v1.body);
    assert_eq!(v1.body["version"], 1);
    assert_eq!(v1.body["checksum"].as_str().unwrap().len(), 64);
    // identical content is rejected rather than creating noise versions
    let dup = c
        .post(
            &eng,
            &format!("/devices/{dev}/configs"),
            json!({"content": V1}),
        )
        .await;
    assert_eq!(dup.status, 409);
    assert_eq!(dup.code(), "config_unchanged");
    let v2 = c
        .post(
            &eng,
            &format!("/devices/{dev}/configs"),
            json!({"content": V2, "comment": "mtu"}),
        )
        .await;
    assert_eq!(v2.body["version"], 2);
    assert_eq!(
        c.post(
            &eng,
            &format!("/devices/{dev}/configs"),
            json!({"content": "   "})
        )
        .await
        .status,
        422
    );
    let list = c.get(&eng, &format!("/devices/{dev}/configs")).await;
    assert_eq!(list.body["total"], 2);
    assert_eq!(list.body["items"][0]["version"], 2, "newest first");
    assert!(
        list.body["items"][0].get("content").is_none(),
        "history list does not ship content"
    );
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/1")).await.body["content"],
        V1
    );
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/latest"))
            .await
            .body["version"],
        2
    );
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/99"))
            .await
            .status,
        404
    );
    // history cannot be rewritten even with direct SQL
    let upd = sqlx::query("UPDATE config_versions SET content='tampered' WHERE device_id=$1")
        .bind(dev)
        .execute(&c.pool)
        .await;
    assert!(upd.is_err(), "config_versions must be immutable");
    // restore = append a new version with old content
    let restored = c
        .post_empty(&eng, &format!("/devices/{dev}/configs/1/restore"))
        .await;
    assert_eq!(restored.status, 201, "{}", restored.body);
    assert_eq!(restored.body["version"], 3);
    assert_eq!(restored.body["content"], V1);
    assert_eq!(restored.body["comment"], "Restore of v1");
    assert_eq!(
        c.post_empty(&eng, &format!("/devices/{dev}/configs/3/restore"))
            .await
            .status,
        409,
        "restoring the current version is a no-op"
    );
}

#[rocket::async_test]
async fn comparison_reports_added_removed_lines() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/diff"))
            .await
            .status,
        404,
        "no versions yet"
    );
    c.post(
        &eng,
        &format!("/devices/{dev}/configs"),
        json!({"content": V1}),
    )
    .await;
    let one = c.get(&eng, &format!("/devices/{dev}/configs/diff")).await;
    assert_eq!(one.status, 409);
    assert_eq!(one.code(), "no_previous_version");
    c.post(
        &eng,
        &format!("/devices/{dev}/configs"),
        json!({"content": V2}),
    )
    .await;
    let d = c.get(&eng, &format!("/devices/{dev}/configs/diff")).await;
    assert_eq!(d.status, 200, "{}", d.body);
    assert_eq!(
        (
            d.body["from_version"].as_i64(),
            d.body["to_version"].as_i64()
        ),
        (Some(1), Some(2))
    );
    assert_eq!(d.body["identical"], false);
    assert_eq!(
        d.body["stats"]["added"], 2,
        "changed description + new mtu line"
    );
    assert_eq!(d.body["stats"]["removed"], 1);
    let changes = d.body["changes"].as_array().unwrap();
    assert!(changes
        .iter()
        .any(|x| x["type"] == "added" && x["text"] == " mtu 9000"));
    assert!(changes
        .iter()
        .any(|x| x["type"] == "removed" && x["text"] == " description uplink"));
    assert!(d.body["unified"].as_str().unwrap().contains("+ mtu 9000"));
    // explicit versions, reverse direction swaps added/removed; same version is identical
    let rev = c
        .get(&eng, &format!("/devices/{dev}/configs/diff?from=2&to=1"))
        .await;
    assert_eq!(rev.body["stats"]["added"], 1);
    assert_eq!(rev.body["stats"]["removed"], 2);
    let same = c
        .get(&eng, &format!("/devices/{dev}/configs/diff?from=2&to=2"))
        .await;
    assert_eq!(same.body["identical"], true);
    assert_eq!(same.body["stats"]["added"], 0);
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/diff?from=1&to=9"))
            .await
            .status,
        404
    );
}

#[rocket::async_test]
async fn secrets_are_redacted_for_read_only_roles() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let aud = c.user(&org, "auditor").await;
    let mgr = c.user(&org, "operations_manager").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    c.post(
        &eng,
        &format!("/devices/{dev}/configs"),
        json!({"content": V1}),
    )
    .await;
    c.post(
        &eng,
        &format!("/devices/{dev}/configs"),
        json!({"content": V2}),
    )
    .await;
    let full = c.get(&eng, &format!("/devices/{dev}/configs/2")).await;
    assert!(full.body["content"].as_str().unwrap().contains("topsecret"));
    for tok in [&aud, &mgr] {
        let red = c.get(tok, &format!("/devices/{dev}/configs/2")).await;
        let body = red.body.to_string();
        assert!(
            !body.contains("topsecret") && !body.contains("$9$abcdef"),
            "{body}"
        );
        assert!(body.contains("hostname r1"));
        let diff = c.get(tok, &format!("/devices/{dev}/configs/diff")).await;
        assert!(!diff.body.to_string().contains("topsecret"));
        assert_eq!(diff.body["redacted"], true);
    }
    assert_eq!(
        c.get(&eng, &format!("/devices/{dev}/configs/diff"))
            .await
            .body["redacted"],
        false
    );
}

#[rocket::async_test]
async fn concurrent_writers_get_distinct_gap_free_versions() {
    let c = setup().await;
    let org = c.new_org().await;
    let eng = c.user(&org, "network_engineer").await;
    let site = c.site(&eng, "S").await;
    let dev = c.device(&eng, site, "r1", "router").await;
    let path = format!("/devices/{dev}/configs");
    let reqs = (0..6).map(|i| {
        c.post(
            &eng,
            &path,
            json!({"content": format!("hostname r1\nvariant {i}\n")}),
        )
    });
    let results = futures_join(reqs).await;
    assert!(
        results.iter().all(|r| r.status == 201),
        "{:?}",
        results.iter().map(|r| r.status).collect::<Vec<_>>()
    );
    let mut versions: Vec<i64> = results
        .iter()
        .map(|r| r.body["version"].as_i64().unwrap())
        .collect();
    versions.sort();
    assert_eq!(versions, vec![1, 2, 3, 4, 5, 6]);
}

/// Poll all futures concurrently without pulling in the `futures` crate.
pub async fn futures_join<F: std::future::Future>(
    it: impl IntoIterator<Item = F>,
) -> Vec<F::Output> {
    let handles: Vec<_> = it.into_iter().map(|f| Box::pin(f)).collect();
    let mut out = Vec::new();
    // `join_all` equivalent using tokio::join over a small, dynamic set
    let mut pending: Vec<std::pin::Pin<Box<F>>> = handles;
    let mut results: Vec<Option<F::Output>> = (0..pending.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut done = true;
        for (i, f) in pending.iter_mut().enumerate() {
            if results[i].is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => results[i] = Some(v),
                    std::task::Poll::Pending => done = false,
                }
            }
        }
        if done {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    for r in results {
        out.push(r.unwrap());
    }
    out
}
