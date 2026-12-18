import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { get, patch, post } from '../api/client'
import { useFetch } from '../api/hooks'
import { SEVERITIES, type Incident, type IncidentSeverity, type IncidentStatus } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, Card, ErrorBanner, Modal, PageHeader, SelectField, Spinner, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate, titleCase } from '../lib'
import { useAssignees } from './Incidents'

const NEXT: Record<IncidentStatus, IncidentStatus[]> = {
  open: ['acknowledged', 'investigating'],
  acknowledged: ['investigating', 'mitigated', 'resolved'],
  investigating: ['mitigated', 'resolved'],
  mitigated: ['investigating', 'resolved'],
  resolved: ['investigating', 'closed'],
  closed: [],
}

export default function IncidentDetail() {
  const { id = '' } = useParams()
  const { can, me } = useAuth()
  const toast = useToast()
  const inc = useFetch<Incident>(() => get(`/incidents/${id}`), [id])
  const users = useAssignees()
  const [comment, setComment] = useState('')
  const [commenting, setCommenting] = useState(false)
  const [transition, setTransition] = useState<IncidentStatus | null>(null)
  const [assign, setAssign] = useState(false)
  if (inc.loading && !inc.data) return <Spinner />
  if (inc.error && !inc.data) return <ErrorBanner error={inc.error} onRetry={inc.reload} />
  const i = inc.data!
  const writer = can('manage_incidents') || can('ack_alert')
  const manager = can('assign_incident')
  const mayAct = writer && (manager || !i.assignee_id || i.assignee_id === me?.user.id)
  const next = NEXT[i.status].filter((s) => s !== 'closed' || manager)

  const addComment = async () => {
    if (!comment.trim()) return
    setCommenting(true)
    try { await post(`/incidents/${i.id}/updates`, { message: comment.trim() }); setComment(''); inc.reload() } catch (e) { toast.error(e instanceof Error ? e.message : 'Failed') } finally { setCommenting(false) }
  }
  return (
    <>
      <PageHeader title={i.title} subtitle={`Opened ${fmtDate(i.opened_at)}`} actions={<><Badge value={i.severity} /><Badge value={i.status} /><Link className="btn btn-secondary btn-md" to="/incidents">All incidents</Link></>} />
      {inc.error && <ErrorBanner error={inc.error} onRetry={inc.reload} />}
      {writer && !mayAct && <div className="banner banner-info">This incident is assigned to someone else. Only managers or the assignee can change it.</div>}
      <div className="row gap-sm wrap" style={{ marginBottom: 16 }}>
        {mayAct && i.status !== 'closed' && next.map((s) => <Button key={s} variant={s === 'resolved' || s === 'closed' ? 'primary' : 'secondary'} onClick={() => setTransition(s)}>{{ acknowledged: 'Acknowledge', investigating: i.status === 'resolved' || i.status === 'mitigated' ? 'Reopen / investigate' : 'Start investigating', mitigated: 'Mark mitigated', resolved: 'Resolve', closed: 'Close incident', open: 'Reopen' }[s]}</Button>)}
        {manager && i.status !== 'closed' && <Button onClick={() => setAssign(true)}>{i.assignee_id ? 'Reassign' : 'Assign'}</Button>}
      </div>
      <div className="grid grid-2">
        <Card title="Details">
          <dl className="kv">
            <dt>Description</dt><dd>{i.description || '—'}</dd>
            <dt>Assignee</dt><dd>{i.assignee_name ?? 'Unassigned'}</dd>
            <dt>Device</dt><dd>{i.device_id ? <Link to={`/devices/${i.device_id}`}>Open device</Link> : '—'}</dd>
            <dt>Resolved</dt><dd>{fmtDate(i.resolved_at)}</dd>
            <dt>Closed</dt><dd>{fmtDate(i.closed_at)}</dd>
            <dt>Resolution</dt><dd>{i.resolution_summary ?? '—'}</dd>
          </dl>
        </Card>
        <Card title="Timeline">
          <ul className="timeline">
            {i.timeline.map((t) => (
              <li key={t.id}><div><strong>{t.author_name ?? 'System'}</strong> <span className="muted">· {titleCase(t.kind)} · {fmtDate(t.created_at)}</span></div><div>{t.message}</div></li>
            ))}
          </ul>
          {writer && i.status !== 'closed' && (
            <div>
              <TextArea label="Add update" value={comment} onChange={setComment} rows={2} />
              <Button variant="primary" busy={commenting} onClick={addComment} disabled={!comment.trim() || !mayAct}>Post update</Button>
            </div>
          )}
        </Card>
      </div>
      {transition && <TransitionForm incident={i} to={transition} onClose={() => setTransition(null)} onSaved={inc.reload} />}
      {assign && <AssignForm incident={i} users={(users.data?.items ?? []).filter((u) => u.role !== 'auditor')} onClose={() => setAssign(false)} onSaved={inc.reload} />}
    </>
  )
}

function TransitionForm({ incident, to, onClose, onSaved }: { incident: Incident; to: IncidentStatus; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [note, setNote] = useState('')
  const [summary, setSummary] = useState('')
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    if (to === 'resolved' && !summary.trim()) { setErrs({ resolution_summary: 'A resolution summary is required' }); setBusy(false); return }
    try { await post(`/incidents/${incident.id}/status`, { status: to, note: note.trim() || undefined, resolution_summary: to === 'resolved' ? summary.trim() : undefined }); toast.success(`Incident ${to}`); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false); if (r.general && /invalid_state|transition/i.test(r.general)) onSaved() }
  }
  return (
    <Modal title={`Move to “${titleCase(to)}”`} onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      {to === 'resolved' && <TextArea label="Resolution summary" value={summary} onChange={setSummary} rows={3} required error={errs.resolution_summary} />}
      <TextField label="Note (optional)" value={note} onChange={setNote} error={errs.note} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Confirm</Button></div>
    </Modal>
  )
}

function AssignForm({ incident, users, onClose, onSaved }: { incident: Incident; users: { id: string; full_name: string; role: string }[]; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [assignee, setAssignee] = useState(incident.assignee_id ?? '')
  const [sev, setSev] = useState<IncidentSeverity>(incident.severity)
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setGeneral(null)
    try { await patch(`/incidents/${incident.id}`, { assignee_id: assignee || undefined, severity: sev, expected_version: incident.version }); toast.success('Incident updated'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setGeneral(r.general ?? Object.values(r.fields)[0] ?? 'Failed'); setBusy(false); if (e instanceof Error && /version/i.test(e.message)) onSaved() }
  }
  return (
    <Modal title="Assign incident" onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <SelectField label="Assignee" value={assignee} onChange={setAssignee} allowEmpty emptyLabel="Select a user…" options={users.map((u) => ({ value: u.id, label: `${u.full_name} (${titleCase(u.role)})` }))} />
      <SelectField label="Severity" value={sev} onChange={(v) => setSev((v || incident.severity) as IncidentSeverity)} options={SEVERITIES} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Save</Button></div>
    </Modal>
  )
}

