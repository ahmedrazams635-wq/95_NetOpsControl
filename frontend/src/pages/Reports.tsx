import { useState } from 'react'
import { get } from '../api/client'
import { useFetch } from '../api/hooks'
import type { ChangeReport, IncidentReport } from '../api/types'
import { BarList, Card, DataTable, ErrorBanner, PageHeader, Spinner, Stat, TextField } from '../components/ui'
import { localInputToIso, titleCase } from '../lib'

export default function Reports() {
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const q = { from: from ? localInputToIso(from) : undefined, to: to ? localInputToIso(to) : undefined }
  const inc = useFetch<IncidentReport>(() => get('/reports/incidents', q), [from, to])
  const chg = useFetch<ChangeReport>(() => get('/reports/changes', q), [from, to])
  const pct = (v: number | null) => (v === null ? '—' : `${Math.round(v * 100)}%`)
  return (
    <>
      <PageHeader title="Reports & analytics" subtitle="Incident and change management performance" />
      <div className="filters"><TextField label="From" type="datetime-local" value={from} onChange={setFrom} /><TextField label="To" type="datetime-local" value={to} onChange={setTo} /></div>
      <h2 style={{ margin: '8px 0 12px' }}>Incidents</h2>
      {inc.error ? <ErrorBanner error={inc.error} onRetry={inc.reload} /> : inc.loading && !inc.data ? <Spinner /> : inc.data && (
        <div className="grid grid-2">
          <Card title="Mean time to resolve by severity">
            <DataTable rows={inc.data.by_severity} rowKey={(r) => r.severity} empty={<div className="muted">No incidents in range.</div>} columns={[
              { key: 's', header: 'Severity', render: (r) => r.severity.toUpperCase() },
              { key: 'c', header: 'Incidents', render: (r) => r.count },
              { key: 'm', header: 'MTTR', render: (r) => (r.mean_time_to_resolve_minutes === null ? '—' : r.mean_time_to_resolve_minutes >= 120 ? `${(r.mean_time_to_resolve_minutes / 60).toFixed(1)} h` : `${Math.round(r.mean_time_to_resolve_minutes)} min`) },
            ]} />
          </Card>
          <Card title="Incidents by status"><BarList data={inc.data.by_status} order={['open', 'acknowledged', 'investigating', 'mitigated', 'resolved', 'closed']} /></Card>
          <Card title="Most affected devices">
            <DataTable rows={inc.data.most_affected_devices} rowKey={(r) => r.device} empty={<div className="muted">None</div>} columns={[{ key: 'd', header: 'Device', render: (r) => r.device }, { key: 'n', header: 'Incidents', render: (r) => r.incidents }]} />
          </Card>
        </div>
      )}
      <h2 style={{ margin: '24px 0 12px' }}>Changes</h2>
      {chg.error ? <ErrorBanner error={chg.error} onRetry={chg.reload} /> : chg.loading && !chg.data ? <Spinner /> : chg.data && (
        <>
          <div className="grid grid-auto" style={{ marginBottom: 16 }}>
            <Stat label="Approval rate" value={pct(chg.data.approval_rate)} />
            <Stat label="Avg hours to decision" value={chg.data.average_hours_to_decision === null ? '—' : chg.data.average_hours_to_decision.toFixed(1)} />
            <Stat label="Deployments succeeded" value={chg.data.deployments.succeeded} tone="good" />
            <Stat label="Failed / rolled back" value={chg.data.deployments.failed_or_rolled_back} tone={chg.data.deployments.failed_or_rolled_back ? 'bad' : undefined} />
          </div>
          <div className="grid grid-2">
            <Card title="Changes by status"><BarList data={chg.data.by_status} order={['draft', 'pending_approval', 'approved', 'implemented', 'rejected', 'failed', 'cancelled']} /></Card>
            <Card title="Changes by risk"><BarList data={chg.data.by_risk} order={['low', 'medium', 'high']} toneOf={(k) => (k === 'high' ? 'bad' : k === 'medium' ? 'warn' : 'info')} /></Card>
          </div>
        </>
      )}
      <p className="muted" style={{ marginTop: 12 }}>{titleCase('filters apply to incident open date and change creation date; deployment counts are all-time')}</p>
    </>
  )
}
