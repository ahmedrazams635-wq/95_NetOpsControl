import { useState } from 'react'
import { patch, post } from '../api/client'
import { useDebounced, usePagedList } from '../api/hooks'
import { ROLES, type Role, type User } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate, titleCase } from '../lib'

function UserForm({ user, onClose, onSaved }: { user?: User; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ email: user?.email ?? '', full_name: user?.full_name ?? '', role: (user?.role ?? 'network_engineer') as Role, password: '', is_active: user?.is_active ?? true })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try {
      if (user) await patch(`/users/${user.id}`, { full_name: f.full_name.trim(), role: user.role === 'platform_admin' ? undefined : f.role, is_active: f.is_active, password: f.password || undefined })
      else await post('/users', { email: f.email.trim(), full_name: f.full_name.trim(), role: f.role, password: f.password })
      toast.success(user ? 'User updated' : 'User created'); onSaved(); onClose()
    } catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={user ? `Edit ${user.full_name}` : 'New user'} onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Email" type="email" value={f.email} onChange={(v) => setF({ ...f, email: v })} error={errs.email} required disabled={!!user} />
      <TextField label="Full name" value={f.full_name} onChange={(v) => setF({ ...f, full_name: v })} error={errs.full_name} required />
      <SelectField label="Role" value={f.role} onChange={(v) => setF({ ...f, role: (v || 'network_engineer') as Role })} options={ROLES} error={errs.role} />
      <TextField label={user ? 'New password (optional)' : 'Password'} type="password" value={f.password} onChange={(v) => setF({ ...f, password: v })} error={errs.password} required={!user} autoComplete="new-password" hint="At least 10 characters with a letter and a digit" />
      {user && <label className="row gap-sm"><input type="checkbox" style={{ width: 'auto' }} checked={f.is_active} onChange={(e) => setF({ ...f, is_active: e.target.checked })} /> Account active</label>}
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>{user ? 'Save' : 'Create user'}</Button></div>
    </Modal>
  )
}

export default function Users() {
  const { me } = useAuth()
  const [q, setQ] = useState('')
  const [role, setRole] = useState<Role | ''>('')
  const dq = useDebounced(q)
  const list = usePagedList<User>('/users', { q: dq, role })
  const [edit, setEdit] = useState<User | 'new' | null>(null)
  return (
    <>
      <PageHeader title="Users" subtitle="Organization members and their roles" actions={<Button variant="primary" onClick={() => setEdit('new')}>New user</Button>} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Name or email" />
        <SelectField label="Role" value={role} onChange={setRole} options={ROLES} allowEmpty emptyLabel="All roles" />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(u) => u.id} empty={<div className="empty"><div className="empty-title">No users</div></div>} columns={[
          { key: 'n', header: 'Name', render: (u) => <strong>{u.full_name}{u.id === me?.user.id ? ' (you)' : ''}</strong> },
          { key: 'e', header: 'Email', render: (u) => u.email },
          { key: 'r', header: 'Role', render: (u) => titleCase(u.role) },
          { key: 's', header: 'Status', render: (u) => <Badge value={u.is_active ? 'active' : 'decommissioned'} label={u.is_active ? 'Active' : 'Disabled'} /> },
          { key: 'c', header: 'Created', render: (u) => fmtDate(u.created_at) },
          { key: 'x', header: '', render: (u) => <Button size="sm" onClick={() => setEdit(u)}>Edit</Button> },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {edit && <UserForm user={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} onSaved={list.reload} />}
    </>
  )
}
