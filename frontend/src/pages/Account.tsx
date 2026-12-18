import { useState } from 'react'
import { post } from '../api/client'
import { useAuth } from '../auth/AuthContext'
import { Button, Card, PageHeader, TextField, formErrors, useToast } from '../components/ui'
import { titleCase } from '../lib'

export default function Account() {
  const { me } = useAuth()
  const toast = useToast()
  const [cur, setCur] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setErrs({}); setGeneral(null)
    if (next !== confirm) { setErrs({ confirm: 'Passwords do not match' }); return }
    setBusy(true)
    try { await post('/auth/change-password', { current_password: cur, new_password: next }); toast.success('Password changed'); setCur(''); setNext(''); setConfirm('') }
    catch (e) { const r = formErrors(e); setErrs({ current: /wrong|current/i.test(r.general ?? '') ? r.general! : '', ...r.fields }); setGeneral(r.general) }
    finally { setBusy(false) }
  }
  return (
    <>
      <PageHeader title="My account" />
      <div className="grid grid-2">
        <Card title="Profile">
          <dl className="kv"><dt>Name</dt><dd>{me?.user.full_name}</dd><dt>Email</dt><dd>{me?.user.email}</dd><dt>Role</dt><dd>{titleCase(me?.user.role)}</dd><dt>Permissions</dt><dd className="row gap-sm wrap">{me?.permissions.map((p) => <span key={p} className="badge badge-neutral">{p}</span>)}</dd></dl>
        </Card>
        <Card title="Change password">
          {general && <div className="banner banner-error" role="alert">{general}</div>}
          <TextField label="Current password" type="password" value={cur} onChange={setCur} error={errs.current_password ?? errs.current} autoComplete="current-password" />
          <TextField label="New password" type="password" value={next} onChange={setNext} error={errs.new_password} autoComplete="new-password" hint="At least 10 characters with a letter and a digit" />
          <TextField label="Confirm new password" type="password" value={confirm} onChange={setConfirm} error={errs.confirm} autoComplete="new-password" />
          <Button variant="primary" busy={busy} onClick={submit} disabled={!cur || !next}>Change password</Button>
        </Card>
      </div>
    </>
  )
}
