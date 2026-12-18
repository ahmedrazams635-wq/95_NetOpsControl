export type Role = 'platform_admin' | 'org_admin' | 'network_engineer' | 'operations_manager' | 'incident_responder' | 'auditor'

export type Permission =
  | 'manage_organizations' | 'manage_users' | 'write_inventory' | 'write_config' | 'ingest_telemetry'
  | 'run_deployment' | 'view_secrets' | 'create_change' | 'manage_maintenance' | 'write_docs'
  | 'approve_change' | 'manage_alert_rules' | 'assign_incident' | 'manage_incidents' | 'ack_alert' | 'read_audit'

export const ROLES: Role[] = ['org_admin', 'network_engineer', 'operations_manager', 'incident_responder', 'auditor']

export type DeviceType = 'router' | 'switch' | 'firewall' | 'server' | 'access_point' | 'load_balancer'
export type DeviceStatus = 'active' | 'maintenance' | 'offline' | 'decommissioned'
export type Criticality = 'low' | 'medium' | 'high' | 'critical'
export type SiteType = 'headquarters' | 'datacenter' | 'branch' | 'colocation' | 'remote'
export type LinkType = 'ethernet' | 'fiber' | 'wan' | 'vpn' | 'wireless'
export type LinkStatus = 'up' | 'down' | 'degraded'
export type ChangeType = 'standard' | 'normal' | 'emergency'
export type RiskLevel = 'low' | 'medium' | 'high'
export type ChangeStatus = 'draft' | 'pending_approval' | 'approved' | 'rejected' | 'implemented' | 'failed' | 'cancelled'
export type MaintenanceStatus = 'scheduled' | 'in_progress' | 'completed' | 'cancelled'
export type DeploymentStatus = 'running' | 'succeeded' | 'failed' | 'rolled_back'
export type IncidentSeverity = 'sev1' | 'sev2' | 'sev3' | 'sev4'
export type IncidentStatus = 'open' | 'acknowledged' | 'investigating' | 'mitigated' | 'resolved' | 'closed'
export type AlertSeverity = 'info' | 'warning' | 'critical'
export type AlertStatus = 'open' | 'acknowledged' | 'resolved'
export type Comparator = 'gt' | 'gte' | 'lt' | 'lte'
export type DocCategory = 'general' | 'runbook' | 'topology' | 'policy' | 'vendor' | 'postmortem'
export type EventSeverity = 'info' | 'warning' | 'error' | 'critical'
export type Health = 'healthy' | 'degraded' | 'critical' | 'unknown'

export const DEVICE_TYPES: DeviceType[] = ['router', 'switch', 'firewall', 'server', 'access_point', 'load_balancer']
export const DEVICE_STATUSES: DeviceStatus[] = ['active', 'maintenance', 'offline', 'decommissioned']
export const CRITICALITIES: Criticality[] = ['low', 'medium', 'high', 'critical']
export const SITE_TYPES: SiteType[] = ['headquarters', 'datacenter', 'branch', 'colocation', 'remote']
export const LINK_TYPES: LinkType[] = ['ethernet', 'fiber', 'wan', 'vpn', 'wireless']
export const LINK_STATUSES: LinkStatus[] = ['up', 'down', 'degraded']
export const CHANGE_TYPES: ChangeType[] = ['standard', 'normal', 'emergency']
export const RISK_LEVELS: RiskLevel[] = ['low', 'medium', 'high']
export const CHANGE_STATUSES: ChangeStatus[] = ['draft', 'pending_approval', 'approved', 'rejected', 'implemented', 'failed', 'cancelled']
export const MAINT_STATUSES: MaintenanceStatus[] = ['scheduled', 'in_progress', 'completed', 'cancelled']
export const SEVERITIES: IncidentSeverity[] = ['sev1', 'sev2', 'sev3', 'sev4']
export const INCIDENT_STATUSES: IncidentStatus[] = ['open', 'acknowledged', 'investigating', 'mitigated', 'resolved', 'closed']
export const ALERT_SEVERITIES: AlertSeverity[] = ['info', 'warning', 'critical']
export const ALERT_STATUSES: AlertStatus[] = ['open', 'acknowledged', 'resolved']
export const COMPARATORS: Comparator[] = ['gt', 'gte', 'lt', 'lte']
export const DOC_CATEGORIES: DocCategory[] = ['general', 'runbook', 'topology', 'policy', 'vendor', 'postmortem']
export const EVENT_SEVERITIES: EventSeverity[] = ['info', 'warning', 'error', 'critical']

export interface Page<T> { items: T[]; page: number; per_page: number; total: number; total_pages: number }

export interface User { id: string; org_id: string | null; email: string; full_name: string; role: Role; is_active: boolean; created_at: string }
export interface Org { id: string; name: string; slug: string; is_active: boolean; created_at: string }
export interface Me { user: User; effective_org_id: string | null; permissions: Permission[] }
export interface LoginResponse { access_token: string; token_type: string; expires_in: number; user: User }

