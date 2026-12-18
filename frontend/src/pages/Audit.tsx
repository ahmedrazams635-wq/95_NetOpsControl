import { useState } from 'react'
import { usePagedList } from '../api/hooks'
import type { AuditRow } from '../api/types'
import { Button, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextField } from '../components/ui'
import { fmtDate, localInputToIso } from '../lib'

const ENTITIES = ['auth', 'organization', 'user', 'site', 'device', 'link', 'config', 'change', 'deployment', 'maintenance', 'incident', 'alert', 'alert_rule', 'document']

export default function Audit() {
  const [entity, setEntity] = useState('')
  const [action, setAction] = useState('')
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const [sel, setSel] = useState<AuditRow | null>(null)
  const list = usePagedList<AuditRow>('/audit-logs', { entity_type: entity, action: action.trim(), from: from ? localInputToIso(from) : '', to: to ? localInputToIso(to) : '' }, 20)
  return (
    <>
      <PageHeader title="Audit log" subtitle="Append-only record of every change made in your organization" />
      <FilterBar>
        <SelectField label="Entity" value={entity} onChange={setEntity} options={ENTITIES} allowEmpty emptyLabel="All entities" />
        <TextField label="Action prefix" value={action} onChange={setAction} placeholder="e.g. change.approved" />
        <TextField label="From" type="datetime-local" value={from} onChange={setFrom} />
        <TextField label="To" type="datetime-local" value={to} onChange={setTo} />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(a) => a.id} onRowClick={setSel} empty={<div className="empty"><div className="empty-title">No audit records match</div></div>} columns={[
          { key: 't', header: 'When', render: (a) => fmtDate(a.created_at) },
          { key: 'a', header: 'Action', render: (a) => <span className="mono">{a.action}</span> },
          { key: 'u', header: 'Actor', render: (a) => a.actor_email ?? 'system' },
          { key: 'e', header: 'Entity', render: (a) => a.entity_type },
          { key: 'i', header: 'Entity ID', render: (a) => <span className="mono">{a.entity_id?.slice(0, 8) ?? '—'}</span> },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
      {sel && <Modal title={sel.action} onClose={() => setSel(null)} wide>
        <dl className="kv"><dt>When</dt><dd>{fmtDate(sel.created_at)}</dd><dt>Actor</dt><dd>{sel.actor_email ?? 'system'}</dd><dt>Entity</dt><dd>{sel.entity_type} <span className="mono">{sel.entity_id}</span></dd></dl>
        <pre className="code" style={{ marginTop: 12 }}>{JSON.stringify(sel.details, null, 2)}</pre>
        <div className="modal-actions"><Button onClick={() => setSel(null)}>Close</Button></div>
      </Modal>}
    </>
  )
}
