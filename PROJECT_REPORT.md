# NetOps Control — Project Report (Phase 1 backend + Phase 2 frontend)

| | |
|---|---|
| Project | **NetOps Control** — Network Infrastructure Operations & Change Management Platform |
| Global Project ID | **95** (previous highest: 94 PipeForge) |
| Category | Full Stack Development, category number **20** (previous: 19 PipeForge) |
| Folder | `Full_Stack_projects/95_NetOpsControl` |
| Phase | 2 of 2 — backend (Phase 1) and React frontend (Phase 2) complete; final ZIP created and master tracker updated |
| Date | 2026-12-14 |
| Stack | Backend: Rust 1.97, Rocket 0.5, SQLx 0.8 (PostgreSQL 16), Tokio, jsonwebtoken, Argon2id, AES-256-GCM, `similar` (diffs), tracing. Frontend: React 19, TypeScript 6, Vite 8, React Router 7, Vitest, ESLint (typescript-eslint) |

## 1. Overlap check
The portfolio already contains data-pipeline (PipeForge), property (TenancyOS), municipal (CivicFlow), fleet, grants, construction, volunteering, LMS and billing domains. No existing project covers network infrastructure operations; `NetSentry` (Cybersecurity 57) is an offline pcap analyser, a different problem. The requested domain was kept.

## 2. Implemented backend modules
| Module | Contents |
|---|---|
| `accounts` | login, `/auth/me` with permission list, password change; organizations (platform admin); users with role management and last-admin / self-modification guards |
| `inventory` | sites, devices (filtering, search, decommission-before-delete), write-only encrypted credentials, links, topology graph, neighbours, shortest-path (BFS over `up` links) |
| `configs` | immutable sequential versions with SHA-256 checksums, unchanged-content rejection, line diff + unified diff, restore-as-new-version, secret redaction by role |
| `changes` | change requests, submit/approve/reject/cancel with four-eyes and compare-and-set transitions, deployment tracking (start/finish) that drives change, window and device status |
| `maintenance` | windows with dry-run conflict check, transactional + DB-enforced (GiST exclusion) double-booking prevention, start/complete/cancel lifecycle with slot release |
| `incidents` | lifecycle state machine, ownership/claim rules, timeline, optimistic versioning, alert→incident conversion |
| `monitoring` | metric ingestion (atomic batches), alert-rule evaluation with de-duplication and auto-resolve, device health, events, acknowledgement, escalation sweep |
| `workspace` | network documentation (optimistic locking) and audit-log query API |
| `reports` | dashboard summary, incident report (MTTR), change report (approval rate, time to decision) |
| cross-cutting | JWT guard with live DB re-check, RBAC matrix, JSON error envelope, pagination/validation helpers, request logging, CORS, health/readiness |

## 3. Database
20 tables, 22 explicit indexes plus unique/PK indexes, one migration (`migrations/0001_core_schema.sql`, applied automatically by `sqlx::migrate!`).
Notable constraints: composite `(id, org_id)` foreign keys prevent any cross-organization reference; `CHECK (decided_by <> requester_id)` and `CHECK` that approved/rejected changes are attributed; partial unique indexes for one live alert per `(rule, device)` and one running deployment per change; `EXCLUDE USING gist (device_id WITH =, period WITH &&)` for maintenance; triggers making `audit_logs` append-only and `config_versions` immutable; per-org uniqueness of site codes, device names/IPs, rule names, user e-mail (case-insensitive, global).

## 4. API
84 endpoints under `/api/v1` plus `/health`, `/ready` and a CORS preflight route; full contract in `docs/API.md` / `HANDOFF.md`. The route table in the docs was generated from the route attributes in the source.

## 5. Security & integrity measures
Argon2id hashes; JWT with enforced minimum secret length; role/active state re-read per request (instant revocation); organization isolation on every query and in the schema; uniform `404` for foreign ids; unknown-user login does equal Argon2 work and returns the same message; device credentials AES-256-GCM with random nonces and never returned; config secret redaction; audit rows written in the same transaction as the change (verified by fault injection); parameterised SQL only; request-size/field validation with all field errors reported together; no internal error text in responses.