export interface Site { id: string; org_id: string; name: string; code: string; site_type: SiteType; address: string | null; city: string | null; country: string | null; timezone: string | null; created_at: string; device_count: number }
export interface Device {
  id: string; org_id: string; site_id: string; site_name: string; name: string; hostname: string | null; device_type: DeviceType
  vendor: string | null; model: string | null; serial_number: string | null; mgmt_ip: string | null; os_version: string | null
  status: DeviceStatus; criticality: Criticality; has_credentials: boolean; created_at: string; updated_at: string
}
export interface CredentialMeta { device_id: string; username: string; has_secret: boolean; updated_at: string }
export interface Link { id: string; device_a_id: string; device_a_name: string; device_b_id: string; device_b_name: string; a_interface: string; b_interface: string; link_type: LinkType; bandwidth_mbps: number | null; status: LinkStatus; created_at: string }
export interface TopoNode { id: string; name: string; device_type: DeviceType; status: DeviceStatus; criticality: Criticality; site_id: string }
export interface TopoEdge { id: string; source: string; target: string; a_interface: string; b_interface: string; link_type: LinkType; bandwidth_mbps: number | null; status: LinkStatus }
export interface Topology { nodes: TopoNode[]; edges: TopoEdge[] }
export interface Neighbor { link_id: string; local_interface: string; remote_interface: string; link_status: LinkStatus; neighbor_id: string; neighbor_name: string; neighbor_type: DeviceType; neighbor_status: DeviceStatus }
export interface PathResult { reachable: boolean; hops: number | null; path: { id: string; name: string }[] }

export interface ConfigMeta { id: string; device_id: string; version: number; checksum: string; comment: string | null; author_id: string | null; author_name: string | null; change_request_id: string | null; size_bytes: number; line_count: number; created_at: string }
export interface ConfigFull { id: string; device_id: string; version: number; checksum: string; comment: string | null; author_id: string | null; change_request_id: string | null; content: string; created_at: string }
export interface DiffChange { type: 'added' | 'removed'; old_line: number | null; new_line: number | null; text: string }
export interface ConfigDiff { device_id: string; from_version: number; to_version: number; identical: boolean; stats: { added: number; removed: number; unchanged: number }; changes: DiffChange[]; unified: string; redacted: boolean }

export interface ChangeRow { id: string; title: string; description: string | null; change_type: ChangeType; risk_level: RiskLevel; status: ChangeStatus; requester_id: string; requester_name: string | null; decided_by: string | null; decision_comment: string | null; decided_at: string | null; rollback_plan: string | null; version: number; created_at: string; updated_at: string }
export interface Change extends ChangeRow { devices: { id: string; name: string; device_type: DeviceType }[] }
export interface Deployment { id: string; change_request_id: string; window_id: string | null; status: DeploymentStatus; notes: string | null; executed_by: string | null; started_at: string; finished_at: string | null }

export interface Window { id: string; title: string; description: string | null; change_request_id: string | null; starts_at: string; ends_at: string; status: MaintenanceStatus; created_by: string | null; created_at: string; devices?: { id: string; name: string }[] }
export interface Conflict { window_id: string; window_title: string; window_status: string; device_id: string; device_name: string; starts_at: string; ends_at: string }
export interface ConflictCheck { has_conflicts: boolean; conflicts: Conflict[] }

export interface IncidentRow { id: string; title: string; description: string | null; severity: IncidentSeverity; status: IncidentStatus; reporter_id: string | null; assignee_id: string | null; assignee_name: string | null; site_id: string | null; device_id: string | null; resolution_summary: string | null; opened_at: string; resolved_at: string | null; closed_at: string | null; version: number }
export interface TimelineEntry { id: string; author_id: string | null; author_name: string | null; kind: 'comment' | 'status_change' | 'assignment' | 'severity_change'; message: string; created_at: string }
export interface Incident extends IncidentRow { timeline: TimelineEntry[] }

export interface MetricPoint { metric_name: string; value: number; recorded_at: string }
export interface DeviceHealth { device_id: string; device_status: DeviceStatus; health: Health; open_alerts: { critical: number; warning: number; info: number }; last_seen: string | null; latest_metrics: MetricPoint[] }
export interface EventRow { id: string; device_id: string | null; device_name: string | null; event_type: string; severity: EventSeverity; message: string; created_at: string }
export interface AlertRule { id: string; name: string; metric_name: string; comparator: Comparator; threshold: number; severity: AlertSeverity; escalation_after_minutes: number; max_escalation_level: number; is_active: boolean; created_at: string }
export interface Alert { id: string; rule_id: string | null; device_id: string; device_name: string; severity: AlertSeverity; status: AlertStatus; message: string; metric_value: number | null; triggered_at: string; acknowledged_by: string | null; acknowledged_at: string | null; resolved_at: string | null; escalation_level: number; escalated_at: string | null; incident_id: string | null }
export interface Doc { id: string; title: string; category: DocCategory; content: string; site_id: string | null; device_id: string | null; author_id: string | null; version: number; created_at: string; updated_at: string }
export interface AuditRow { id: string; org_id: string | null; actor_id: string | null; actor_email: string | null; action: string; entity_type: string; entity_id: string | null; details: Record<string, unknown>; created_at: string }

export interface DashboardSummary {
  sites: number
  devices_by_status: Record<string, number>
  devices_by_type: Record<string, number>
  links_by_status: Record<string, number>
  open_incidents_by_severity: Record<string, number>
  active_alerts_by_severity: Record<string, number>
  unacknowledged_critical_alerts: number
  changes_by_status: Record<string, number>
  pending_approvals: number
  upcoming_maintenance: { id: string; title: string; starts_at: string; ends_at: string; status: MaintenanceStatus }[]
}
export interface IncidentReport {
  by_severity: { severity: string; count: number; mean_time_to_resolve_minutes: number | null }[]
  by_status: Record<string, number>
  most_affected_devices: { device: string; incidents: number }[]
}
export interface ChangeReport {
  by_status: Record<string, number>
  by_risk: Record<string, number>
  approval_rate: number | null
  average_hours_to_decision: number | null
  deployments: { succeeded: number; failed_or_rolled_back: number }
}
