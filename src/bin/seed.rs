//! Seeds a realistic demo dataset. Idempotent: does nothing if the demo organization already exists.
//! Usage: `cargo run --bin seed` (uses DATABASE_URL, optional SEED_PASSWORD).
use chrono::{Duration, Utc};
use netops_control::{auth::hash_password, connect, MIGRATOR};
use serde_json::json;
use sqlx::PgPool;
use std::collections::HashMap;
use uuid::Uuid;

const CFG_CORE_V1: &str = "hostname core-rtr-01\nenable secret 9 $9$demoHash1\nsnmp-server community n3t0ps-ro RO\ninterface TenGigabitEthernet0/0/1\n description uplink-to-fw-01\n ip address 10.0.0.1 255.255.255.252\nrouter ospf 1\n network 10.0.0.0 0.0.255.255 area 0\n";
const CFG_CORE_V2: &str = "hostname core-rtr-01\nenable secret 9 $9$demoHash1\nsnmp-server community n3t0ps-ro RO\ninterface TenGigabitEthernet0/0/1\n description uplink-to-fw-01\n ip address 10.0.0.1 255.255.255.252\n mtu 9000\nrouter ospf 1\n router-id 10.255.0.1\n network 10.0.0.0 0.0.255.255 area 0\n";
const CFG_FW_V1: &str = "hostname fw-hq-01\nadmin password $demoFwPass1\nzone trust\nzone untrust\npolicy 10 permit trust untrust any any\npolicy 20 deny any any log\n";
const CFG_FW_V2: &str = "hostname fw-hq-01\nadmin password $demoFwPass1\nzone trust\nzone untrust\nzone dmz\npolicy 10 permit trust untrust any any\npolicy 15 permit untrust dmz tcp 443\npolicy 20 deny any any log\n";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    let url = std::env::var("DATABASE_URL")?;
    let password = std::env::var("SEED_PASSWORD").unwrap_or_else(|_| "NetOpsDemo2026!".into());
    let pool = connect(&url).await?;
    MIGRATOR.run(&pool).await?;
    let exists: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM organizations WHERE slug='meridian-networks'")
            .fetch_optional(&pool)
            .await?;
    if exists.is_some() {
        println!("Seed data already present - nothing to do.");
        return Ok(());
    }
    let hash = hash_password(&password).map_err(|_| "hash failed")?;
    seed(&pool, &hash).await?;
    println!("Seeded demo data. All demo accounts use password: {password}");
    println!("  platform admin : platform.admin@netops.example (send X-Organization-Id for org endpoints)");
    for (e, r) in [
        ("admin@meridian.example", "org_admin"),
        ("engineer@meridian.example", "network_engineer"),
        ("manager@meridian.example", "operations_manager"),
        ("responder@meridian.example", "incident_responder"),
        ("auditor@meridian.example", "auditor"),
    ] {
        println!("  {r:<20}: {e}");
    }
    Ok(())
}

