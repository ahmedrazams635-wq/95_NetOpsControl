# NetOps Control API Reference (v1)

Base URL (dev): `http://localhost:8000` · All business endpoints are under **`/api/v1`**. Health probes are at the root.
Format: JSON (`Content-Type: application/json`), UTF-8. IDs are UUIDs. Timestamps are RFC 3339 / ISO-8601 UTC (`2026-12-14T09:55:03.350463Z`).

## 1. Conventions

### Authentication
`POST /api/v1/auth/login` → `access_token` (JWT, HS256, default TTL 60 min, no refresh token in Phase 1). Send `Authorization: Bearer <token>` on every other call. The user's **role and active flags are re-read from the database on every request**, so deactivation/role changes take effect immediately even with a still-valid token.

### Organization context
Every user except `platform_admin` belongs to exactly one organization; all organization-scoped data is automatically limited to it. A **platform admin** has no organization and must send `X-Organization-Id: <org uuid>` on organization-scoped endpoints (otherwise `400 bad_request`; unknown org → `404`). The header is ignored for every other role (it cannot be used to cross organizations).

### Roles
`platform_admin` (PA), `org_admin` (OA), `network_engineer` (NE), `operations_manager` (OM), `incident_responder` (IR), `auditor` (AU). All roles can **read** all organization data except where noted (config secrets are redacted for non-`ViewSecrets` roles; audit log is restricted).

| Capability | PA | OA | NE | OM | IR | AU |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| manage organizations (create/list/update) | ✔ | | | | | |
| manage users | ✔ | ✔ | | | | |
| write inventory (sites, devices, links, credentials) | ✔ | ✔ | ✔ | | | |
| write configs / ingest metrics+events / run deployments / see unredacted configs & credential metadata | ✔ | ✔ | ✔ | | | |
| create/edit/submit/cancel change requests, schedule maintenance, write documents | ✔ | ✔ | ✔ | ✔ | | |
| approve/reject changes, manage alert rules + run escalation, assign incidents & close them | ✔ | ✔ | | ✔ | | |
| create/update/comment/transition incidents, acknowledge/resolve alerts, alert→incident | ✔ | ✔ | ✔ | ✔ | ✔ | |
| read audit log | ✔ | ✔ | | | | ✔ |

### Error envelope (all non-2xx)
```json
{"error": {"code": "validation_failed", "message": "Request validation failed", "details": [{"field": "email", "message": "must be a valid email address"}]}}
```
| HTTP | `code` | Meaning |
|---|---|---|
| 400 | `bad_request` | e.g. platform admin without `X-Organization-Id` |
| 401 | `unauthorized` | missing/invalid/expired token, disabled account, bad login |
| 403 | `forbidden`, `self_approval_forbidden`, `wrong_password` | role lacks permission / four-eyes violated |
| 404 | `not_found` | unknown id **or** id belonging to another organization |
| 405/413 | `method_not_allowed`, `payload_too_large` | |
| 409 | `invalid_state`, `duplicate`, `schedule_conflict`, `version_conflict`, `config_unchanged`, `site_not_empty`, `last_admin`, `duplicate_link`, `deployment_in_progress`, `incident_exists`, `reference_conflict`, `self_modification`, `device_not_decommissioned`, `no_previous_version` | state/uniqueness conflicts |
| 422 | `validation_failed`, `constraint_violation` | field errors in `details[]`; also malformed JSON / malformed path ids (`/devices/not-a-uuid`) |
| 500 | `internal_error` | no internals leaked; details only in server logs |
| 503 | `not_ready` | readiness probe failed |

`schedule_conflict` carries `details.conflicts[]` = `{window_id, window_title, window_status, device_id, device_name, starts_at, ends_at}`.
Authorization is evaluated before business validation, but JSON body parsing happens first, so a syntactically broken body yields `422` even for a caller who would have received `403`.

### Pagination & filtering
List endpoints accept `?page=` (default 1) and `?per_page=` (default 25, max 100) and return
`{"items": [...], "page": 1, "per_page": 25, "total": 140, "total_pages": 6}`.
Filters are listed per endpoint; `q` is a case-insensitive substring search. Timestamp filters (`from`, `to`) are RFC 3339 (URL-encode `+` as `%2B`, `:` as `%3A`). Invalid values → `422`.