## 6. Test results (executed 2026-12-14, Linux, PostgreSQL 16.x, Rust 1.97)
`cargo test` → **44 passed, 0 failed, 0 ignored** (4 unit + 40 integration). After the final code change the full suite was run 3 times consecutively (44/44 each time); the `maintenance` suite (concurrent bookings) was additionally run 4 times in a row after its test fix.

| Suite | Tests | Covers |
|---|---:|---|
| unit (`src/`) | 4 | config redaction (incl. earliest-keyword rule), pagination bounds, validator, incident transition table |
| `auth_rbac` | 7 | login/credential errors & no user enumeration, expired/forged/garbage/revoked tokens, 20-case role×endpoint matrix, two-organization isolation (reads, lists, writes, cross-org references, DB composite-FK refusal, audit/users/topology scope), platform-admin org context, user-management rules, error-envelope consistency + health/ready |
| `inventory_topology` | 4 | site CRUD/uniqueness/delete guard, device lifecycle/validation/filters/pagination, encrypted write-only credentials (ciphertext inspected in DB), links/duplicates/neighbours/topology/path/link-down |
| `configs` | 4 | sequential versions, duplicate rejection, DB immutability, restore, diff statistics (both directions), secret redaction per role, 6 concurrent writers → versions 1..6 |
| `changes` | 8 | approval path + audit actors, rejection rules and terminal states, separation of duties (API + SQL CHECK), submit validation, **concurrent approve-vs-reject has exactly one winner** (×4), deployment tracking incl. window/device side-effects, failed/emergency flows, cancel releases windows |
| `maintenance` | 5 | overlap/contain/partial conflicts with details, atomic multi-device rejection, exact adjacency allowed, **3 concurrent bookings → 1 winner, no orphan rows** (×3), lifecycle & slot release, validation/permissions/dry-run/filters |
| `incidents` | 4 | full lifecycle + timeline, illegal transitions, resolution-summary rule + DB CHECK, permissions/ownership/assignment/optimistic locking, filters, alert→incident |
| `monitoring_audit` | 8 | rule trigger/de-dup/auto-resolve/disable, ack/resolve + concurrent ack, escalation interval & cap, ingestion validation/queries/health/events, audit scope + append-only triggers, **audit failure rolls back the business change (fault injection)**, documents + dashboards/reports, CORS preflight |

Additional manual verification (not part of the automated suite): a **fresh database** was created, the seeder applied the migration and loaded the demo data, a second seeder run was a no-op, the server was started and all six demo roles logged in over real HTTP, and the seeded config diff, topology and audit endpoints responded correctly.
`cargo build` is warning-free; `cargo clippy --all-targets` reports 3 style-level warnings, all in test code (complex tuple type, literal-bool assertion).

Defects found by the tests and fixed during the build: (1) config redaction matched `secret` inside `topsecret` and leaked an SNMP community — now uses the earliest keyword; (2) PostgreSQL `numeric` aggregates from `extract(epoch …)` did not decode as `f64`, breaking both report endpoints — now cast to `float8`.

### NOT RUN
- Docker/`docker compose` (no Docker daemon): `docker-compose.yml` is provided but **unvalidated**; no container image is built.
- Load/performance/soak testing; query plans on large data (indexes were designed, not benchmarked).
- Dependency vulnerability audit (`cargo audit`/`cargo deny`), fuzzing, penetration testing.
- Windows/macOS builds (developed and tested on Linux only), PostgreSQL versions other than 16, Rust versions other than 1.97.
- Compile-time-checked `sqlx::query!` macros (not used; see limitations).
- CI pipeline (none configured).

## 7. Phase 2 — Frontend (React + TypeScript + Vite)
Delivered in `frontend/`; reuses the Phase 1 backend unchanged (**no backend code was modified**, so the backend suite was not re-run in Phase 2; the 44/44 result above stands for the unchanged code).

