import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { post } from '../api/client'
import { useDebounced, usePagedList } from '../api/hooks'
import { MAINT_STATUSES, type Change, type ConflictCheck, type MaintenanceStatus, type Window } from '../api/types'
import { ApiError } from '../api/client'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, Card, ConfirmDialog, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, Tabs, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate, isoToLocalInput, localInputToIso } from '../lib'
import { DevicePicker } from './Changes'
import type { Conflict } from '../api/types'

function defaultStart() {
  const d = new Date(Date.now() + 3600_000)
  d.setMinutes(0, 0, 0)
  return d
}

function ConflictList({ conflicts }: { conflicts: Conflict[] }) {
  return (
    <div className="banner banner-error" role="alert" style={{ display: 'block' }}>
      <strong>Schedule conflict</strong>
      <ul style={{ margin: '6px 0 0', paddingLeft: 18 }}>
        {conflicts.map((c, i) => <li key={i}>{c.device_name} is already booked in “{c.window_title}” ({fmtDate(c.starts_at)} – {fmtDate(c.ends_at)})</li>)}
      </ul>
    </div>
  )
}

export function WindowForm({ change, onClose, onSaved }: { change?: Change; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [title, setTitle] = useState(change ? `Maintenance: ${change.title}` : '')
  const [description, setDescription] = useState('')
  const [starts, setStarts] = useState(isoToLocalInput(defaultStart().toISOString()))
  const [ends, setEnds] = useState(isoToLocalInput(new Date(defaultStart().getTime() + 2 * 3600_000).toISOString()))
  const [deviceIds, setDeviceIds] = useState<string[]>(change?.devices.map((d) => d.id) ?? [])
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [conflicts, setConflicts] = useState<Conflict[]>([])
  const [busy, setBusy] = useState(false)
  const dStarts = useDebounced(starts, 400), dEnds = useDebounced(ends, 400), dDevs = useDebounced(deviceIds, 400)

  // Live conflict check while editing
  useEffect(() => {
    if (!dStarts || !dEnds || dDevs.length === 0) { setConflicts([]); return }
    const s = new Date(dStarts), e = new Date(dEnds)
    if (Number.isNaN(s.getTime()) || Number.isNaN(e.getTime()) || e <= s) { setConflicts([]); return }
    let alive = true
    post<ConflictCheck>('/maintenance-windows/check', { starts_at: s.toISOString(), ends_at: e.toISOString(), device_ids: dDevs })
      .then((r) => { if (alive) setConflicts(r.conflicts) }).catch(() => { if (alive) setConflicts([]) })
    return () => { alive = false }
  }, [dStarts, dEnds, dDevs])

  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    if (!starts || !ends) { setErrs({ starts_at: !starts ? 'Required' : '', ends_at: !ends ? 'Required' : '' }); setBusy(false); return }
    try {
      await post('/maintenance-windows', { title: title.trim(), description: description.trim() || undefined, starts_at: localInputToIso(starts), ends_at: localInputToIso(ends), device_ids: deviceIds, change_request_id: change?.id })
      toast.success('Maintenance window scheduled'); onSaved(); onClose()
    } catch (e) {
      if (e instanceof ApiError && e.code === 'schedule_conflict') {
        const c = (e.details as { conflicts?: Conflict[] } | undefined)?.conflicts ?? []
        setConflicts(c); setGeneral(c.length ? null : e.message)
      } else { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general) }
      setBusy(false)
    }
  }
  return (
    <Modal title="Schedule maintenance window" onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      {conflicts.length > 0 && <ConflictList conflicts={conflicts} />}
      <TextField label="Title" value={title} onChange={setTitle} error={errs.title} required />
      <TextArea label="Description" value={description} onChange={setDescription} rows={2} />
      <div className="form-grid">
        <TextField label="Starts" type="datetime-local" value={starts} onChange={setStarts} error={errs.starts_at} required hint="Your local time; stored as UTC" />
        <TextField label="Ends" type="datetime-local" value={ends} onChange={setEnds} error={errs.ends_at} required />
      </div>
      {change ? <p className="muted">Linked to change request “{change.title}”. Devices: {change.devices.map((d) => d.name).join(', ')}</p> : <DevicePicker value={deviceIds} onChange={setDeviceIds} error={errs.device_ids} />}
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} disabled={conflicts.length > 0} onClick={submit}>Schedule</Button></div>
    </Modal>
  )
}