### Enumerations
- device_type: `router switch firewall server access_point load_balancer`; device status: `active maintenance offline decommissioned`; criticality: `low medium high critical`
- site_type: `headquarters datacenter branch colocation remote`
- link_type: `ethernet fiber wan vpn wireless`; link status: `up down degraded`
- change_type: `standard normal emergency`; risk_level: `low medium high`; change status: `draft pending_approval approved rejected implemented failed cancelled`
- maintenance status: `scheduled in_progress completed cancelled`; deployment status: `running succeeded failed rolled_back`
- incident severity: `sev1 sev2 sev3 sev4`; incident status: `open acknowledged investigating mitigated resolved closed`
- alert severity: `info warning critical`; alert status: `open acknowledged resolved`; comparator: `gt gte lt lte`
- document category: `general runbook topology policy vendor postmortem`; event severity: `info warning error critical`
- device health (derived): `healthy degraded critical unknown`

### State machines
- **Change request**: `draft → pending_approval → approved|rejected`; `approved → implemented|failed` (via deployment); `draft|pending_approval|approved → cancelled`. Approver ≠ requester (enforced in API **and** a DB CHECK). Decisions are compare-and-set: of two conflicting concurrent decisions exactly one wins, the other gets `409 invalid_state`.
- **Incident**: `open→acknowledged|investigating`; `acknowledged→investigating|mitigated|resolved`; `investigating→mitigated|resolved`; `mitigated→investigating|resolved`; `resolved→investigating(reopen)|closed`; `closed` is immutable. `resolved` requires `resolution_summary`; `closed` requires OA/OM/PA.
- **Maintenance window**: `scheduled→in_progress→completed`; `scheduled|in_progress→cancelled`. Starting sets `active` devices to `maintenance`; completing/cancelling restores them and releases the booked time slots.
- **Alert**: `open→acknowledged→resolved` (or `open→resolved`); resolved alerts are final.

---
## 2. System
| Method | Path | Auth | Response |
|---|---|---|---|
| GET | `/health` | none | `{"status":"ok","service":"netops-control","version":"0.1.0"}` liveness |
| GET | `/ready` | none | `{"status":"ready","migrations_applied":1}`; `503 not_ready` if DB/migrations unavailable |
| OPTIONS | `/<any path>` | none | `204` CORS preflight |

## 3. Auth, organizations, users
| Method | Path | Roles | Body → Response |
|---|---|---|---|
| POST | `/auth/login` | public | `{email, password}` → `{access_token, token_type:"Bearer", expires_in (s), user:User}` |
| GET | `/auth/me` | any | `{user:User, effective_org_id, permissions:[...]}` — permission names: `manage_organizations manage_users write_inventory write_config ingest_telemetry run_deployment view_secrets create_change manage_maintenance write_docs approve_change manage_alert_rules assign_incident manage_incidents ack_alert read_audit` (use these to show/hide UI actions) |
| POST | `/auth/change-password` | any | `{current_password, new_password}` → `{status:"password_changed"}`; wrong current → `403 wrong_password` |
| POST | `/organizations` | PA | `{name, slug, admin_email, admin_name, admin_password}` → `201 {organization:Org, admin:User}` |
| GET | `/organizations?page&per_page` | PA | page of Org |
| GET | `/organizations/current` | org user / PA+header | Org |
| PATCH | `/organizations/{id}` | PA | `{name?, is_active?}` → Org (`is_active:false` locks out all its users) |
| POST | `/users` | PA/OA | `{email, password, full_name, role}` (role ∈ OA,NE,OM,IR,AU; platform_admin cannot be created via API) → `201 User` |
| GET | `/users?page&per_page&role&is_active&q` | any | page of User |
| GET | `/users/{id}` | any | User |
| PATCH | `/users/{id}` | PA/OA | `{full_name?, role?, is_active?, password?}` → User. Cannot change own role/deactivate self (`409 self_modification`); cannot remove the last active org admin (`409 last_admin`) |

