import { useState } from 'react'
import { Link } from 'react-router-dom'
import { get } from '../api/client'
import { useFetch, usePagedList } from '../api/hooks'
import { EVENT_SEVERITIES, type Device, type EventRow, type EventSeverity, type Page } from '../api/types'
import { Badge, DataTable, ErrorBanner, FilterBar, PageHeader, Pagination, SelectField, Spinner, TextField } from '../components/ui'
import { fmtDate } from '../lib'

export default function Events() {
  const devices = useFetch<Page<Device>>(() => get('/devices', { per_page: 100 }), [])
  const [sev, setSev] = useState<EventSeverity | ''>('')
  const [type, setType] = useState('')
  const [dev, setDev] = useState('')
  const list = usePagedList<EventRow>('/events', { severity: sev, event_type: type.trim(), device_id: dev }, 20, 30000)
  return (
    <>
      <PageHeader title="Event history" subtitle="Device events and system notifications" />
      <FilterBar>
        <SelectField label="Severity" value={sev} onChange={setSev} options={EVENT_SEVERITIES} allowEmpty emptyLabel="All" />
        <SelectField label="Device" value={dev} onChange={setDev} options={(devices.data?.items ?? []).map((d) => ({ value: d.id, label: d.name }))} allowEmpty emptyLabel="All devices" />
        <TextField label="Event type" value={type} onChange={setType} placeholder="e.g. alert_escalated" />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && <>
        <div className="card"><DataTable rows={list.data.items} rowKey={(e) => e.id} empty={<div className="empty"><div className="empty-title">No events match</div></div>} columns={[
          { key: 's', header: 'Severity', render: (e) => <Badge value={e.severity} /> },
          { key: 'd', header: 'Device', render: (e) => (e.device_id ? <Link to={`/devices/${e.device_id}`}>{e.device_name}</Link> : '—') },
          { key: 't', header: 'Type', render: (e) => <span className="mono">{e.event_type}</span> },
          { key: 'm', header: 'Message', render: (e) => e.message },
          { key: 'c', header: 'When', render: (e) => fmtDate(e.created_at) },
        ]} /></div>
        <Pagination page={list.data} onPage={list.setPageNo} />
      </>}
    </>
  )
}
