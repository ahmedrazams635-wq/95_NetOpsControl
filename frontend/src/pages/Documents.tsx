import { useState } from 'react'
import { del, patch, post } from '../api/client'
import { useDebounced, usePagedList } from '../api/hooks'
import { DOC_CATEGORIES, type Doc, type DocCategory } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, ConfirmDialog, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { fmtDate } from '../lib'

function DocForm({ doc, onClose, onSaved }: { doc?: Doc; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ title: doc?.title ?? '', category: (doc?.category ?? 'general') as DocCategory, content: doc?.content ?? '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try {
      if (doc) await patch(`/documents/${doc.id}`, { ...f, title: f.title.trim(), expected_version: doc.version }); else await post('/documents', { ...f, title: f.title.trim() })
      toast.success('Document saved'); onSaved(); onClose()
    } catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={doc ? 'Edit document' : 'New document'} onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <div className="form-grid">
        <TextField label="Title" value={f.title} onChange={(v) => setF({ ...f, title: v })} error={errs.title} required />
        <SelectField label="Category" value={f.category} onChange={(v) => setF({ ...f, category: (v || 'general') as DocCategory })} options={DOC_CATEGORIES} />
      </div>
      <TextArea label="Content" value={f.content} onChange={(v) => setF({ ...f, content: v })} error={errs.content} rows={12} required />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Save</Button></div>
    </Modal>
  )
}

export default function Documents() {
  const { can } = useAuth()
  const toast = useToast()
  const [q, setQ] = useState('')
  const [cat, setCat] = useState<DocCategory | ''>('')
  const dq = useDebounced(q)
  const list = usePagedList<Doc>('/documents', { q: dq, category: cat })
  const [view, setView] = useState<Doc | null>(null)
  const [edit, setEdit] = useState<Doc | 'new' | null>(null)
  const [remove, setRemove] = useState<Doc | null>(null)
  const canWrite = can('write_docs')
  return (
    <>
      <PageHeader title="Documentation" subtitle="Runbooks, topology notes, policies and vendor information" actions={canWrite && <Button variant="primary" onClick={() => setEdit('new')}>New document</Button>} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Title or content" />
        <SelectField label="Category" value={cat} onChange={setCat} options={DOC_CATEGORIES} allowEmpty emptyLabel="All" />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(d) => d.id} onRowClick={setView} empty={<div className="empty"><div className="empty-title">No documents</div></div>} columns={[
          { key: 't', header: 'Title', render: (d) => <strong>{d.title}</strong> },
          { key: 'c', header: 'Category', render: (d) => <Badge value={d.category} tone="neutral" /> },
          { key: 'v', header: 'Version', render: (d) => `v${d.version}` },
          { key: 'u', header: 'Updated', render: (d) => fmtDate(d.updated_at) },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {view && <Modal title={view.title} onClose={() => setView(null)} wide>
        <div className="row gap-sm" style={{ marginBottom: 10 }}><Badge value={view.category} tone="neutral" /><span className="muted">v{view.version} · updated {fmtDate(view.updated_at)}</span></div>
        <pre className="code" style={{ whiteSpace: 'pre-wrap' }}>{view.content}</pre>
        <div className="modal-actions">
          {canWrite && <><Button variant="danger" onClick={() => { setRemove(view); setView(null) }}>Delete</Button><Button onClick={() => { setEdit(view); setView(null) }}>Edit</Button></>}
          <Button onClick={() => setView(null)}>Close</Button>
        </div>
      </Modal>}
      {edit && <DocForm doc={edit === 'new' ? undefined : edit} onClose={() => setEdit(null)} onSaved={list.reload} />}
      {remove && <ConfirmDialog title={`Delete “${remove.title}”?`} danger confirmLabel="Delete" onClose={() => setRemove(null)} onConfirm={async () => { await del(`/documents/${remove.id}`); toast.success('Document deleted'); list.reload() }} />}
    </>
  )
}
