import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { get, patch, post } from '../api/client'
import { useFetch, usePagedList } from '../api/hooks'
import type { Change, Deployment, Page, Window } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, Card, ConfirmDialog, DataTable, Empty, ErrorBanner, Modal, PageHeader, SelectField, Spinner, TextArea, formErrors, useToast } from '../components/ui'
import { fmtDate } from '../lib'
import { ChangeForm } from './Changes'
import { WindowForm } from './Maintenance'

export default function ChangeDetail() {
  const { id = '' } = useParams()
  const { me, can } = useAuth()
  const toast = useToast()
  const ch = useFetch<Change>(() => get(`/change-requests/${id}`), [id])
  const deps = usePagedList<Deployment>('/deployments', { change_request_id: id }, 10)
  const wins = useFetch<Page<Window>>(() => get('/maintenance-windows', { per_page: 100 }), [id])
  const [modal, setModal] = useState<null | 'edit' | 'reject' | 'approve' | 'cancel' | 'deploy' | 'schedule' | 'submit'>(null)
  const [finish, setFinish] = useState<Deployment | null>(null)
  if (ch.loading && !ch.data) return <Spinner />
  if (ch.error) return <ErrorBanner error={ch.error} onRetry={ch.reload} />
  const c = ch.data!
  const isAdmin = me?.user.role === 'org_admin' || me?.user.role === 'platform_admin'
  const isRequester = c.requester_id === me?.user.id
  const canEdit = c.status === 'draft' && (isRequester || isAdmin) && can('create_change')
  const canSubmit = c.status === 'draft' && (isRequester || isAdmin)
  const canDecide = c.status === 'pending_approval' && can('approve_change')
  const selfBlocked = canDecide && isRequester
  const canCancel = ['draft', 'pending_approval', 'approved'].includes(c.status) && (isRequester || can('approve_change'))
  const canDeploy = c.status === 'approved' && can('run_deployment')
  const canSchedule = c.status === 'approved' && can('manage_maintenance')
  const linked = (wins.data?.items ?? []).filter((w) => w.change_request_id === c.id)
  const scheduled = linked.filter((w) => w.status === 'scheduled')
  const refresh = () => { ch.reload(); deps.reload(); wins.reload() }

  return (
    <>
      <PageHeader title={c.title} subtitle={`Requested by ${c.requester_name ?? 'unknown'} on ${fmtDate(c.created_at)}`} actions={<>
        <Badge value={c.status} /><Badge value={c.risk_level} label={`${c.risk_level} risk`} /><Badge value={c.change_type} />
        <Link className="btn btn-secondary btn-md" to="/changes">All changes</Link>
      </>} />
      <div className="row gap-sm wrap" style={{ marginBottom: 16 }}>
        {canEdit && <Button onClick={() => setModal('edit')}>Edit</Button>}
        {canSubmit && <Button variant="primary" onClick={() => setModal('submit')}>Submit for approval</Button>}
        {canDecide && <Button variant="primary" disabled={selfBlocked} title={selfBlocked ? 'You cannot approve your own request' : undefined} onClick={() => setModal('approve')}>Approve</Button>}
        {canDecide && <Button variant="danger" disabled={selfBlocked} title={selfBlocked ? 'You cannot reject your own request' : undefined} onClick={() => setModal('reject')}>Reject</Button>}
        {canSchedule && <Button onClick={() => setModal('schedule')}>Schedule maintenance window</Button>}
        {canDeploy && <Button variant="primary" onClick={() => setModal('deploy')}>Start deployment</Button>}
        {canCancel && <Button onClick={() => setModal('cancel')}>Cancel request</Button>}
      </div>
      {selfBlocked && <div className="banner banner-info">Four-eyes rule: another approver must decide on a request you submitted.</div>}
      <div className="grid grid-2">
        <Card title="Details">
          <dl className="kv">
            <dt>Description</dt><dd>{c.description || '—'}</dd>
            <dt>Rollback plan</dt><dd>{c.rollback_plan || '—'}</dd>
            <dt>Devices</dt><dd>{c.devices.length === 0 ? '—' : c.devices.map((d) => <div key={d.id}><Link to={`/devices/${d.id}`}>{d.name}</Link></div>)}</dd>
            <dt>Decision</dt><dd>{c.decided_at ? <>{fmtDate(c.decided_at)}{c.decision_comment ? ` — “${c.decision_comment}”` : ''}</> : 'Pending'}</dd>
          </dl>
        </Card>
        <Card title="Maintenance windows">
          {wins.error ? <ErrorBanner error={wins.error} /> : <DataTable rows={linked} rowKey={(w) => w.id} empty={<div className="muted">No window linked to this change.</div>} columns={[
            { key: 't', header: 'Window', render: (w) => w.title },
            { key: 's', header: 'Starts', render: (w) => fmtDate(w.starts_at) },
            { key: 'st', header: 'Status', render: (w) => <Badge value={w.status} /> },
          ]} />}
        </Card>
      </div>
      <div style={{ marginTop: 16 }}>
        <Card title="Deployments">
          {deps.error ? <ErrorBanner error={deps.error} onRetry={deps.reload} /> : deps.data && <DataTable rows={deps.data.items} rowKey={(d) => d.id} empty={<Empty title="No deployments yet" />} columns={[
            { key: 's', header: 'Status', render: (d) => <Badge value={d.status} /> },
            { key: 'st', header: 'Started', render: (d) => fmtDate(d.started_at) },
            { key: 'f', header: 'Finished', render: (d) => fmtDate(d.finished_at) },
            { key: 'n', header: 'Notes', render: (d) => d.notes ?? '—' },
            { key: 'a', header: '', render: (d) => d.status === 'running' && can('run_deployment') ? <Button size="sm" onClick={() => setFinish(d)}>Finish…</Button> : null },
          ]} />}
        </Card>
      </div>

      {modal === 'edit' && <ChangeForm change={c} onClose={() => setModal(null)} onSaved={refresh} />}
      {modal === 'submit' && <ConfirmDialog title="Submit for approval?" confirmLabel="Submit" message="The request moves to pending approval and can no longer be edited." onClose={() => setModal(null)} onConfirm={async () => { await post(`/change-requests/${c.id}/submit`); toast.success('Submitted for approval'); refresh() }} />}
      {modal === 'approve' && <ConfirmDialog title="Approve change request" confirmLabel="Approve" input={{ label: 'Comment (optional)', multiline: true }} onClose={() => setModal(null)} onConfirm={async (t) => { await post(`/change-requests/${c.id}/approve`, { comment: t || undefined }); toast.success('Change approved'); refresh() }} />}
      {modal === 'reject' && <ConfirmDialog title="Reject change request" danger confirmLabel="Reject" input={{ label: 'Reason for rejection', required: true, multiline: true }} onClose={() => setModal(null)} onConfirm={async (t) => { await post(`/change-requests/${c.id}/reject`, { comment: t }); toast.success('Change rejected'); refresh() }} />}
      {modal === 'cancel' && <ConfirmDialog title="Cancel change request?" danger confirmLabel="Cancel request" message="Scheduled maintenance windows for this change are released." onClose={() => setModal(null)} onConfirm={async () => { await post(`/change-requests/${c.id}/cancel`); toast.success('Change cancelled'); refresh() }} />}
      {modal === 'schedule' && <WindowForm change={c} onClose={() => setModal(null)} onSaved={refresh} />}
      {modal === 'deploy' && <DeployForm change={c} windows={scheduled} onClose={() => setModal(null)} onSaved={refresh} />}
      {finish && <FinishDeployment deployment={finish} onClose={() => setFinish(null)} onSaved={refresh} />}
    </>
  )
}