### 7.1 Implemented features
| Area | Implementation |
|---|---|
| Authentication | Login/logout, `sessionStorage` token, `/auth/me` bootstrap, protected routes, deep-link return, expired/invalid-token handling (`401` → login with notice), password change |
| Authorization | Navigation, buttons and route guards driven by the server's `permissions` list; per-state actions (e.g. Approve only when pending, not for the requester); `Access denied` screens; server `403` surfaced |
| Organizations & users | Platform-admin organization list/create/lock-out + switcher (sends `X-Organization-Id`); org user list/create/edit/deactivate/role change/password reset |
| Inventory | Sites and devices with filters, search, pagination, create/edit/delete, write-only encrypted credentials, link management |
| Topology | SVG diagram (dependency-free force layout) coloured by device/link status, neighbour panel, shortest-path tracing over `up` links, per-site view |
| Configuration | Version history, viewer, create version (prefilled from latest), compare any two versions (line numbers, +/− stats, “secrets masked” badge), restore |
| Changes | List/filters/approvals queue, create/edit draft, submit, approve, reject (comment required), cancel, four-eyes handling, deployments (start/finish) |
| Maintenance | Agenda and table views, schedule with **live conflict check** and server-conflict fallback, start/complete/cancel |
| Incidents | List and board views, report, assign/reassign, state-machine-driven transitions (resolution summary required), timeline updates, optimistic-version handling |
| Monitoring | Device health, metric history chart, record samples, log events, event history with filters |
| Alerts | Acknowledge, resolve, create incident from alert, escalation sweep, alert-rule CRUD |
| Governance | Audit log with filters and detail view, dashboard (auto-refresh), incident/change analytics, documentation CRUD with optimistic locking |
| UX | Responsive layout (collapsible navigation < 960 px, stacked tables < 560 px), loading/empty/error/validation states, toasts, keyboard-accessible dialogs |

### 7.2 Verification results (executed 2026-12-14; Linux workspace, Chrome headless, PostgreSQL 16, backend release build)
| Check | Result |
|---|---|
| `npm run lint` (ESLint 10 + typescript-eslint) | **PASS** (0 errors, 0 warnings) |
| `npm run build` (`tsc -b` strict + Vite production build) | **PASS** — 372 kB JS (108 kB gzip), 11 kB CSS |
| `npm test` (Vitest + Testing Library) | **PASS** — 22/22 (API client headers/errors/401/network, helpers, topology layout, login flow, route protection, permission-driven navigation, expired session) |
| Browser E2E against the live API (`frontend/e2e/run_e2e.py`) | **PASS** — 62/62 (final run), see table below |
| Backend `cargo test` | **NOT RUN** in Phase 2 (backend unchanged; Phase 1 result 44/44) |

E2E workflow coverage (all via the real UI and API):
| # | Workflow | Result |
|---|---|---|
| 1 | Sign in as each of 6 roles (role-based navigation), wrong password, unauthenticated deep link | PASS |
| 2 | Create/edit sites and devices, API validation and duplicate errors, write-only credentials, search filter | PASS |
| 3 | Links, topology rendering (filtered and full network), neighbours, path trace | PASS |
| 4 | Create/compare config versions, unchanged-content rejection, restore, secrets masked for operations manager | PASS |
| 5 | Submit change, approve, reject (comment required), four-eyes (disabled for requester), approvals queue | PASS |
| 6 | Schedule window, live conflict detection, schedule/cancel, deployment start → finish → change implemented | PASS |
| 7 | Create, assign, investigate, resolve (summary required), close (manager only) incident | PASS |
| 8 | Metric over threshold → alert, invalid metric validation, acknowledge, alert → incident, escalation sweep, events, health chart | PASS |
| 9 | Audit filter + detail, reports/analytics, dashboard | PASS |
| 10 | Auditor read-only UI, `/users` denied, forced API `403`, org isolation (empty data, `404` by foreign id, `X-Organization-Id` ignored), org switcher, locked-out org rejected, expired session notice | PASS |
| 12 | Remaining management screens: user create/validation/role change/deactivate (instant token revocation) and self-deactivation guard, own-password change (wrong current password rejected), documentation CRUD with versioning, alert-rule CRUD and role gating, site edit and `site_not_empty` refusal, device decommission-before-delete, link status change/removal, incident board | PASS |
| — | Responsive layout at 390 px | PASS |

