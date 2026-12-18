import { useState } from 'react'
import { del, patch, post } from '../api/client'
import { useDebounced, usePagedList } from '../api/hooks'
import { SITE_TYPES, type Site, type SiteType } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, ConfirmDialog, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextField, formErrors, useToast } from '../components/ui'
import { csvOrNull, fmtDate } from '../lib'

function SiteForm({ site, onClose, onSaved }: { site?: Site; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ name: site?.name ?? '', code: site?.code ?? '', site_type: (site?.site_type ?? 'branch') as SiteType, address: site?.address ?? '', city: site?.city ?? '', country: site?.country ?? '', timezone: site?.timezone ?? '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const set = (k: keyof typeof f) => (v: string) => setF((s) => ({ ...s, [k]: v }))
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    const body = { name: f.name.trim(), code: f.code.trim().toUpperCase(), site_type: f.site_type, address: csvOrNull(f.address), city: csvOrNull(f.city), country: csvOrNull(f.country), timezone: csvOrNull(f.timezone) }
    try {
      if (site) await patch(`/sites/${site.id}`, body); else await post('/sites', body)
      toast.success(site ? 'Site updated' : 'Site created')
      onSaved(); onClose()
    } catch (e) {
      const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false)
    }
  }
  return (
    <Modal title={site ? `Edit site ${site.code}` : 'New site'} onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <div className="form-grid">
        <TextField label="Name" value={f.name} onChange={set('name')} error={errs.name} required />
        <TextField label="Code" value={f.code} onChange={set('code')} error={errs.code} hint="2–16 chars: A–Z, 0–9, dash" required />
        <SelectField label="Type" value={f.site_type} onChange={(v) => set('site_type')(v)} options={SITE_TYPES} error={errs.site_type} />
        <TextField label="Timezone" value={f.timezone} onChange={set('timezone')} error={errs.timezone} placeholder="Europe/London" />
        <TextField label="Address" value={f.address} onChange={set('address')} error={errs.address} />
        <TextField label="City" value={f.city} onChange={set('city')} error={errs.city} />
        <TextField label="Country" value={f.country} onChange={set('country')} error={errs.country} />
      </div>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>{site ? 'Save changes' : 'Create site'}</Button></div>
    </Modal>
  )
}

export default function Sites() {
  const { can } = useAuth()
  const toast = useToast()
  const [q, setQ] = useState('')
  const [type, setType] = useState<SiteType | ''>('')
  const dq = useDebounced(q)
  const list = usePagedList<Site>('/sites', { q: dq, site_type: type })
  const [edit, setEdit] = useState<Site | 'new' | null>(null)
  const [remove, setRemove] = useState<Site | null>(null)
  const canWrite = can('write_inventory')

  return (
    <>
      <PageHeader title="Sites" subtitle="Locations that host your network equipment" actions={canWrite && <Button variant="primary" onClick={() => setEdit('new')}>New site</Button>} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Name or code" />
        <SelectField label="Type" value={type} onChange={setType} options={SITE_TYPES} allowEmpty emptyLabel="All types" />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && (
        <>
          <div className="card"><DataTable rows={list.data.items} rowKey={(s) => s.id} empty={<div className="empty"><div className="empty-title">No sites found</div><div className="muted">Adjust the filters or create a site.</div></div>}
            columns={[
              { key: 'c', header: 'Code', render: (s) => <strong>{s.code}</strong> },
              { key: 'n', header: 'Name', render: (s) => s.name },
              { key: 't', header: 'Type', render: (s) => <Badge value={s.site_type} tone="neutral" /> },
              { key: 'l', header: 'Location', render: (s) => [s.city, s.country].filter(Boolean).join(', ') || '—' },
              { key: 'z', header: 'Timezone', render: (s) => s.timezone ?? '—' },
              { key: 'd', header: 'Devices', render: (s) => s.device_count },
              { key: 'cr', header: 'Created', render: (s) => fmtDate(s.created_at) },
              ...(canWrite ? [{ key: 'a', header: '', render: (s: Site) => <div className="row gap-sm"><Button size="sm" onClick={() => setEdit(s)}>Edit</Button><Button size="sm" variant="danger" onClick={() => setRemove(s)}>Delete</Button></div> }] : []),
            ]} /></div>
          <Pagination page={list.data} onPage={list.setPageNo} />
        </>
      )}
      {edit && <SiteForm site={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} onSaved={list.reload} />}
      {remove && <ConfirmDialog title={`Delete site ${remove.code}?`} message="This cannot be undone. A site that still has devices cannot be deleted." confirmLabel="Delete site" danger
        onClose={() => setRemove(null)} onConfirm={async () => { await del(`/sites/${remove.id}`); toast.success('Site deleted'); list.reload() }} />}
    </>
  )
}
