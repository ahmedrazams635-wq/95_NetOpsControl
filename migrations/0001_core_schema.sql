-- NetOps Control: core schema
CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE organizations (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL CHECK (char_length(name) BETWEEN 2 AND 120),
    slug        TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,62}$'),
    is_active   BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE users (
    id            UUID PRIMARY KEY,
    org_id        UUID REFERENCES organizations(id) ON DELETE RESTRICT,
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    full_name     TEXT NOT NULL CHECK (char_length(full_name) BETWEEN 1 AND 120),
    role          TEXT NOT NULL CHECK (role IN ('platform_admin','org_admin','network_engineer','operations_manager','incident_responder','auditor')),
    is_active     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- platform admins are not bound to an organization; everyone else must be
    CONSTRAINT users_org_matches_role CHECK ((role = 'platform_admin') = (org_id IS NULL))
);
CREATE UNIQUE INDEX users_email_lower_uq ON users (lower(email));
CREATE INDEX users_org_idx ON users (org_id);

CREATE TABLE sites (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    code       TEXT NOT NULL CHECK (code ~ '^[A-Z0-9-]{2,16}$'),
    site_type  TEXT NOT NULL DEFAULT 'branch' CHECK (site_type IN ('headquarters','datacenter','branch','colocation','remote')),
    address    TEXT,
    city       TEXT,
    country    TEXT,
    timezone   TEXT NOT NULL DEFAULT 'UTC',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, code),
    UNIQUE (id, org_id)
);

CREATE TABLE devices (
    id           UUID PRIMARY KEY,
    org_id       UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    site_id      UUID NOT NULL,
    name         TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    hostname     TEXT,
    device_type  TEXT NOT NULL CHECK (device_type IN ('router','switch','firewall','server','access_point','load_balancer')),
    vendor       TEXT,
    model        TEXT,
    serial_number TEXT,
    mgmt_ip      INET,
    os_version   TEXT,
    status       TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','maintenance','offline','decommissioned')),
    criticality  TEXT NOT NULL DEFAULT 'medium' CHECK (criticality IN ('low','medium','high','critical')),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (id, org_id),
    UNIQUE (org_id, name),
    -- composite FK guarantees a device can never point at a site of another organization
    FOREIGN KEY (site_id, org_id) REFERENCES sites(id, org_id) ON DELETE RESTRICT
);
CREATE UNIQUE INDEX devices_org_ip_uq ON devices (org_id, mgmt_ip) WHERE mgmt_ip IS NOT NULL;
CREATE INDEX devices_site_idx ON devices (site_id);
CREATE INDEX devices_org_type_status_idx ON devices (org_id, device_type, status);