export default function Maintenance() {
  const { can } = useAuth()
  const toast = useToast()
  const [view, setView] = useState<'agenda' | 'table'>('agenda')
  const [status, setStatus] = useState<MaintenanceStatus | ''>('')
  const list = usePagedList<Window>('/maintenance-windows', { status }, view === 'agenda' ? 50 : 15)
  const [creating, setCreating] = useState(false)
  const [action, setAction] = useState<{ w: Window; kind: 'start' | 'complete' | 'cancel' } | null>(null)
  const canManage = can('manage_maintenance')
  const days = useMemo(() => {
    const g: Record<string, Window[]> = {}
    for (const w of list.data?.items ?? []) {
      const k = new Date(w.starts_at).toLocaleDateString(undefined, { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' })
      ;(g[k] ??= []).push(w)
    }
    return Object.entries(g)
  }, [list.data])

  const actions = (w: Window) => canManage && (
    <div className="row gap-sm">
      {w.status === 'scheduled' && <Button size="sm" onClick={() => setAction({ w, kind: 'start' })}>Start</Button>}
      {w.status === 'in_progress' && <Button size="sm" variant="primary" onClick={() => setAction({ w, kind: 'complete' })}>Complete</Button>}
      {(w.status === 'scheduled' || w.status === 'in_progress') && <Button size="sm" variant="danger" onClick={() => setAction({ w, kind: 'cancel' })}>Cancel</Button>}
    </div>
  )

  return (
    <>
      <PageHeader title="Maintenance windows" subtitle="Scheduled work with device conflict detection" actions={canManage && <Button variant="primary" onClick={() => setCreating(true)}>Schedule window</Button>} />
      <Tabs value={view} onChange={setView} tabs={[{ id: 'agenda', label: 'Agenda' }, { id: 'table', label: 'Table' }]} />
      <FilterBar><SelectField label="Status" value={status} onChange={setStatus} options={MAINT_STATUSES} allowEmpty emptyLabel="All statuses" /></FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && (view === 'agenda' ? (
        days.length === 0 ? <div className="card"><div className="empty"><div className="empty-title">No maintenance windows</div></div></div> : (
          <div className="cal">
            {days.map(([day, ws]) => (
              <Card key={day} title={day}>
                <div className="stack">{ws.map((w) => (
                  <div key={w.id} className="cal-day row between wrap gap-sm">
                    <div><strong>{w.title}</strong><div className="muted">{fmtDate(w.starts_at)} → {fmtDate(w.ends_at)} {w.change_request_id && <Link to={`/changes/${w.change_request_id}`}>· change request</Link>}</div></div>
                    <div className="row gap-sm"><Badge value={w.status} />{actions(w)}</div>
                  </div>
                ))}</div>
              </Card>
            ))}
          </div>
        )
      ) : (
        <>
          <div className="card"><DataTable rows={list.data.items} rowKey={(w) => w.id} columns={[
            { key: 't', header: 'Title', render: (w) => w.title },
            { key: 's', header: 'Starts', render: (w) => fmtDate(w.starts_at) },
            { key: 'e', header: 'Ends', render: (w) => fmtDate(w.ends_at) },
            { key: 'st', header: 'Status', render: (w) => <Badge value={w.status} /> },
            { key: 'a', header: '', render: (w) => actions(w) },
          ]} /></div>
          <Pagination page={list.data} onPage={list.setPageNo} />
        </>
      ))}
      {creating && <WindowForm onClose={() => setCreating(false)} onSaved={list.reload} />}
      {action && <ConfirmDialog title={`${action.kind[0].toUpperCase()}${action.kind.slice(1)} “${action.w.title}”?`} danger={action.kind === 'cancel'} confirmLabel={action.kind[0].toUpperCase() + action.kind.slice(1)}
        message={action.kind === 'start' ? 'Active devices in this window are set to maintenance status.' : action.kind === 'complete' ? 'Devices are restored and their time slots released.' : 'The booking is released and devices are restored.'}
        onClose={() => setAction(null)} onConfirm={async () => { await post(`/maintenance-windows/${action.w.id}/${action.kind}`); toast.success('Window updated'); list.reload() }} />}
    </>
  )
}
