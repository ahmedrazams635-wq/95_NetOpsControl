import { Link } from 'react-router-dom'
import { get } from '../api/client'
import { useFetch } from '../api/hooks'
import type { Alert, DashboardSummary, Page } from '../api/types'
import { Badge, BarList, Card, DataTable, ErrorBanner, PageHeader, Spinner, Stat } from '../components/ui'
import { fmtDate, relTime } from '../lib'

export default function Dashboard() {
  const sum = useFetch<DashboardSummary>(() => get('/dashboard/summary'), [], 20000)
  const alerts = useFetch<Page<Alert>>(() => get('/alerts', { status: 'open', per_page: 6 }), [], 20000)
  if (sum.loading && !sum.data) return <Spinner />
  if (sum.error && !sum.data) return <ErrorBanner error={sum.error} onRetry={sum.reload} />
  const d = sum.data!
  const total = (m: Record<string, number>) => Object.values(m).reduce((a, b) => a + b, 0)
  return (
    <>
      <PageHeader title="Operations dashboard" subtitle="Live overview of your network (refreshes every 20 s)" />
      {sum.error && <ErrorBanner error={sum.error} onRetry={sum.reload} />}
      <div className="grid grid-auto" style={{ marginBottom: 16 }}>
        <Stat label="Sites" value={d.sites} />
        <Stat label="Devices" value={total(d.devices_by_status)} hint={`${d.devices_by_status.offline ?? 0} offline`} tone={d.devices_by_status.offline ? 'bad' : 'good'} />
        <Stat label="Open incidents" value={total(d.open_incidents_by_severity)} tone={total(d.open_incidents_by_severity) ? 'warn' : 'good'} />
        <Stat label="Active alerts" value={total(d.active_alerts_by_severity)} hint={`${d.unacknowledged_critical_alerts} critical unacknowledged`} tone={d.unacknowledged_critical_alerts ? 'bad' : 'info'} />
        <Stat label="Pending approvals" value={d.pending_approvals} tone={d.pending_approvals ? 'warn' : undefined} />
      </div>
      <div className="grid grid-3" style={{ marginBottom: 16 }}>
        <Card title="Devices by status"><BarList data={d.devices_by_status} order={['active', 'maintenance', 'offline', 'decommissioned']} /></Card>
        <Card title="Links by status"><BarList data={d.links_by_status} order={['up', 'degraded', 'down']} /></Card>
        <Card title="Open incidents by severity"><BarList data={d.open_incidents_by_severity} order={['sev1', 'sev2', 'sev3', 'sev4']} /></Card>
      </div>
      <div className="grid grid-2">
        <Card title="Open alerts" actions={<Link to="/alerts">View all</Link>}>
          {alerts.error ? <ErrorBanner error={alerts.error} onRetry={alerts.reload} /> : (
            <DataTable rows={alerts.data?.items ?? []} rowKey={(a) => a.id}
              empty={<div className="muted">No open alerts 🎉</div>}
              columns={[
                { key: 's', header: 'Severity', render: (a) => <Badge value={a.severity} /> },
                { key: 'd', header: 'Device', render: (a) => <Link to={`/devices/${a.device_id}`}>{a.device_name}</Link> },
                { key: 'm', header: 'Message', render: (a) => a.message },
                { key: 't', header: 'Triggered', render: (a) => relTime(a.triggered_at) },
              ]} />
          )}
        </Card>
        <Card title="Upcoming maintenance" actions={<Link to="/maintenance">Calendar</Link>}>
          <DataTable rows={d.upcoming_maintenance} rowKey={(w) => w.id}
            empty={<div className="muted">No upcoming windows</div>}
            columns={[
              { key: 't', header: 'Window', render: (w) => w.title },
              { key: 's', header: 'Starts', render: (w) => fmtDate(w.starts_at) },
              { key: 'st', header: 'Status', render: (w) => <Badge value={w.status} /> },
            ]} />
        </Card>
      </div>
      <div className="grid grid-2" style={{ marginTop: 16 }}>
        <Card title="Change requests by status"><BarList data={d.changes_by_status} order={['draft', 'pending_approval', 'approved', 'implemented', 'rejected', 'failed', 'cancelled']} /></Card>
        <Card title="Active alerts by severity"><BarList data={d.active_alerts_by_severity} order={['critical', 'warning', 'info']} /></Card>
      </div>
    </>
  )
}