function DeployForm({ change, windows, onClose, onSaved }: { change: Change; windows: Window[]; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [windowId, setWindowId] = useState('')
  const [notes, setNotes] = useState('')
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setGeneral(null)
    try { await post(`/change-requests/${change.id}/deployments`, { window_id: windowId || undefined, notes: notes.trim() || undefined }); toast.success('Deployment started'); onSaved(); onClose() }
    catch (e) { setGeneral(formErrors(e).general ?? 'Validation failed'); setBusy(false) }
  }
  return (
    <Modal title="Start deployment" onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <SelectField label="Maintenance window" value={windowId} onChange={setWindowId} allowEmpty emptyLabel={change.change_type === 'emergency' ? 'None (emergency)' : 'Select a window…'} options={windows.map((w) => ({ value: w.id, label: `${w.title} — ${fmtDate(w.starts_at)}` }))} hint={change.change_type === 'emergency' ? undefined : 'Non-emergency changes require a scheduled window linked to this change.'} />
      <TextArea label="Notes" value={notes} onChange={setNotes} rows={3} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Start</Button></div>
    </Modal>
  )
}

function FinishDeployment({ deployment, onClose, onSaved }: { deployment: Deployment; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [status, setStatus] = useState<'succeeded' | 'failed' | 'rolled_back'>('succeeded')
  const [notes, setNotes] = useState('')
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setGeneral(null)
    try { await patch(`/deployments/${deployment.id}`, { status, notes: notes.trim() || undefined }); toast.success('Deployment finished'); onSaved(); onClose() }
    catch (e) { setGeneral(formErrors(e).general ?? 'Validation failed'); setBusy(false) }
  }
  return (
    <Modal title="Finish deployment" onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <SelectField label="Outcome" value={status} onChange={(v) => setStatus((v || 'succeeded') as typeof status)} options={['succeeded', 'failed', 'rolled_back'] as const} />
      <TextArea label="Notes" value={notes} onChange={setNotes} rows={3} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Finish</Button></div>
    </Modal>
  )
}
