# NetOps Control — Network Infrastructure Operations & Change Management Platform

Project **95** · Full Stack Development **20** · **Backend** (Rust · Rocket · PostgreSQL · SQLx · Tokio · JWT/RBAC · REST) + **Frontend** (React · TypeScript · Vite) — both phases delivered.
The API contract is in [`docs/API.md`](docs/API.md) / [`HANDOFF.md`](HANDOFF.md); frontend details are in [Frontend](#frontend-react--typescript--vite) below.

## Architecture
```
 Browser (React SPA, Vite)                Rocket REST API (Rust)               PostgreSQL 16
 ┌──────────────────────────┐  JSON/HTTPS ┌───────────────────────────┐  SQLx  ┌────────────────┐
 │ AuthContext (JWT, perms) │────────────▶│ JWT guard → RBAC → routes │───────▶│ 20 tables,     │
 │ api/client.ts (fetch,    │  Bearer +   │ org-scoped queries, audit │        │ constraints,   │
 │  X-Organization-Id)      │  X-Org-Id   │ in same transaction       │◀───────│ triggers, GiST │
 │ pages/* + components/ui  │◀────────────│ CORS: one allowed origin  │        └────────────────┘
 └──────────────────────────┘             └───────────────────────────┘
```
The SPA holds no business rules of its own: menus, buttons and route guards are driven by the `permissions` array returned by `GET /auth/me`, and the server stays the authority (every `403`/`409`/`422` is surfaced to the user).

## What it does
A multi-tenant platform for network teams: device/site/link **inventory and topology**, immutable **configuration versioning with diffs and rollback**, **change requests with four-eyes approval**, conflict-free **maintenance scheduling and deployment tracking**, **incident management**, **metrics → alerts → acknowledgement → escalation**, **network documentation**, an **append-only audit trail** and operational **dashboards/reports** — with six roles and strict organization-level data isolation.

## Quick start
Prerequisites: **Rust** ≥ 1.80 (developed on 1.97), **Node.js** ≥ 20 (developed on 22) with npm, **PostgreSQL** 14+ with the `btree_gist` extension (ships with Postgres contrib; the migration runs `CREATE EXTENSION IF NOT EXISTS btree_gist`, which needs a role allowed to create extensions, e.g. a superuser/owner).

```bash
cp .env.example .env            # then edit secrets: JWT_SECRET (>=32 chars), CREDENTIAL_KEY (64 hex chars)
docker compose up -d db         # optional: local Postgres 16 with databases `netops` and `netops_test`
#   ...or create them yourself:  createdb netops && createdb netops_test

cargo run --bin seed            # applies migrations + loads the demo dataset (idempotent)
cargo run --bin netops-control  # API on http://localhost:8000 (migrations are also applied on startup)
curl localhost:8000/ready
```

Demo accounts (all use password **`NetOpsDemo2026!`** — demo only; override with `SEED_PASSWORD` before seeding):

| Role | Email |
|---|---|
| platform_admin | `platform.admin@netops.example` (send `X-Organization-Id` for org endpoints) |
| org_admin | `admin@meridian.example` |
| network_engineer | `engineer@meridian.example`, `priya.engineer@meridian.example` |
| operations_manager | `manager@meridian.example` |
| incident_responder | `responder@meridian.example` |
| auditor | `auditor@meridian.example` |

```bash
TOKEN=$(curl -s -XPOST localhost:8000/api/v1/auth/login -H 'content-type: application/json' \
  -d '{"email":"manager@meridian.example","password":"NetOpsDemo2026!"}' | jq -r .access_token)
curl -s localhost:8000/api/v1/dashboard/summary -H "Authorization: Bearer $TOKEN" | jq
```
### Start the frontend
```bash
cd frontend
cp .env.example .env     # VITE_API_BASE_URL=http://localhost:8000/api/v1
npm install
npm run dev              # http://localhost:5173  (must match CORS_ALLOWED_ORIGIN of the API)
```
Sign in with any demo account above. Platform admins get an organization switcher in the top bar.

Seed data: organization *Meridian Networks* with 5 sites, 20 devices, 23 links, config history, 6 change requests in different states, 3 maintenance windows, 5 incidents, 4 alert rules, ~430 metric points, alerts, events and documents.

## Configuration (`.env`)
| Variable | Purpose |
|---|---|
| `DATABASE_URL` | PostgreSQL connection string |
| `TEST_DATABASE_URL` | database the integration tests run against (default `postgres://netops:netops@localhost:5432/netops_test`) — **use a disposable database** |
| `JWT_SECRET` | HS256 signing secret, ≥ 32 chars (server refuses to start otherwise) |
| `JWT_TTL_MINUTES` | token lifetime, default 60 |
| `CREDENTIAL_KEY` | 64 hex chars = 32-byte AES-256-GCM key for device credentials. **Losing it makes stored credentials unreadable; rotating requires re-entering them** |
| `CORS_ALLOWED_ORIGIN` | origin allowed by CORS (frontend dev server), default `http://localhost:5173` |
| `ROCKET_ADDRESS`, `ROCKET_PORT` | bind address/port (default `0.0.0.0:8000` via `.env.example`) |
| `RUST_LOG` | log filter, default `info` (JSON structured logs) |

## Frontend (React · TypeScript · Vite)
Location: `frontend/`. No UI framework: a small in-house component kit (`src/components/ui.tsx`) and one stylesheet; runtime dependencies are only `react`, `react-dom` and `react-router-dom`.

| Variable (`frontend/.env`) | Purpose |
|---|---|
| `VITE_API_BASE_URL` | Base URL of the Rocket API **including** `/api/v1` (default `http://localhost:8000/api/v1`). Baked in at build time (`npm run build`). |

Scripts: `npm run dev` · `npm run build` (type-check + production bundle in `dist/`) · `npm run lint` · `npm test` (Vitest) · `npm run e2e` (Playwright script, see below).

Screens (all wired to the real API, no mock data): login/logout with protected routes and expired-session handling · dashboard (auto-refresh 20 s) · sites · devices (filters, detail with Overview / Configurations / Health & metrics / Connections / Incidents & alerts) · write-only device credentials · topology diagram with neighbour panel and path tracing · configuration history, side-by-side line diff, restore · change requests with approval queue, four-eyes handling, deployments · maintenance windows (agenda/table, live conflict check) · incidents (list/board/detail with timeline, assignment, state-machine actions) · alerts (acknowledge, resolve, create incident, escalation sweep) and alert rules · event history · documentation · audit log · reports & analytics · users · organizations (platform admin) · account / password change.

Layout: `src/api` (typed client, hooks, DTO types) · `src/auth` (session, permissions) · `src/components` (Layout, UI kit) · `src/pages` (one file per screen) · `e2e/run_e2e.py`.

### Frontend/backend integration
- **Auth**: `POST /auth/login` → token kept in memory + `sessionStorage`; `GET /auth/me` supplies `permissions`. There is no refresh token: any `401` clears the session and returns to the login page with an “expired” notice.
- **Organization isolation**: non-platform users never send `X-Organization-Id` (the server ignores it anyway). A platform admin picks an organization in the switcher; the header is then sent on every call and all screens remount on switch.
- **Errors**: the `{error:{code,message,details}}` envelope is mapped to field errors (`422`), conflict lists (`schedule_conflict`), refresh-on-stale (`invalid_state`, `version_conflict`) and friendly connectivity errors.
- **Lists**: generic `page/per_page` handling; text search is debounced (300 ms). Live screens poll (15–30 s) and pause while the tab is hidden — the API has no push channel.
- **Times**: API timestamps are UTC; the UI renders them in the browser's locale and converts `datetime-local` inputs back to UTC.

### Key workflows (UI → API)
| Workflow | Path through the UI |
|---|---|
| Change & approval | Changes → New → *Submit* (engineer/manager) → approver opens it → *Approve/Reject* (reject needs a comment; requester cannot decide) |
| Maintenance & deployment | Approved change → *Schedule maintenance window* (conflicts shown live) → *Start deployment* (picks the scheduled window) → *Finish…* (succeeded → change *implemented*) |
| Config versioning | Device → Configurations → *New version* / *Compare versions* / *Restore* (restores append a new version; secrets masked for roles without `view_secrets`) |
| Incident | Report incident → manager assigns → assignee investigates, posts updates, *Resolve* (summary required) → manager *Close* |
| Alerts | Metric sample over a rule threshold → alert → *Acknowledge* → *Create incident* / *Resolve*; manager *Run escalation* |

## Tests
```bash
cargo test            # unit tests + integration tests against a REAL PostgreSQL (TEST_DATABASE_URL)
cargo test --test maintenance   # a single suite
```
Frontend: `cd frontend && npm test` (22 unit/component tests), `npm run lint`, `npm run build`. The browser end-to-end script (`npm run e2e`, needs `pip install playwright` and Chrome) drives the real UI against a running API seeded with demo data and covers 62 checks across all six roles; it creates `E2E…` data and a throw-away organization, so run it only against a disposable database.

Integration tests start the actual Rocket application in-process (`rocket::local`) and hit real endpoints; each test creates its own organization, so suites run in parallel on one database. See `PROJECT_REPORT.md` for results and coverage.

## Layout
```
migrations/0001_core_schema.sql   schema, constraints, indexes, triggers
src/lib.rs, main.rs, config.rs    app assembly, startup, env config
src/auth.rs                       roles & permission matrix, JWT, Argon2, AES-GCM, request guard
src/error.rs, fairings.rs         JSON error envelope, request logging, CORS, catchers
src/util.rs                       pagination, validation, audit helper, config redaction
src/routes/{accounts,inventory,configs,changes,maintenance,incidents,monitoring,workspace,reports,system}.rs
src/bin/seed.rs                   demo data loader
tests/                            integration suites + shared harness (tests/common)
docs/API.md                       full endpoint reference (also embedded in HANDOFF.md)
frontend/                         React + TypeScript + Vite SPA (see "Frontend" above)
```

## Design notes
- **Isolation**: every query is scoped by `org_id`; foreign ids return `404`. The database backs this up with composite foreign keys (e.g. a link cannot join devices of different organizations).
- **Integrity in the database**, not only in code: CHECK constraints (four-eyes on approvals, resolved incidents need a summary), unique/partial-unique indexes (one live alert per rule+device, one running deployment per change), a **GiST exclusion constraint** for maintenance double-booking, immutable `config_versions`, append-only `audit_logs`.
- **Transactions**: each mutation and its audit record commit or roll back together; status transitions are compare-and-set so concurrent conflicting actions have exactly one winner.
- **Secrets**: Argon2id password hashes; device credentials AES-256-GCM encrypted (random nonce) and write-only; config secrets redacted for non-privileged roles; no secrets in audit details or logs.
- **SQL access**: SQLx with the runtime-checked `query`/`query_as` API. Compile-time `query!` macros were deliberately not used so the project builds without a live database (or an `.sqlx` offline cache); all queries are exercised by the integration tests instead.
