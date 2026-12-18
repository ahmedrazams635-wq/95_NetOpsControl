import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { del, patch, post } from '../api/client'
import { usePagedList } from '../api/hooks'
import { ALERT_SEVERITIES, ALERT_STATUSES, COMPARATORS, type Alert, type AlertRule, type AlertSeverity, type AlertStatus, type Comparator } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, Card, ConfirmDialog, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, Tabs, TextField, formErrors, useToast } from '../components/ui'
import { errMsg, fmtDate, relTime } from '../lib'

const OP: Record<Comparator, string> = { gt: '>', gte: '≥', lt: '<', lte: '≤' }

export default function Alerts() {
  const [tab, setTab] = useState<'alerts' | 'rules'>('alerts')
  return (
    <>
      <PageHeader title="Alerts & rules" subtitle="Alert acknowledgement, escalation and threshold rules" />
      <Tabs value={tab} onChange={setTab} tabs={[{ id: 'alerts', label: 'Alerts' }, { id: 'rules', label: 'Alert rules' }]} />
      {tab === 'alerts' ? <AlertList /> : <Rules />}
    </>
  )
}

function AlertList() {
  const { can } = useAuth()
  const toast = useToast()
  const nav = useNavigate()
  const [status, setStatus] = useState<AlertStatus | ''>('open')
  const [sev, setSev] = useState<AlertSeverity | ''>('')
  const list = usePagedList<Alert>('/alerts', { status, severity: sev }, 15, 20000)
  const [busyId, setBusyId] = useState<string | null>(null)
  const [escalating, setEscalating] = useState(false)
  const act = async (a: Alert, what: 'acknowledge' | 'resolve' | 'incident') => {
    setBusyId(a.id)
    try {
      const r = await post<{ incident_id?: string }>(`/alerts/${a.id}/${what}`)
      if (what === 'incident' && r.incident_id) { toast.success('Incident created from alert'); nav(`/incidents/${r.incident_id}`); return }
      toast.success(what === 'acknowledge' ? 'Alert acknowledged' : 'Alert resolved'); list.reload()
    } catch (e) { toast.error(errMsg(e)); list.reload() } finally { setBusyId(null) }
  }
  const canAck = can('ack_alert')
  return (
    <>
      <FilterBar>
        <SelectField label="Status" value={status} onChange={setStatus} options={ALERT_STATUSES} allowEmpty emptyLabel="All" />
        <SelectField label="Severity" value={sev} onChange={setSev} options={ALERT_SEVERITIES} allowEmpty emptyLabel="All" />
        {can('manage_alert_rules') && <Button onClick={() => setEscalating(true)}>Run escalation</Button>}
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(a) => a.id} empty={<div className="empty"><div className="empty-title">No alerts match</div></div>} columns={[
          { key: 's', header: 'Severity', render: (a) => <Badge value={a.severity} /> },
          { key: 'st', header: 'Status', render: (a) => <Badge value={a.status} /> },
          { key: 'd', header: 'Device', render: (a) => <Link to={`/devices/${a.device_id}`}>{a.device_name}</Link> },
          { key: 'm', header: 'Message', render: (a) => a.message },
          { key: 'e', header: 'Escalation', render: (a) => (a.escalation_level > 0 ? <Badge value="warning" tone="warn" label={`Level ${a.escalation_level}`} /> : '—') },
          { key: 't', header: 'Triggered', render: (a) => <span title={fmtDate(a.triggered_at)}>{relTime(a.triggered_at)}</span> },
          { key: 'x', header: '', render: (a) => (
            <div className="row gap-sm">
              {canAck && a.status === 'open' && <Button size="sm" busy={busyId === a.id} onClick={() => act(a, 'acknowledge')}>Acknowledge</Button>}
              {canAck && a.status !== 'resolved' && <Button size="sm" busy={busyId === a.id} onClick={() => act(a, 'resolve')}>Resolve</Button>}
              {a.incident_id ? <Link to={`/incidents/${a.incident_id}`}>Incident</Link> : canAck && a.status !== 'resolved' && <Button size="sm" busy={busyId === a.id} onClick={() => act(a, 'incident')}>Create incident</Button>}
            </div>
          ) },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {escalating && <ConfirmDialog title="Run escalation sweep?" confirmLabel="Run" message="Open alerts past their escalation window move up one level and are logged as events."
        onClose={() => setEscalating(false)} onConfirm={async () => { const r = await post<{ escalated: number }>('/alerts/escalate'); toast.success(`${r.escalated} alert(s) escalated`); list.reload() }} />}
    </>
  )
}

function RuleForm({ rule, onClose, onSaved }: { rule?: AlertRule; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ name: rule?.name ?? '', metric_name: rule?.metric_name ?? '', comparator: (rule?.comparator ?? 'gt') as Comparator, threshold: rule ? String(rule.threshold) : '', severity: (rule?.severity ?? 'warning') as AlertSeverity, escalation_after_minutes: String(rule?.escalation_after_minutes ?? 30), max_escalation_level: String(rule?.max_escalation_level ?? 2), is_active: rule?.is_active ?? true })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    if (f.threshold.trim() === '' || Number.isNaN(Number(f.threshold))) { setErrs({ threshold: 'Enter a number' }); setBusy(false); return }
    const body = { name: f.name.trim(), metric_name: f.metric_name.trim(), comparator: f.comparator, threshold: Number(f.threshold), severity: f.severity, escalation_after_minutes: Number(f.escalation_after_minutes), max_escalation_level: Number(f.max_escalation_level), is_active: f.is_active }
    try { if (rule) await patch(`/alert-rules/${rule.id}`, body); else await post('/alert-rules', body); toast.success('Rule saved'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={rule ? 'Edit alert rule' : 'New alert rule'} onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <div className="form-grid">
        <TextField label="Name" value={f.name} onChange={(v) => setF({ ...f, name: v })} error={errs.name} required />
        <TextField label="Metric" value={f.metric_name} onChange={(v) => setF({ ...f, metric_name: v })} error={errs.metric_name} required placeholder="cpu_percent" />
        <SelectField label="Comparator" value={f.comparator} onChange={(v) => setF({ ...f, comparator: (v || 'gt') as Comparator })} options={COMPARATORS.map((c) => ({ value: c, label: `${c} (${OP[c]})` }))} />
        <TextField label="Threshold" value={f.threshold} onChange={(v) => setF({ ...f, threshold: v })} error={errs.threshold} required type="number" />
        <SelectField label="Severity" value={f.severity} onChange={(v) => setF({ ...f, severity: (v || 'warning') as AlertSeverity })} options={ALERT_SEVERITIES} />
        <TextField label="Escalate after (minutes)" value={f.escalation_after_minutes} onChange={(v) => setF({ ...f, escalation_after_minutes: v })} error={errs.escalation_after_minutes} type="number" />
        <TextField label="Max escalation level" value={f.max_escalation_level} onChange={(v) => setF({ ...f, max_escalation_level: v })} error={errs.max_escalation_level} type="number" />
      </div>
      <label className="row gap-sm"><input type="checkbox" style={{ width: 'auto' }} checked={f.is_active} onChange={(e) => setF({ ...f, is_active: e.target.checked })} /> Rule is active</label>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Save rule</Button></div>
    </Modal>
  )
}

function Rules() {
  const { can } = useAuth()
  const toast = useToast()
  const list = usePagedList<AlertRule>('/alert-rules', {}, 20)
  const [edit, setEdit] = useState<AlertRule | 'new' | null>(null)
  const [remove, setRemove] = useState<AlertRule | null>(null)
  const canManage = can('manage_alert_rules')
  return (
    <Card title="Threshold rules" actions={canManage && <Button size="sm" variant="primary" onClick={() => setEdit('new')}>New rule</Button>}>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <DataTable rows={list.data.items} rowKey={(r) => r.id} empty={<div className="empty"><div className="empty-title">No alert rules</div></div>} columns={[
          { key: 'n', header: 'Name', render: (r) => <strong>{r.name}</strong> },
          { key: 'c', header: 'Condition', render: (r) => <span className="mono">{r.metric_name} {OP[r.comparator]} {r.threshold}</span> },
          { key: 's', header: 'Severity', render: (r) => <Badge value={r.severity} /> },
          { key: 'e', header: 'Escalation', render: (r) => `${r.escalation_after_minutes} min · max L${r.max_escalation_level}` },
          { key: 'a', header: 'Active', render: (r) => <Badge value={r.is_active ? 'active' : 'draft'} label={r.is_active ? 'Active' : 'Disabled'} /> },
          ...(canManage ? [{ key: 'x', header: '', render: (r: AlertRule) => <div className="row gap-sm"><Button size="sm" onClick={() => setEdit(r)}>Edit</Button><Button size="sm" variant="danger" onClick={() => setRemove(r)}>Delete</Button></div> }] : []),
        ]} />
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {edit && <RuleForm rule={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} onSaved={list.reload} />}
      {remove && <ConfirmDialog title={`Delete rule “${remove.name}”?`} danger confirmLabel="Delete" message="Existing alerts are kept." onClose={() => setRemove(null)} onConfirm={async () => { await del(`/alert-rules/${remove.id}`); toast.success('Rule deleted'); list.reload() }} />}
    </Card>
  )
}