async fn seed(pool: &PgPool, hash: &str) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let org = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations (id,name,slug) VALUES ($1,'Meridian Networks','meridian-networks')").bind(org).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO users (id,org_id,email,password_hash,full_name,role) VALUES ($1,NULL,'platform.admin@netops.example',$2,'Platform Administrator','platform_admin')").bind(Uuid::new_v4()).bind(hash).execute(&mut *tx).await?;
    let mut users: HashMap<&str, Uuid> = HashMap::new();
    for (key, email, name, role) in [
        (
            "admin",
            "admin@meridian.example",
            "Amelia Hart",
            "org_admin",
        ),
        (
            "eng",
            "engineer@meridian.example",
            "Noah Okafor",
            "network_engineer",
        ),
        (
            "eng2",
            "priya.engineer@meridian.example",
            "Priya Raman",
            "network_engineer",
        ),
        (
            "mgr",
            "manager@meridian.example",
            "Marcus Lindqvist",
            "operations_manager",
        ),
        (
            "resp",
            "responder@meridian.example",
            "Sofia Alvarez",
            "incident_responder",
        ),
        ("aud", "auditor@meridian.example", "Daniel Wu", "auditor"),
    ] {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO users (id,org_id,email,password_hash,full_name,role) VALUES ($1,$2,$3,$4,$5,$6)").bind(id).bind(org).bind(email).bind(hash).bind(name).bind(role).execute(&mut *tx).await?;
        users.insert(key, id);
    }
    // sites
    let mut sites: HashMap<&str, Uuid> = HashMap::new();
    for (key, code, name, ty, city, country, tz) in [
        (
            "hq",
            "HQ-LON",
            "London Headquarters",
            "headquarters",
            "London",
            "United Kingdom",
            "Europe/London",
        ),
        (
            "dc1",
            "DC-FRA",
            "Frankfurt Data Center",
            "datacenter",
            "Frankfurt",
            "Germany",
            "Europe/Berlin",
        ),
        (
            "dc2",
            "DC-AMS",
            "Amsterdam Data Center",
            "datacenter",
            "Amsterdam",
            "Netherlands",
            "Europe/Amsterdam",
        ),
        (
            "br1",
            "BR-MAN",
            "Manchester Branch",
            "branch",
            "Manchester",
            "United Kingdom",
            "Europe/London",
        ),
        (
            "br2",
            "BR-DUB",
            "Dublin Branch",
            "branch",
            "Dublin",
            "Ireland",
            "Europe/Dublin",
        ),
    ] {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO sites (id,org_id,name,code,site_type,city,country,timezone) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)").bind(id).bind(org).bind(name).bind(code).bind(ty).bind(city).bind(country).bind(tz).execute(&mut *tx).await?;
        sites.insert(key, id);
    }
    // devices: (key, site, name, type, vendor, model, ip, os, status, criticality)
    let mut devs: HashMap<&str, Uuid> = HashMap::new();
    let defs = [
        (
            "core1",
            "hq",
            "core-rtr-01",
            "router",
            "Cisco",
            "ASR 1001-X",
            "10.0.0.1",
            "IOS-XE 17.9",
            "active",
            "critical",
        ),
        (
            "core2",
            "hq",
            "core-rtr-02",
            "router",
            "Cisco",
            "ASR 1001-X",
            "10.0.0.5",
            "IOS-XE 17.9",
            "active",
            "critical",
        ),
        (
            "fw1",
            "hq",
            "fw-hq-01",
            "firewall",
            "Palo Alto",
            "PA-3220",
            "10.0.1.1",
            "PAN-OS 11.0",
            "active",
            "critical",
        ),
        (
            "sw1",
            "hq",
            "sw-hq-dist-01",
            "switch",
            "Juniper",
            "EX4300",
            "10.0.2.1",
            "Junos 22.4",
            "active",
            "high",
        ),
        (
            "sw2",
            "hq",
            "sw-hq-access-01",
            "switch",
            "Juniper",
            "EX2300",
            "10.0.2.11",
            "Junos 22.4",
            "active",
            "medium",
        ),
        (
            "ap1",
            "hq",
            "ap-hq-floor1",
            "access_point",
            "Aruba",
            "AP-515",
            "10.0.3.21",
            "ArubaOS 8.10",
            "active",
            "low",
        ),
        (
            "dcr1",
            "dc1",
            "dc-fra-rtr-01",
            "router",
            "Juniper",
            "MX204",
            "10.10.0.1",
            "Junos 22.4",
            "active",
            "critical",
        ),
        (
            "dcsw1",
            "dc1",
            "dc-fra-spine-01",
            "switch",
            "Arista",
            "7050SX3",
            "10.10.1.1",
            "EOS 4.30",
            "active",
            "critical",
        ),
        (
            "dcsw2",
            "dc1",
            "dc-fra-spine-02",
            "switch",
            "Arista",
            "7050SX3",
            "10.10.1.2",
            "EOS 4.30",
            "active",
            "critical",
        ),
        (
            "dcfw1",
            "dc1",
            "dc-fra-fw-01",
            "firewall",
            "Fortinet",
            "FortiGate 600F",
            "10.10.2.1",
            "FortiOS 7.4",
            "active",
            "high",
        ),
        (
            "lb1",
            "dc1",
            "dc-fra-lb-01",
            "load_balancer",
            "F5",
            "BIG-IP i5800",
            "10.10.3.1",
            "TMOS 16.1",
            "active",
            "high",
        ),
        (
            "srv1",
            "dc1",
            "dc-fra-srv-app01",
            "server",
            "Dell",
            "PowerEdge R650",
            "10.10.4.11",
            "Ubuntu 22.04",
            "active",
            "high",
        ),
        (
            "dcr2",
            "dc2",
            "dc-ams-rtr-01",
            "router",
            "Juniper",
            "MX204",
            "10.20.0.1",
            "Junos 22.4",
            "active",
            "critical",
        ),
        (
            "dcsw3",
            "dc2",
            "dc-ams-spine-01",
            "switch",
            "Arista",
            "7050SX3",
            "10.20.1.1",
            "EOS 4.30",
            "active",
            "high",
        ),
        (
            "dcfw2",
            "dc2",
            "dc-ams-fw-01",
            "firewall",
            "Fortinet",
            "FortiGate 600F",
            "10.20.2.1",
            "FortiOS 7.4",
            "offline",
            "high",
        ),
        (
            "brr1",
            "br1",
            "br-man-rtr-01",
            "router",
            "Cisco",
            "ISR 4331",
            "10.30.0.1",
            "IOS-XE 17.6",
            "active",
            "medium",
        ),
        (
            "brsw1",
            "br1",
            "br-man-sw-01",
            "switch",
            "Cisco",
            "Catalyst 9200",
            "10.30.1.1",
            "IOS-XE 17.6",
            "active",
            "low",
        ),
        (
            "brr2",
            "br2",
            "br-dub-rtr-01",
            "router",
            "Cisco",
            "ISR 4331",
            "10.31.0.1",
            "IOS-XE 17.6",
            "active",
            "medium",
        ),
        (
            "brsw2",
            "br2",
            "br-dub-sw-01",
            "switch",
            "Cisco",
            "Catalyst 9200",
            "10.31.1.1",
            "IOS-XE 17.6",
            "maintenance",
            "low",
        ),
        (
            "old1",
            "br1",
            "br-man-rtr-legacy",
            "router",
            "Cisco",
            "ISR 1941",
            "10.30.0.9",
            "IOS 15.4",
            "decommissioned",
            "low",
        ),
    ];
    for (i, (key, site, name, ty, vendor, model, ip, os, st, crit)) in defs.iter().enumerate() {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO devices (id,org_id,site_id,name,hostname,device_type,vendor,model,serial_number,mgmt_ip,os_version,status,criticality) VALUES ($1,$2,$3,$4,$4,$5,$6,$7,$8,$9::text::inet,$10,$11,$12)")
            .bind(id).bind(org).bind(sites[site]).bind(name).bind(ty).bind(vendor).bind(model).bind(format!("SN{:06}", 480100 + i * 17)).bind(ip).bind(os).bind(st).bind(crit).execute(&mut *tx).await?;
        devs.insert(key, id);
    }
    // links
    for (a, ai, b, bi, ty, bw, st) in [
        ("core1", "Te0/0/1", "fw1", "eth1/1", "fiber", 10000, "up"),
        ("core2", "Te0/0/1", "fw1", "eth1/2", "fiber", 10000, "up"),
        ("core1", "Te0/0/2", "core2", "Te0/0/2", "fiber", 10000, "up"),
        ("core1", "Te0/0/3", "sw1", "xe-0/0/0", "fiber", 10000, "up"),
        ("core2", "Te0/0/3", "sw1", "xe-0/0/1", "fiber", 10000, "up"),
        (
            "sw1",
            "ge-0/0/10",
            "sw2",
            "ge-0/0/48",
            "ethernet",
            1000,
            "up",
        ),
        ("sw2", "ge-0/0/1", "ap1", "eth0", "ethernet", 1000, "up"),
        ("core1", "Gi0/1/0", "dcr1", "xe-0/0/0", "wan", 10000, "up"),
        (
            "core2", "Gi0/1/0", "dcr2", "xe-0/0/0", "wan", 10000, "degraded",
        ),
        ("dcr1", "xe-0/0/1", "dcsw1", "Et49", "fiber", 40000, "up"),
        ("dcr1", "xe-0/0/2", "dcsw2", "Et49", "fiber", 40000, "up"),
        ("dcsw1", "Et1", "dcfw1", "port1", "fiber", 10000, "up"),
        ("dcsw2", "Et1", "dcfw1", "port2", "fiber", 10000, "up"),
        ("dcsw1", "Et2", "lb1", "1.1", "fiber", 10000, "up"),
        ("dcsw2", "Et2", "lb1", "1.2", "fiber", 10000, "up"),
        ("dcsw1", "Et3", "srv1", "eno1", "ethernet", 10000, "up"),
        ("dcr1", "xe-0/0/5", "dcr2", "xe-0/0/5", "wan", 100000, "up"),
        ("dcr2", "xe-0/0/1", "dcsw3", "Et49", "fiber", 40000, "up"),
        ("dcsw3", "Et1", "dcfw2", "port1", "fiber", 10000, "down"),
        ("core1", "Se0/2/0", "brr1", "Se0/0/0", "wan", 200, "up"),
        (
            "brr1", "Gi0/0/1", "brsw1", "Gi1/0/48", "ethernet", 1000, "up",
        ),
        ("core2", "Se0/2/0", "brr2", "Se0/0/0", "vpn", 100, "up"),
        (
            "brr2", "Gi0/0/1", "brsw2", "Gi1/0/48", "ethernet", 1000, "up",
        ),
    ] {
        sqlx::query("INSERT INTO links (id,org_id,device_a_id,device_b_id,a_interface,b_interface,link_type,bandwidth_mbps,status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(Uuid::new_v4()).bind(org).bind(devs[a]).bind(devs[b]).bind(ai).bind(bi).bind(ty).bind(bw).bind(st).execute(&mut *tx).await?;
    }
    // config history
    for (dev, versions) in [
        ("core1", vec![CFG_CORE_V1, CFG_CORE_V2]),
        ("fw1", vec![CFG_FW_V1, CFG_FW_V2]),
    ] {
        for (i, content) in versions.iter().enumerate() {
            let sum = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(content.as_bytes()));
            sqlx::query("INSERT INTO config_versions (id,org_id,device_id,version,content,checksum,comment,author_id,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,now() - ($9 * interval '1 day'))")
                .bind(Uuid::new_v4()).bind(org).bind(devs[dev]).bind(i as i32 + 1).bind(content).bind(sum).bind(if i == 0 { "Initial baseline" } else { "Tuning after review" }).bind(users["eng"]).bind(10 - i as i32 * 6).execute(&mut *tx).await?;
        }
    }
    // change requests: (key, title, type, risk, status, requester, decider, devices)
    let mut crs: HashMap<&str, Uuid> = HashMap::new();
    for (key, title, ty, risk, st, req, dec, ds, rb) in [
        (
            "cr_ospf",
            "Enable OSPF router-id on core routers",
            "normal",
            "medium",
            "implemented",
            "eng",
            Some("mgr"),
            vec!["core1", "core2"],
            Some("Remove router-id and reload OSPF process"),
        ),
        (
            "cr_dmz",
            "Add DMZ zone and HTTPS policy to HQ firewall",
            "normal",
            "high",
            "approved",
            "eng",
            Some("mgr"),
            vec!["fw1"],
            Some("Restore firewall config v1 from backup"),
        ),
        (
            "cr_ios",
            "Upgrade Manchester branch router IOS-XE",
            "standard",
            "low",
            "pending_approval",
            "eng2",
            None,
            vec!["brr1"],
            Some("Boot previous image"),
        ),
        (
            "cr_spine",
            "Replace spine optics in Frankfurt DC",
            "normal",
            "high",
            "pending_approval",
            "eng",
            None,
            vec!["dcsw1", "dcsw2"],
            Some("Reinstall original optics"),
        ),
        (
            "cr_vlan",
            "Re-number legacy VLANs on HQ access switch",
            "normal",
            "medium",
            "rejected",
            "eng2",
            Some("mgr"),
            vec!["sw2"],
            None,
        ),
        (
            "cr_qos",
            "Tune WAN QoS policy for Dublin VPN",
            "normal",
            "low",
            "draft",
            "eng",
            None,
            vec!["brr2"],
            None,
        ),
    ] {
        let id = Uuid::new_v4();
        let decided = dec.map(|d| users[d]);
        sqlx::query("INSERT INTO change_requests (id,org_id,title,description,change_type,risk_level,status,requester_id,decided_by,decided_at,decision_comment,rollback_plan,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,CASE WHEN $9::uuid IS NULL THEN NULL ELSE now() - interval '2 days' END,$10,$11,now() - interval '5 days')")
            .bind(id).bind(org).bind(title).bind(format!("{title}. Includes pre-checks, execution steps and verification.")).bind(ty).bind(risk).bind(st).bind(users[req]).bind(decided)
            .bind(match st { "rejected" => Some("Overlaps with the HQ cabling project; resubmit after 15 Jan"), "approved" | "implemented" => Some("Approved - low blast radius, rollback tested"), _ => None }).bind(rb).execute(&mut *tx).await?;
        for d in ds {
            sqlx::query("INSERT INTO change_request_devices VALUES ($1,$2)")
                .bind(id)
                .bind(devs[d])
                .execute(&mut *tx)
                .await?;
        }
        crs.insert(key, id);
    }
    // maintenance: one completed past (no slots kept), one scheduled for the approved change, one in the future for dc
    let start = Utc::now() + Duration::days(3);
    let w1 = Uuid::new_v4();
    sqlx::query("INSERT INTO maintenance_windows (id,org_id,title,description,change_request_id,starts_at,ends_at,created_by) VALUES ($1,$2,'HQ firewall DMZ rollout','Add DMZ zone; expect 5 min traffic interruption',$3,$4,$5,$6)").bind(w1).bind(org).bind(crs["cr_dmz"]).bind(start).bind(start + Duration::hours(2)).bind(users["mgr"]).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO maintenance_window_devices VALUES ($1,$2,tstzrange($3,$4,'[)'))")
        .bind(w1)
        .bind(devs["fw1"])
        .bind(start)
        .bind(start + Duration::hours(2))
        .execute(&mut *tx)
        .await?;
    let w2 = Uuid::new_v4();
    let s2 = Utc::now() + Duration::days(7);
    sqlx::query("INSERT INTO maintenance_windows (id,org_id,title,description,starts_at,ends_at,created_by) VALUES ($1,$2,'Frankfurt spine firmware review','Quarterly firmware housekeeping',$3,$4,$5)").bind(w2).bind(org).bind(s2).bind(s2 + Duration::hours(4)).bind(users["eng"]).execute(&mut *tx).await?;
    for d in ["dcsw1", "dcsw2"] {
        sqlx::query("INSERT INTO maintenance_window_devices VALUES ($1,$2,tstzrange($3,$4,'[)'))")
            .bind(w2)
            .bind(devs[d])
            .bind(s2)
            .bind(s2 + Duration::hours(4))
            .execute(&mut *tx)
            .await?;
    }
    let w3 = Uuid::new_v4();
    sqlx::query("INSERT INTO maintenance_windows (id,org_id,title,description,starts_at,ends_at,status,created_by) VALUES ($1,$2,'Core OSPF router-id change','Completed during low-traffic hours',now() - interval '4 days',now() - interval '4 days' + interval '2 hours','completed',$3)").bind(w3).bind(org).bind(users["mgr"]).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployments (id,org_id,change_request_id,window_id,status,notes,executed_by,started_at,finished_at) VALUES ($1,$2,$3,$4,'succeeded','Router-id applied; adjacencies stable',$5,now() - interval '4 days',now() - interval '4 days' + interval '40 minutes')").bind(Uuid::new_v4()).bind(org).bind(crs["cr_ospf"]).bind(w3).bind(users["eng"]).execute(&mut *tx).await?;
    // incidents
    for (title, sev, st, dev, site, assignee, hours_ago, resolved) in [
        (
            "Amsterdam firewall unreachable",
            "sev1",
            "investigating",
            "dcfw2",
            "dc2",
            Some("resp"),
            3,
            false,
        ),
        (
            "Degraded WAN link London-Amsterdam",
            "sev2",
            "acknowledged",
            "core2",
            "hq",
            Some("eng"),
            6,
            false,
        ),
        (
            "Intermittent Wi-Fi drops on HQ floor 1",
            "sev3",
            "open",
            "ap1",
            "hq",
            None,
            20,
            false,
        ),
        (
            "Manchester branch BGP flap",
            "sev3",
            "resolved",
            "brr1",
            "br1",
            Some("resp"),
            72,
            true,
        ),
        (
            "Dublin switch port errors",
            "sev4",
            "closed",
            "brsw2",
            "br2",
            Some("eng2"),
            240,
            true,
        ),
    ] {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO incidents (id,org_id,title,description,severity,status,reporter_id,assignee_id,site_id,device_id,resolution_summary,opened_at,resolved_at,closed_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,now() - ($12 * interval '1 hour'),CASE WHEN $13 THEN now() - ($12 * interval '1 hour') + interval '95 minutes' END,CASE WHEN $6='closed' THEN now() - interval '8 days' END)")
            .bind(id).bind(org).bind(title).bind(format!("{title}. Reported by NOC monitoring.")).bind(sev).bind(st).bind(users["mgr"]).bind(assignee.map(|a| users[a])).bind(sites[site]).bind(devs[dev])
            .bind(if resolved { Some("Replaced faulty transceiver; link stable for 24h") } else { None }).bind(hours_ago).bind(resolved).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO incident_updates (id,incident_id,author_id,kind,message) VALUES ($1,$2,$3,'status_change','Incident opened')").bind(Uuid::new_v4()).bind(id).bind(users["mgr"]).execute(&mut *tx).await?;
    }
    // alert rules, metrics, alerts, events
    let mut rules: HashMap<&str, Uuid> = HashMap::new();
    for (key, name, metric, cmp, thr, sev, esc) in [
        (
            "cpu",
            "High CPU utilisation",
            "cpu_percent",
            "gt",
            85.0,
            "warning",
            30,
        ),
        (
            "mem",
            "Critical memory pressure",
            "memory_percent",
            "gt",
            95.0,
            "critical",
            15,
        ),
        (
            "loss",
            "Packet loss on uplink",
            "packet_loss_percent",
            "gt",
            2.0,
            "critical",
            20,
        ),
        (
            "temp",
            "High chassis temperature",
            "temperature_c",
            "gt",
            70.0,
            "warning",
            60,
        ),
    ] {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO alert_rules (id,org_id,name,metric_name,comparator,threshold,severity,escalation_after_minutes) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)").bind(id).bind(org).bind(name).bind(metric).bind(cmp).bind(thr).bind(sev).bind(esc).execute(&mut *tx).await?;
        rules.insert(key, id);
    }
    for (dev, base_cpu, base_mem) in [
        ("core1", 35.0, 52.0),
        ("core2", 41.0, 55.0),
        ("fw1", 48.0, 61.0),
        ("dcr1", 30.0, 45.0),
        ("dcsw1", 22.0, 38.0),
        ("srv1", 62.0, 71.0),
    ] {
        for i in 0..24 {
            let wob = ((i * 7) % 11) as f64;
            for (m, v) in [
                ("cpu_percent", base_cpu + wob),
                ("memory_percent", base_mem + wob / 2.0),
                ("temperature_c", 41.0 + wob / 3.0),
            ] {
                sqlx::query("INSERT INTO metrics (org_id,device_id,metric_name,value,recorded_at) VALUES ($1,$2,$3,$4,now() - ($5 * interval '1 hour'))").bind(org).bind(devs[dev]).bind(m).bind(v).bind(23 - i).execute(&mut *tx).await?;
            }
        }
    }
    for (rule, dev, sev, msg, val, mins, st) in [
        (
            "loss",
            "core2",
            "critical",
            "Packet loss on uplink: packet_loss_percent = 4.6 (threshold gt 2)",
            4.6,
            50,
            "open",
        ),
        (
            "cpu",
            "srv1",
            "warning",
            "High CPU utilisation: cpu_percent = 91 (threshold gt 85)",
            91.0,
            12,
            "open",
        ),
        (
            "temp",
            "dcsw1",
            "warning",
            "High chassis temperature: temperature_c = 72 (threshold gt 70)",
            72.0,
            90,
            "acknowledged",
        ),
    ] {
        sqlx::query("INSERT INTO alerts (id,org_id,rule_id,device_id,severity,status,message,metric_value,triggered_at,acknowledged_by,acknowledged_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,now() - ($9 * interval '1 minute'),CASE WHEN $6='acknowledged' THEN $10 END,CASE WHEN $6='acknowledged' THEN now() - interval '30 minutes' END)")
            .bind(Uuid::new_v4()).bind(org).bind(rules[rule]).bind(devs[dev]).bind(sev).bind(st).bind(msg).bind(val).bind(mins).bind(users["resp"]).execute(&mut *tx).await?;
    }
    for (dev, ty, sev, msg) in [
        (
            "dcfw2",
            "device_unreachable",
            "critical",
            "ICMP and SNMP polling failed for 15 minutes",
        ),
        (
            "core2",
            "interface_flap",
            "warning",
            "Te0/0/1 flapped 3 times in 10 minutes",
        ),
        (
            "brsw2",
            "maintenance_mode",
            "info",
            "Device entered maintenance mode",
        ),
    ] {
        sqlx::query("INSERT INTO device_events (id,org_id,device_id,event_type,severity,message) VALUES ($1,$2,$3,$4,$5,$6)").bind(Uuid::new_v4()).bind(org).bind(devs[dev]).bind(ty).bind(sev).bind(msg).execute(&mut *tx).await?;
    }
    // documentation
    for (title, cat, content, site) in [
        ("Frankfurt DC spine-leaf runbook", "runbook", "## Failure of a spine switch\n1. Confirm BGP sessions on the surviving spine.\n2. Drain traffic with `maintenance mode` on the failed spine.\n3. Open an incident (sev2) and notify the DC on-call.\n", Some("dc1")),
        ("WAN addressing and routing policy", "policy", "All site-to-site links use /30 transfer networks from 10.0.0.0/16. OSPF area 0 in HQ, BGP between data centers.", None),
        ("Vendor support contacts", "vendor", "Cisco TAC contract CSC-44821; Juniper JTAC contract JNP-88217; Fortinet FortiCare FCC-2931.", None),
    ] {
        sqlx::query("INSERT INTO documents (id,org_id,title,category,content,site_id,author_id) VALUES ($1,$2,$3,$4,$5,$6,$7)").bind(Uuid::new_v4()).bind(org).bind(title).bind(cat).bind(content).bind(site.map(|s| sites[s])).bind(users["eng"]).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO audit_logs (org_id,actor_id,actor_email,action,entity_type,entity_id,details) VALUES ($1,$2,'admin@meridian.example','organization.seeded','organization',$1::text,$3)").bind(org).bind(users["admin"]).bind(json!({"note": "demo data loaded"})).execute(&mut *tx).await?;
    tx.commit().await
}
