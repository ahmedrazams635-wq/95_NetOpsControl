import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { get, patch, post } from '../api/client'
import { useDebounced, useFetch, usePagedList } from '../api/hooks'
import { CHANGE_STATUSES, CHANGE_TYPES, RISK_LEVELS, type Change, type ChangeRow, type ChangeStatus, type ChangeType, type Device, type Page, type RiskLevel } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate } from '../lib'

export function DevicePicker({ value, onChange, error, includeDecommissioned }: { value: string[]; onChange: (v: string[]) => void; error?: string; includeDecommissioned?: boolean }) {
  const devices = useFetch<Page<Device>>(() => get('/devices', { per_page: 100 }), [])
  const items = (devices.data?.items ?? []).filter((d) => includeDecommissioned || d.status !== 'decommissioned')
  return (
    <div className={`field ${error ? 'field-error' : ''}`}>
      <label>Devices{value.length ? ` (${value.length} selected)` : ''}</label>
      <div style={{ maxHeight: 180, overflowY: 'auto', border: '1px solid #c3cbd8', borderRadius: 6, padding: 8 }}>
        {devices.loading ? 'Loading…' : items.map((d) => (
          <label key={d.id} className="row gap-sm" style={{ fontWeight: 400, padding: '2px 0' }}>
            <input type="checkbox" style={{ width: 'auto' }} checked={value.includes(d.id)} onChange={(e) => onChange(e.target.checked ? [...value, d.id] : value.filter((x) => x !== d.id))} />
            {d.name} <span className="muted">({d.site_name})</span>
          </label>
        ))}
      </div>
      {error && <div className="field-msg" role="alert">{error}</div>}
    </div>
  )
}

export function ChangeForm({ change, onClose, onSaved }: { change?: Change; onClose: () => void; onSaved: (c: { id: string }) => void }) {
  const toast = useToast()
  const [f, setF] = useState({ title: change?.title ?? '', description: change?.description ?? '', change_type: (change?.change_type ?? 'normal') as ChangeType, risk_level: (change?.risk_level ?? 'medium') as RiskLevel, rollback_plan: change?.rollback_plan ?? '' })
  const [deviceIds, setDeviceIds] = useState<string[]>(change?.devices.map((d) => d.id) ?? [])
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try {
      const body = { title: f.title.trim(), description: f.description.trim() || undefined, change_type: f.change_type, risk_level: f.risk_level, rollback_plan: f.rollback_plan.trim() || undefined, device_ids: deviceIds }
      const c = change ? await patch<{ id: string }>(`/change-requests/${change.id}`, body) : await post<{ id: string }>('/change-requests', body)
      toast.success(change ? 'Change request updated' : 'Change request created as draft'); onSaved(c); onClose()
    } catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={change ? 'Edit change request' : 'New change request'} onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Title" value={f.title} onChange={(v) => setF({ ...f, title: v })} error={errs.title} required />
      <TextArea label="Description" value={f.description} onChange={(v) => setF({ ...f, description: v })} error={errs.description} rows={3} />
      <div className="form-grid">
        <SelectField label="Change type" value={f.change_type} onChange={(v) => setF({ ...f, change_type: (v || 'normal') as ChangeType })} options={CHANGE_TYPES} />
        <SelectField label="Risk level" value={f.risk_level} onChange={(v) => setF({ ...f, risk_level: (v || 'medium') as RiskLevel })} options={RISK_LEVELS} hint="High risk requires a rollback plan before submission." />
      </div>
      <TextArea label="Rollback plan" value={f.rollback_plan} onChange={(v) => setF({ ...f, rollback_plan: v })} error={errs.rollback_plan} rows={3} />
      <DevicePicker value={deviceIds} onChange={setDeviceIds} error={errs.device_ids} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>{change ? 'Save changes' : 'Create draft'}</Button></div>
    </Modal>
  )
}

export default function Changes() {
  const { can, me } = useAuth()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [status, setStatus] = useState<ChangeStatus | ''>('')
  const [risk, setRisk] = useState<RiskLevel | ''>('')
  const [mine, setMine] = useState(false)
  const dq = useDebounced(q)
  const list = usePagedList<ChangeRow>('/change-requests', { q: dq, status, risk_level: risk, requester_id: mine ? me?.user.id : '' })
  const [creating, setCreating] = useState(false)
  return (
    <>
      <PageHeader title="Change requests" subtitle="Network change requests and approval workflow" actions={<>
        <Button onClick={() => { setStatus('pending_approval'); setMine(false) }}>Approvals queue</Button>
        {can('create_change') && <Button variant="primary" onClick={() => setCreating(true)}>New change request</Button>}
      </>} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Title or description" />
        <SelectField label="Status" value={status} onChange={setStatus} options={CHANGE_STATUSES} allowEmpty emptyLabel="All statuses" />
        <SelectField label="Risk" value={risk} onChange={setRisk} options={RISK_LEVELS} allowEmpty emptyLabel="Any risk" />
        <label className="row gap-sm" style={{ paddingBottom: 8 }}><input type="checkbox" style={{ width: 'auto' }} checked={mine} onChange={(e) => setMine(e.target.checked)} />My requests</label>
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(c) => c.id} onRowClick={(c) => nav(`/changes/${c.id}`)} empty={<div className="empty"><div className="empty-title">No change requests</div></div>} columns={[
          { key: 't', header: 'Title', render: (c) => <Link to={`/changes/${c.id}`} onClick={(e) => e.stopPropagation()}><strong>{c.title}</strong></Link> },
          { key: 's', header: 'Status', render: (c) => <Badge value={c.status} /> },
          { key: 'r', header: 'Risk', render: (c) => <Badge value={c.risk_level} /> },
          { key: 'ty', header: 'Type', render: (c) => <Badge value={c.change_type} /> },
          { key: 'rq', header: 'Requester', render: (c) => c.requester_name ?? '—' },
          { key: 'cr', header: 'Created', render: (c) => fmtDate(c.created_at) },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {creating && <ChangeForm onClose={() => setCreating(false)} onSaved={(c) => nav(`/changes/${c.id}`)} />}
    </>
  )
}