-- Device credentials are stored AES-256-GCM encrypted and are never returned by the API.
CREATE TABLE device_credentials (
    device_id    UUID PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE,
    username     TEXT NOT NULL,
    secret_enc   BYTEA NOT NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE links (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    device_a_id UUID NOT NULL,
    device_b_id UUID NOT NULL,
    a_interface TEXT NOT NULL,
    b_interface TEXT NOT NULL,
    link_type   TEXT NOT NULL DEFAULT 'ethernet' CHECK (link_type IN ('ethernet','fiber','wan','vpn','wireless')),
    bandwidth_mbps INTEGER CHECK (bandwidth_mbps > 0),
    status      TEXT NOT NULL DEFAULT 'up' CHECK (status IN ('up','down','degraded')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (device_a_id <> device_b_id),
    FOREIGN KEY (device_a_id, org_id) REFERENCES devices(id, org_id) ON DELETE CASCADE,
    FOREIGN KEY (device_b_id, org_id) REFERENCES devices(id, org_id) ON DELETE CASCADE
);
-- one cable per interface
CREATE UNIQUE INDEX links_a_iface_uq ON links (device_a_id, a_interface);
CREATE UNIQUE INDEX links_b_iface_uq ON links (device_b_id, b_interface);
CREATE INDEX links_b_idx ON links (device_b_id);

CREATE TABLE change_requests (
    id            UUID PRIMARY KEY,
    org_id        UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    title         TEXT NOT NULL CHECK (char_length(title) BETWEEN 3 AND 200),
    description   TEXT NOT NULL DEFAULT '',
    change_type   TEXT NOT NULL DEFAULT 'normal' CHECK (change_type IN ('standard','normal','emergency')),
    risk_level    TEXT NOT NULL DEFAULT 'medium' CHECK (risk_level IN ('low','medium','high')),
    status        TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','pending_approval','approved','rejected','implemented','failed','cancelled')),
    requester_id  UUID NOT NULL REFERENCES users(id),
    decided_by    UUID REFERENCES users(id),
    decision_comment TEXT,
    decided_at    TIMESTAMPTZ,
    rollback_plan TEXT,
    version       INTEGER NOT NULL DEFAULT 1,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (id, org_id),
    -- decisions are always attributed
    CHECK (status NOT IN ('approved','rejected') OR (decided_by IS NOT NULL AND decided_at IS NOT NULL)),
    -- four-eyes principle enforced at the data layer too
    CHECK (decided_by IS NULL OR decided_by <> requester_id)
);
CREATE INDEX change_requests_org_status_idx ON change_requests (org_id, status, created_at DESC);

CREATE TABLE change_request_devices (
    change_request_id UUID NOT NULL REFERENCES change_requests(id) ON DELETE CASCADE,
    device_id         UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    PRIMARY KEY (change_request_id, device_id)
);
CREATE INDEX crd_device_idx ON change_request_devices (device_id);

CREATE TABLE config_versions (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    device_id  UUID NOT NULL,
    version    INTEGER NOT NULL CHECK (version > 0),
    content    TEXT NOT NULL,
    checksum   TEXT NOT NULL,
    comment    TEXT,
    author_id  UUID NOT NULL REFERENCES users(id),
    change_request_id UUID REFERENCES change_requests(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (device_id, version),
    FOREIGN KEY (device_id, org_id) REFERENCES devices(id, org_id) ON DELETE CASCADE
);

CREATE TABLE maintenance_windows (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    title       TEXT NOT NULL CHECK (char_length(title) BETWEEN 3 AND 200),
    description TEXT NOT NULL DEFAULT '',
    change_request_id UUID REFERENCES change_requests(id) ON DELETE SET NULL,
    starts_at   TIMESTAMPTZ NOT NULL,
    ends_at     TIMESTAMPTZ NOT NULL,
    status      TEXT NOT NULL DEFAULT 'scheduled' CHECK (status IN ('scheduled','in_progress','completed','cancelled')),
    created_by  UUID NOT NULL REFERENCES users(id),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (ends_at > starts_at)
);
CREATE INDEX maintenance_org_time_idx ON maintenance_windows (org_id, starts_at);

-- One row per (window, device). The exclusion constraint makes double-booking a device
-- impossible even under concurrent requests; slot rows are removed when a window ends/cancels.
CREATE TABLE maintenance_window_devices (
    window_id UUID NOT NULL REFERENCES maintenance_windows(id) ON DELETE CASCADE,
    device_id UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    period    TSTZRANGE NOT NULL,
    PRIMARY KEY (window_id, device_id),
    EXCLUDE USING gist (device_id WITH =, period WITH &&)
);

CREATE TABLE deployments (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    change_request_id UUID NOT NULL REFERENCES change_requests(id) ON DELETE CASCADE,
    window_id   UUID REFERENCES maintenance_windows(id) ON DELETE SET NULL,
    status      TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running','succeeded','failed','rolled_back')),
    notes       TEXT,
    executed_by UUID NOT NULL REFERENCES users(id),
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ
);
CREATE INDEX deployments_cr_idx ON deployments (change_request_id);
-- only one running deployment per change request
CREATE UNIQUE INDEX deployments_one_running_uq ON deployments (change_request_id) WHERE status = 'running';

CREATE TABLE incidents (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    title       TEXT NOT NULL CHECK (char_length(title) BETWEEN 3 AND 200),
    description TEXT NOT NULL DEFAULT '',
    severity    TEXT NOT NULL CHECK (severity IN ('sev1','sev2','sev3','sev4')),
    status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','acknowledged','investigating','mitigated','resolved','closed')),
    reporter_id UUID NOT NULL REFERENCES users(id),
    assignee_id UUID REFERENCES users(id),
    site_id     UUID REFERENCES sites(id) ON DELETE SET NULL,
    device_id   UUID REFERENCES devices(id) ON DELETE SET NULL,
    resolution_summary TEXT,
    opened_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at TIMESTAMPTZ,
    closed_at   TIMESTAMPTZ,
    version     INTEGER NOT NULL DEFAULT 1,
    CHECK (status NOT IN ('resolved','closed') OR (resolution_summary IS NOT NULL AND resolved_at IS NOT NULL))
);
CREATE INDEX incidents_org_status_idx ON incidents (org_id, status, severity);

CREATE TABLE incident_updates (
    id          UUID PRIMARY KEY,
    incident_id UUID NOT NULL REFERENCES incidents(id) ON DELETE CASCADE,
    author_id   UUID NOT NULL REFERENCES users(id),
    kind        TEXT NOT NULL CHECK (kind IN ('comment','status_change','assignment','severity_change')),
    message     TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX incident_updates_idx ON incident_updates (incident_id, created_at);

CREATE TABLE metrics (
    id          BIGSERIAL PRIMARY KEY,
    org_id      UUID NOT NULL,
    device_id   UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    metric_name TEXT NOT NULL CHECK (metric_name ~ '^[a-z0-9_.]{2,64}$'),
    value       DOUBLE PRECISION NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX metrics_device_metric_time_idx ON metrics (device_id, metric_name, recorded_at DESC);

CREATE TABLE device_events (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    device_id   UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    event_type  TEXT NOT NULL CHECK (char_length(event_type) BETWEEN 2 AND 64),
    severity    TEXT NOT NULL DEFAULT 'info' CHECK (severity IN ('info','warning','error','critical')),
    message     TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX device_events_idx ON device_events (org_id, device_id, created_at DESC);

CREATE TABLE alert_rules (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (char_length(name) BETWEEN 2 AND 120),
    metric_name TEXT NOT NULL,
    comparator  TEXT NOT NULL CHECK (comparator IN ('gt','gte','lt','lte')),
    threshold   DOUBLE PRECISION NOT NULL,
    severity    TEXT NOT NULL CHECK (severity IN ('info','warning','critical')),
    escalation_after_minutes INTEGER NOT NULL DEFAULT 30 CHECK (escalation_after_minutes BETWEEN 1 AND 10080),
    max_escalation_level INTEGER NOT NULL DEFAULT 2 CHECK (max_escalation_level BETWEEN 1 AND 5),
    is_active   BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);

CREATE TABLE alerts (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    rule_id     UUID REFERENCES alert_rules(id) ON DELETE SET NULL,
    device_id   UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    severity    TEXT NOT NULL CHECK (severity IN ('info','warning','critical')),
    status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','acknowledged','resolved')),
    message     TEXT NOT NULL,
    metric_value DOUBLE PRECISION,
    triggered_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    acknowledged_by UUID REFERENCES users(id),
    acknowledged_at TIMESTAMPTZ,
    resolved_at TIMESTAMPTZ,
    escalation_level INTEGER NOT NULL DEFAULT 0,
    escalated_at TIMESTAMPTZ,
    incident_id UUID REFERENCES incidents(id) ON DELETE SET NULL,
    CHECK (status <> 'acknowledged' OR acknowledged_by IS NOT NULL)
);
CREATE INDEX alerts_org_status_idx ON alerts (org_id, status, triggered_at DESC);
-- an alert rule can have only one live alert per device (deduplication)
CREATE UNIQUE INDEX alerts_live_dedupe_uq ON alerts (rule_id, device_id) WHERE status <> 'resolved' AND rule_id IS NOT NULL;

CREATE TABLE documents (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    title       TEXT NOT NULL CHECK (char_length(title) BETWEEN 2 AND 200),
    category    TEXT NOT NULL DEFAULT 'general' CHECK (category IN ('general','runbook','topology','policy','vendor','postmortem')),
    content     TEXT NOT NULL,
    site_id     UUID REFERENCES sites(id) ON DELETE SET NULL,
    device_id   UUID REFERENCES devices(id) ON DELETE SET NULL,
    author_id   UUID NOT NULL REFERENCES users(id),
    version     INTEGER NOT NULL DEFAULT 1,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX documents_org_idx ON documents (org_id, category);

CREATE TABLE audit_logs (
    id          BIGSERIAL PRIMARY KEY,
    org_id      UUID,
    actor_id    UUID,
    actor_email TEXT,
    action      TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   TEXT,
    details     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_org_time_idx ON audit_logs (org_id, created_at DESC);
CREATE INDEX audit_entity_idx ON audit_logs (entity_type, entity_id);

-- audit trail is append-only
CREATE FUNCTION audit_logs_immutable() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'audit_logs is append-only' USING ERRCODE = '42501';
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER audit_logs_no_update BEFORE UPDATE OR DELETE ON audit_logs
    FOR EACH ROW EXECUTE FUNCTION audit_logs_immutable();
-- config versions are immutable history
CREATE FUNCTION config_versions_immutable() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        RAISE EXCEPTION 'config_versions are immutable' USING ERRCODE = '42501';
    END IF;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER config_versions_no_update BEFORE UPDATE ON config_versions
    FOR EACH ROW EXECUTE FUNCTION config_versions_immutable();