`User` = `{id, org_id|null, email, full_name, role, is_active, created_at}` (never includes a password hash). `Org` = `{id, name, slug, is_active, created_at}`. Password policy: ≥10 chars with a letter and a digit. Slug: `^[a-z0-9][a-z0-9-]{1,62}$`.

## 4. Sites
Write: PA/OA/NE.
| Method | Path | Notes |
|---|---|---|
| POST | `/sites` | `{name, code, site_type?, address?, city?, country?, timezone?}` → `201 Site`. `code` = `A-Z 0-9 -`, 2–16 chars, unique per org (`409 duplicate`) |
| GET | `/sites?page&per_page&q&site_type` | page of Site |
| GET | `/sites/{id}` | Site |
| PATCH | `/sites/{id}` | **full replace of the editable fields** — `name` and `code` are required; omitted optional text fields are cleared; returns Site |
| DELETE | `/sites/{id}` | `409 site_not_empty` while devices exist |

`Site` = `{id, org_id, name, code, site_type, address, city, country, timezone, created_at, device_count}`.

## 5. Devices, credentials
Write: PA/OA/NE.
| Method | Path | Notes |
|---|---|---|
| POST | `/devices` | `{site_id, name, device_type, hostname?, vendor?, model?, serial_number?, mgmt_ip?, os_version?, status?, criticality?}` → `201 Device`. `name` and `mgmt_ip` unique per org (`409`) |
| GET | `/devices?page&per_page&site_id&device_type&status&criticality&q` | `q` matches name, hostname, IP, serial |
| GET | `/devices/{id}` | Device |
| PATCH | `/devices/{id}` | partial update of any create field → Device |
| DELETE | `/devices/{id}` | only when `status=="decommissioned"` (`409 device_not_decommissioned`); cascades links/configs/metrics |
| PUT | `/devices/{id}/credentials` | `{username, secret}` → `{device_id, username, has_secret:true}`. Secret is AES-256-GCM encrypted at rest and **never returned by any endpoint** |
| GET | `/devices/{id}/credentials` | PA/OA/NE → `{device_id, username, has_secret, updated_at}` (no secret) |

`Device` = `{id, org_id, site_id, site_name, name, hostname, device_type, vendor, model, serial_number, mgmt_ip (string|null), os_version, status, criticality, has_credentials, created_at, updated_at}`.

## 6. Links & topology
Write links: PA/OA/NE.
| Method | Path | Notes |
|---|---|---|
| POST | `/links` | `{device_a_id, device_b_id, a_interface, b_interface, link_type?, bandwidth_mbps?, status?}` → `201 Link`. `422` for self-links/foreign devices; `409 duplicate_link` (same cable, either direction) or `409 duplicate` (an interface already cabled) |
| GET | `/links?page&per_page&device_id&status` | page of Link |
| PATCH | `/links/{id}` | `{status?, bandwidth_mbps?, link_type?}` → Link |
| DELETE | `/links/{id}` | |
| GET | `/topology?site_id` | `{nodes:[{id,name,device_type,status,criticality,site_id}], edges:[{id,source,target,a_interface,b_interface,link_type,bandwidth_mbps,status}]}` — ready for React Flow / Cytoscape; with `site_id` only edges between included nodes are returned |
| GET | `/devices/{id}/neighbors` | `{device_id, neighbors:[{link_id, local_interface, remote_interface, link_status, neighbor_id, neighbor_name, neighbor_type, neighbor_status}]}` |
| GET | `/topology/path?from&to` | shortest hop path over `up` links: `{reachable, hops|null, path:[{id,name}]}` |

`Link` = `{id, device_a_id, device_a_name, device_b_id, device_b_name, a_interface, b_interface, link_type, bandwidth_mbps, status, created_at}`.

