import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { get, post } from '../api/client'
import { useDebounced, useFetch, usePagedList } from '../api/hooks'
import { INCIDENT_STATUSES, SEVERITIES, type Device, type IncidentRow, type IncidentSeverity, type IncidentStatus, type Page, type User } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, Tabs, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate, relTime } from '../lib'

export function useAssignees() {
  return useFetch<Page<User>>(() => get('/users', { per_page: 100, is_active: true }), [])
}

function IncidentForm({ onClose, onSaved }: { onClose: () => void; onSaved: (i: { id: string }) => void }) {
  const toast = useToast()
  const { can, me } = useAuth()
  const devices = useFetch<Page<Device>>(() => get('/devices', { per_page: 100 }), [])
  const users = useAssignees()
  const [f, setF] = useState({ title: '', description: '', severity: 'sev3' as IncidentSeverity, device_id: '', assignee_id: '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const device = devices.data?.items.find((d) => d.id === f.device_id)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try {
      const i = await post<{ id: string }>('/incidents', { title: f.title.trim(), description: f.description.trim() || undefined, severity: f.severity, device_id: f.device_id || undefined, site_id: device?.site_id, assignee_id: f.assignee_id || undefined })
      toast.success('Incident created'); onSaved(i); onClose()
    } catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  const assignable = (users.data?.items ?? []).filter((u) => u.role !== 'auditor')
  return (
    <Modal title="Report incident" onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Title" value={f.title} onChange={(v) => setF({ ...f, title: v })} error={errs.title} required />
      <TextArea label="Description" value={f.description} onChange={(v) => setF({ ...f, description: v })} rows={3} error={errs.description} />
      <div className="form-grid">
        <SelectField label="Severity" value={f.severity} onChange={(v) => setF({ ...f, severity: (v || 'sev3') as IncidentSeverity })} options={SEVERITIES} />
        <SelectField label="Affected device" value={f.device_id} onChange={(v) => setF({ ...f, device_id: v })} allowEmpty emptyLabel="None" options={(devices.data?.items ?? []).map((d) => ({ value: d.id, label: d.name }))} error={errs.device_id} />
        {can('assign_incident') && <SelectField label="Assignee" value={f.assignee_id} onChange={(v) => setF({ ...f, assignee_id: v })} allowEmpty emptyLabel={`Unassigned (claim later)`} options={assignable.map((u) => ({ value: u.id, label: `${u.full_name}${u.id === me?.user.id ? ' (me)' : ''}` }))} error={errs.assignee_id} />}
      </div>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Create incident</Button></div>
    </Modal>
  )
}

export default function Incidents() {
  const { can, me } = useAuth()
  const nav = useNavigate()
  const [view, setView] = useState<'list' | 'board'>('list')
  const [q, setQ] = useState('')
  const [status, setStatus] = useState<IncidentStatus | ''>('')
  const [sev, setSev] = useState<IncidentSeverity | ''>('')
  const [openOnly, setOpenOnly] = useState(true)
  const [mine, setMine] = useState(false)
  const dq = useDebounced(q)
  const list = usePagedList<IncidentRow>('/incidents', { q: dq, status, severity: sev, open_only: openOnly && !status ? true : undefined, assignee_id: mine ? me?.user.id : '' }, view === 'board' ? 100 : 15, 30000)
  const [creating, setCreating] = useState(false)
  const canCreate = can('manage_incidents') || can('ack_alert')
  const board = (INCIDENT_STATUSES.filter((s) => s !== 'closed' || !openOnly))
  return (
    <>
      <PageHeader title="Incidents" subtitle="Outage and incident management" actions={canCreate && <Button variant="primary" onClick={() => setCreating(true)}>Report incident</Button>} />
      <Tabs value={view} onChange={setView} tabs={[{ id: 'list', label: 'List' }, { id: 'board', label: 'Board' }]} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Title or description" />
        <SelectField label="Severity" value={sev} onChange={setSev} options={SEVERITIES} allowEmpty emptyLabel="All" />
        <SelectField label="Status" value={status} onChange={setStatus} options={INCIDENT_STATUSES} allowEmpty emptyLabel="All" />
        <label className="row gap-sm" style={{ paddingBottom: 8 }}><input type="checkbox" style={{ width: 'auto' }} checked={openOnly} onChange={(e) => setOpenOnly(e.target.checked)} />Open only</label>
        <label className="row gap-sm" style={{ paddingBottom: 8 }}><input type="checkbox" style={{ width: 'auto' }} checked={mine} onChange={(e) => setMine(e.target.checked)} />Assigned to me</label>
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && (view === 'list' ? <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(i) => i.id} onRowClick={(i) => nav(`/incidents/${i.id}`)} empty={<div className="empty"><div className="empty-title">No incidents match</div></div>} columns={[
          { key: 'sv', header: 'Sev', render: (i) => <Badge value={i.severity} /> },
          { key: 't', header: 'Title', render: (i) => <Link to={`/incidents/${i.id}`} onClick={(e) => e.stopPropagation()}><strong>{i.title}</strong></Link> },
          { key: 's', header: 'Status', render: (i) => <Badge value={i.status} /> },
          { key: 'a', header: 'Assignee', render: (i) => i.assignee_name ?? <span className="muted">Unassigned</span> },
          { key: 'o', header: 'Opened', render: (i) => <span title={fmtDate(i.opened_at)}>{relTime(i.opened_at)}</span> },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </> : (
        <div className="board">
          {board.map((s) => (
            <div className="board-col" key={s}><h4>{s.replace('_', ' ')} ({list.data!.items.filter((i) => i.status === s).length})</h4>
              {list.data!.items.filter((i) => i.status === s).map((i) => (
                <div key={i.id} className="board-card" onClick={() => nav(`/incidents/${i.id}`)}><div className="row between"><Badge value={i.severity} /><span className="muted">{relTime(i.opened_at)}</span></div><div style={{ marginTop: 6 }}>{i.title}</div><div className="muted">{i.assignee_name ?? 'Unassigned'}</div></div>
              ))}
            </div>
          ))}
        </div>
      ))}
      {creating && <IncidentForm onClose={() => setCreating(false)} onSaved={(i) => nav(`/incidents/${i.id}`)} />}
    </>
  )
}