The E2E suite was run five times while the script was being stabilised (48/54, 48/54, 54/54, 53/54, 54/54). Every failing check turned out to be a defect in the **test script** (ambiguous selectors, timing races on filtered lists, a wrong step order, leftover data from earlier runs), not in the application; each was fixed in the script and no application code changed because of an E2E failure. Eight further checks (section 12 above) were then added for the remaining management screens and the full suite was run once more: **62/62**, against a database that still held data from earlier runs. Because one race appeared only intermittently, flakiness in the remaining checks cannot be fully excluded.

### 7.3 NOT RUN / not verified (frontend)
- Browsers other than Chromium (Firefox/Safari), real mobile devices (only a 390 px emulated viewport).
- Accessibility audit with assistive technology (semantic roles/labels used; no axe/WAVE run).
- Load/performance testing; Lighthouse scores.
- Production deployment (static hosting/reverse proxy/TLS) and Docker packaging of the frontend.
- Visual regression tests; automated tests in CI (none configured).
- Windows host execution of the frontend/E2E (built and tested on Linux).
- Cross-organization checks for *every* screen (verified for sites, devices, incidents, changes and by-id access; the remaining screens rely on the same server-side scoping verified by the 44 backend tests).

## 8. Known limitations
- **No refresh tokens, logout/token blacklist or login throttling/lockout**; a token stays valid until expiry, though deactivating the user revokes it immediately. Put the API behind a reverse proxy with rate limiting and TLS (the server speaks plain HTTP).
- Runtime-checked SQLx queries instead of `query!` macros (keeps the build database-free); SQL typos surface at test/run time, not compile time.
- Device credentials are stored and managed but there is **no connector to real devices**: configuration versions, metrics and events are pushed through the API; nothing polls or pushes to equipment. Deployments are tracked records, not automated rollouts.
- Metrics live in a plain PostgreSQL table (index on `(device, metric, time)`); no retention policy, rollups or partitioning — fine for a portfolio/medium workload, not for large-scale telemetry.
- Alert escalation is a sweep endpoint (`POST /alerts/escalate`) that must be called by a scheduler; there is no in-process scheduler and no outbound notifications (e-mail/SMS/webhook) — escalation levels, events and audit records are produced, delivery is out of scope.
- Maintenance windows track devices only; there is no calendar-blackout/holiday rule engine, and approvals are single-step (one approver, no multi-level chains).
- `PATCH /sites/{id}` is a full replace of editable fields (name + code required); other PATCH endpoints are partial and cannot set optional fields back to `null`.
- Redaction is keyword-based line masking, not a vendor-aware config parser; unusual secret syntaxes may not be masked.
- Platform-admin accounts cannot be created through the API (seeder/SQL only). Email addresses are globally unique (one account per address across organizations).
- Audit records are not deleted when an organization is removed (there is no organization delete endpoint; deactivate instead).
- Request bodies are parsed before authorization, so a malformed body returns `422` even to an unauthorized caller.

### Frontend-specific limitations / missing API capabilities (documented, no backend change made)
- No push channel: dashboard, alerts, events and device health poll every 15–30 s.
- The API has no `change_request_id` filter on `/maintenance-windows` and no `/users?role=` exclusion for assignees: the change page filters the first 100 windows client-side, and assignee pickers filter out auditors client-side.
- Pickers (devices, sites, users) load at most 100 items (API `per_page` limit); organizations with more need a searchable picker.
- Topology uses a lightweight force layout drawn in SVG: fine for tens of devices, not intended for hundreds of nodes; no drag/zoom/pan.
- Config diff is a line-level inline diff (not side-by-side columns); linking a config version to a change request from the UI is not exposed.
- Session token lives in `sessionStorage` (cleared when the tab closes); no refresh-token flow because the API has none.
- Documents are linked to sites/devices by the API but the UI creates/edits only title, category and content.