## 7. Configuration versioning
Write: PA/OA/NE. Versions are immutable (DB trigger) and numbered 1..n per device without gaps, even under concurrent writes.
| Method | Path | Notes |
|---|---|---|
| POST | `/devices/{id}/configs` | `{content, comment?, change_request_id?}` → `201 ConfigFull`. Identical-to-latest content → `409 config_unchanged`. Max 1 MB |
| GET | `/devices/{id}/configs?page&per_page` | newest first; page of `ConfigMeta` (no content) |
| GET | `/devices/{id}/configs/latest` | ConfigFull |
| GET | `/devices/{id}/configs/{version}` | ConfigFull |
| GET | `/devices/{id}/configs/diff?from&to` | defaults: `to`=latest, `from`=`to-1`. → `{device_id, from_version, to_version, identical, stats:{added,removed,unchanged}, changes:[{type:"added"|"removed", old_line, new_line, text}], unified (unified-diff text), redacted}`. `409 no_previous_version` if only v1 exists |
| POST | `/devices/{id}/configs/{version}/restore` | rollback = append old content as a **new** version (comment `Restore of vN`); `409 config_unchanged` if it equals the latest |

`ConfigFull` = `{id, device_id, version, checksum (sha256), comment, author_id, change_request_id, content, created_at}`. `ConfigMeta` = `{id, device_id, version, checksum, comment, author_id, author_name, change_request_id, size_bytes, line_count, created_at}`.
**Redaction:** for roles without `view_secrets` (OM, IR, AU), any config line containing `password`, `secret`, `community`, `token`, `key-string` or `pre-shared-key` is masked after the first such keyword (`snmp-server community ********`) in `content` and in diffs.

## 8. Change requests, approvals, deployments
| Method | Path | Roles | Notes |
|---|---|---|---|
| POST | `/change-requests` | PA/OA/NE/OM | `{title, description?, change_type?, risk_level?, rollback_plan?, device_ids?:[uuid]}` → `201 Change` (`status:"draft"`) |
| GET | `/change-requests?page&per_page&status&risk_level&requester_id&device_id&q` | any | page of ChangeRow |
| GET | `/change-requests/{id}` | any | Change |
| PATCH | `/change-requests/{id}` | requester or OA/PA | same fields as create (all optional); **draft only** (`409 invalid_state`); `device_ids` replaces the set |
| POST | `/change-requests/{id}/submit` | requester or OA/PA | `draft→pending_approval`; requires ≥1 device and, for `risk_level:"high"`, a `rollback_plan` (`422`) |
| POST | `/change-requests/{id}/approve` | PA/OA/OM | `{comment?}`; `403 self_approval_forbidden` for the requester; `409 invalid_state` if not pending |
| POST | `/change-requests/{id}/reject` | PA/OA/OM | `{comment}` **required** (`422`) |
| POST | `/change-requests/{id}/cancel` | requester or approvers | from draft/pending/approved; releases scheduled maintenance windows of this change |
| POST | `/change-requests/{id}/deployments` | PA/OA/NE | `{window_id?, notes?}` → `201 Deployment`. Change must be `approved`; non-emergency changes require a `window_id` linked to this change; starting moves the window to `in_progress` and its active devices to `maintenance`; one running deployment per change (`409 deployment_in_progress`) |
| PATCH | `/deployments/{id}` | PA/OA/NE | `{status: succeeded|failed|rolled_back, notes?}` → Deployment. `succeeded` ⇒ change `implemented`, otherwise `failed`; window completed, devices restored, slots released |
| GET | `/deployments?page&per_page&status&change_request_id` | any | page of Deployment |

`ChangeRow` = `{id, title, description, change_type, risk_level, status, requester_id, requester_name, decided_by, decision_comment, decided_at, rollback_plan, version, created_at, updated_at}`; `Change` = ChangeRow fields + `devices:[{id,name,device_type}]`.
`Deployment` = `{id, change_request_id, window_id, status, notes, executed_by, started_at, finished_at}`.

