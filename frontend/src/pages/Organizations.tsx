import { useState } from 'react'
import { patch, post } from '../api/client'
import { usePagedList } from '../api/hooks'
import type { Org } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, ConfirmDialog, DataTable, ErrorBanner, Modal, PageHeader, Pagination, Spinner, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate } from '../lib'

function OrgForm({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ name: '', slug: '', admin_name: '', admin_email: '', admin_password: '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const set = (k: keyof typeof f) => (v: string) => setF((s) => ({ ...s, [k]: v }))
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try { await post('/organizations', { ...f, name: f.name.trim(), slug: f.slug.trim(), admin_email: f.admin_email.trim(), admin_name: f.admin_name.trim() }); toast.success('Organization created'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title="New organization" onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <div className="form-grid">
        <TextField label="Name" value={f.name} onChange={set('name')} error={errs.name} required />
        <TextField label="Slug" value={f.slug} onChange={set('slug')} error={errs.slug} required hint="lowercase letters, digits, dashes" />
        <TextField label="Admin name" value={f.admin_name} onChange={set('admin_name')} error={errs.admin_name} required />
        <TextField label="Admin email" type="email" value={f.admin_email} onChange={set('admin_email')} error={errs.admin_email} required />
        <TextField label="Admin password" type="password" value={f.admin_password} onChange={set('admin_password')} error={errs.admin_password} required autoComplete="new-password" hint="At least 10 characters with a letter and a digit" />
      </div>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Create</Button></div>
    </Modal>
  )
}

export default function Organizations() {
  const toast = useToast()
  const { bootstrapOrgs } = useOrgRefresh()
  const list = usePagedList<Org>('/organizations', {})
  const [creating, setCreating] = useState(false)
  const [toggle, setToggle] = useState<Org | null>(null)
  return (
    <>
      <PageHeader title="Organizations" subtitle="Tenants on this platform" actions={<Button variant="primary" onClick={() => setCreating(true)}>New organization</Button>} />
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(o) => o.id} columns={[
          { key: 'n', header: 'Name', render: (o) => <strong>{o.name}</strong> },
          { key: 's', header: 'Slug', render: (o) => <span className="mono">{o.slug}</span> },
          { key: 'a', header: 'Status', render: (o) => <Badge value={o.is_active ? 'active' : 'offline'} label={o.is_active ? 'Active' : 'Locked'} /> },
          { key: 'c', header: 'Created', render: (o) => fmtDate(o.created_at) },
          { key: 'x', header: '', render: (o) => <Button size="sm" variant={o.is_active ? 'danger' : 'secondary'} onClick={() => setToggle(o)}>{o.is_active ? 'Lock out' : 'Reactivate'}</Button> },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {creating && <OrgForm onClose={() => setCreating(false)} onSaved={() => { list.reload(); bootstrapOrgs() }} />}
      {toggle && <ConfirmDialog title={toggle.is_active ? `Lock out ${toggle.name}?` : `Reactivate ${toggle.name}?`} danger={toggle.is_active} confirmLabel={toggle.is_active ? 'Lock out' : 'Reactivate'}
        message={toggle.is_active ? 'All users of this organization are signed out and cannot sign in until it is reactivated.' : undefined}
        onClose={() => setToggle(null)} onConfirm={async () => { await patch(`/organizations/${toggle.id}`, { is_active: !toggle.is_active }); toast.success('Organization updated'); list.reload(); bootstrapOrgs() }} />}
    </>
  )
}

/** Refreshes the organization switcher after changes (reloads page data via auth refresh). */
function useOrgRefresh() {
  const auth = useAuth()
  return { bootstrapOrgs: () => auth.refreshOrgs() }
}