## 9. Maintenance windows
Write: PA/OA/NE/OM. A device can never be booked into two overlapping windows (checked in the transaction **and** enforced by a PostgreSQL GiST exclusion constraint; half-open ranges so back-to-back windows are allowed).
| Method | Path | Notes |
|---|---|---|
| POST | `/maintenance-windows/check` | any role; dry run `{starts_at, ends_at, device_ids}` → `{has_conflicts, conflicts:[...]}` |
| POST | `/maintenance-windows` | `{title, description?, starts_at, ends_at, device_ids:[…≥1], change_request_id?}` → `201 Window`. `422`: end ≤ start, longer than 7 days, ends in the past, decommissioned/foreign devices. `409 invalid_state` if the change is not `approved`. `409 schedule_conflict` with `details.conflicts` |
| GET | `/maintenance-windows?page&per_page&status&device_id&from&to` | windows overlapping `[from,to]` |
| GET | `/maintenance-windows/{id}` | Window (`devices` lists only devices still holding a booking, i.e. empty after completion/cancel) |
| POST | `/maintenance-windows/{id}/start` · `/complete` · `/cancel` | state transitions above (`409 invalid_state` otherwise) |

`Window` = `{id, title, description, change_request_id, starts_at, ends_at, status, created_by, created_at}`; single-window responses (create/get/start/complete/cancel) add `devices:[{id,name}]`, list items do not.

## 10. Incidents
Write (create/comment/transition/update): PA/OA/NE/OM/IR. Assigning others and closing: PA/OA/OM. Non-managers may only transition incidents that are unassigned (first action claims it) or assigned to themselves.
| Method | Path | Notes |
|---|---|---|
| POST | `/incidents` | `{title, severity, description?, site_id?, device_id?, assignee_id?}` → `201 Incident`. Only managers may assign someone other than themselves; auditors/inactive/foreign users are not assignable (`422`) |
| GET | `/incidents?page&per_page&status&severity&assignee_id&device_id&open_only&q` | page of IncidentRow (sorted severity, newest) |
| GET | `/incidents/{id}` | Incident incl. `timeline` |
| PATCH | `/incidents/{id}` | `{title?, description?, severity?, assignee_id?, expected_version?}` → Incident; stale `expected_version` → `409 version_conflict`; closed → `409` |
| POST | `/incidents/{id}/status` | `{status, resolution_summary?, note?}` (`resolution_summary` required for `resolved`) |
| POST | `/incidents/{id}/updates` | `{message}` → `201 Incident` (comment appended to timeline) |

`IncidentRow` = `{id, title, description, severity, status, reporter_id, assignee_id, assignee_name, site_id, device_id, resolution_summary, opened_at, resolved_at, closed_at, version}`; `Incident` = IncidentRow + `timeline:[{id, author_id, author_name, kind: comment|status_change|assignment|severity_change, message, created_at}]` (oldest first).

## 11. Monitoring: metrics, health, events, alerts
| Method | Path | Roles | Notes |
|---|---|---|---|
| POST | `/devices/{id}/metrics` | PA/OA/NE | `{samples:[{metric, value, recorded_at?}]}` 1–500 samples; `metric` = `^[a-z0-9_.]{2,64}$`; all-or-nothing → `201 {ingested, alerts_created:[uuid], alerts_auto_resolved}`; evaluates active alert rules, de-duplicates live alerts per (rule, device), auto-resolves when the value recovers |
| GET | `/devices/{id}/metrics?metric&from&to&limit` | any | `{device_id, points:[{metric_name, value, recorded_at}]}` newest first, limit ≤1000 (default 200) |
| GET | `/devices/{id}/health` | any | `{device_id, device_status, health, open_alerts:{critical,warning,info}, last_seen, latest_metrics:[{metric_name,value,recorded_at}]}`. `health`: `critical` if device offline or critical alert open; `degraded` if warning alert open; `unknown` if decommissioned/no data; else `healthy` |
| POST | `/devices/{id}/events` | PA/OA/NE | `{event_type, severity?, message}` → `201 {id}` |
| GET | `/events?page&per_page&device_id&severity&event_type` | any | page of `{id, device_id, device_name, event_type, severity, message, created_at}` |
| POST | `/alert-rules` | PA/OA/OM | `{name, metric_name, comparator, threshold, severity, escalation_after_minutes? (1–10080, def 30), max_escalation_level? (1–5, def 2), is_active?}` → `201 Rule` (`name` unique per org) |
| GET | `/alert-rules?page&per_page` | any | page of Rule |
| PATCH | `/alert-rules/{id}` | PA/OA/OM | any create field → Rule |
| DELETE | `/alert-rules/{id}` | PA/OA/OM | existing alerts are kept (`rule_id` becomes null) |
| GET | `/alerts?page&per_page&status&severity&device_id` | any | page of Alert |
| GET | `/alerts/{id}` | any | Alert |
| POST | `/alerts/{id}/acknowledge` | PA/OA/NE/OM/IR | `open→acknowledged`; second acknowledgement → `409 invalid_state` |
| POST | `/alerts/{id}/resolve` | same | |
| POST | `/alerts/escalate` | PA/OA/OM | escalation sweep (call from a scheduler/cron or a UI button): every **open** alert whose `escalation_after_minutes` has elapsed since `escalated_at ?? triggered_at` moves up one level (cap `max_escalation_level`); writes a `critical` `alert_escalated` event + audit record each. → `{escalated, alerts:[{alert_id, level}]}` |
| POST | `/alerts/{id}/incident` | PA/OA/NE/OM/IR | creates an incident from the alert (critical→sev1, warning→sev3, info→sev4) → `201 {incident_id, alert_id, severity}`; `409 incident_exists` |

`Rule` = `{id, name, metric_name, comparator, threshold, severity, escalation_after_minutes, max_escalation_level, is_active, created_at}`.
`Alert` = `{id, rule_id, device_id, device_name, severity, status, message, metric_value, triggered_at, acknowledged_by, acknowledged_at, resolved_at, escalation_level, escalated_at, incident_id}`.

## 12. Documentation (network docs)
Write: PA/OA/NE/OM.
| Method | Path | Notes |
|---|---|---|
| POST | `/documents` | `{title, content, category?, site_id?, device_id?}` → `201 Doc` |
| GET | `/documents?page&per_page&category&site_id&device_id&q` | `q` searches title and content |
| GET | `/documents/{id}` | Doc |
| PATCH | `/documents/{id}` | partial; `expected_version?` → `409 version_conflict` if stale; `version` increments |
| DELETE | `/documents/{id}` | |

`Doc` = `{id, title, category, content, site_id, device_id, author_id, version, created_at, updated_at}`.

## 13. Audit trail
`GET /audit-logs?page&per_page&entity_type&entity_id&action&actor_id&from&to` — PA/OA/AU. `action` is a **prefix** match (`config.`, `change.approved`). Newest first. Row = `{id, org_id, actor_id, actor_email, action, entity_type, entity_id, details (object), created_at}`. Append-only (DB trigger blocks UPDATE/DELETE). Every mutating endpoint writes its audit row in the **same transaction** as the change. Recorded actions include `auth.login`, `auth.login_failed`, `auth.password_changed`, `organization.*`, `user.*`, `site.*`, `device.*` (incl. `credentials_updated`, never the secret), `link.*`, `config.version_created|version_restored`, `change.created|updated|submitted|approved|rejected|cancelled`, `deployment.started|finished`, `maintenance.scheduled|in_progress|completed|cancelled`, `incident.created|updated|status_changed`, `alert.triggered|acknowledged|resolved|escalated`, `alert_rule.*`, `document.*`.

## 14. Dashboards & reports (any role)
- `GET /dashboard/summary` → `{sites, devices_by_status, devices_by_type, links_by_status, open_incidents_by_severity, active_alerts_by_severity, unacknowledged_critical_alerts, changes_by_status, pending_approvals, upcoming_maintenance:[{id,title,starts_at,ends_at,status}] (max 5)}` (count maps contain only keys with non-zero counts).
- `GET /reports/incidents?from&to` → `{by_severity:[{severity,count,mean_time_to_resolve_minutes|null}], by_status:{...}, most_affected_devices:[{device,incidents}] (top 5)}` (filtered on `opened_at`).
- `GET /reports/changes?from&to` → `{by_status:{...}, by_risk:{...}, approval_rate|null (0–1), average_hours_to_decision|null, deployments:{succeeded, failed_or_rolled_back}}` (filtered on `created_at`; deployments are all-time).
