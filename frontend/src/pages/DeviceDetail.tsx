import { useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { del, get, patch, post, put } from '../api/client'
import { useFetch, usePagedList } from '../api/hooks'
import { EVENT_SEVERITIES, LINK_STATUSES, LINK_TYPES, type Alert, type ConfigDiff, type ConfigFull, type ConfigMeta, type CredentialMeta, type Device, type DeviceHealth, type EventRow, type EventSeverity, type IncidentRow, type Link as NetLink, type LinkStatus, type LinkType, type MetricPoint, type Neighbor, type Page } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, Card, ConfirmDialog, DataTable, Empty, ErrorBanner, Modal, PageHeader, Pagination, SelectField, Spinner, Stat, Tabs, TextArea, TextField, formErrors, useToast } from '../components/ui'
import { errMsg, fmtDate, relTime } from '../lib'
import { DeviceForm } from './Devices'

type Tab = 'overview' | 'configs' | 'health' | 'connections' | 'activity'

export default function DeviceDetail() {
  const { id = '' } = useParams()
  const [tab, setTab] = useState<Tab>('overview')
  const dev = useFetch<Device>(() => get(`/devices/${id}`), [id])
  if (dev.loading && !dev.data) return <Spinner />
  if (dev.error) return <ErrorBanner error={dev.error} onRetry={dev.reload} />
  const d = dev.data!
  return (
    <>
      <PageHeader title={d.name} subtitle={`${d.site_name} · ${d.device_type.replace('_', ' ')}`} actions={<><Badge value={d.status} /><Badge value={d.criticality} /><Link className="btn btn-secondary btn-md" to="/devices">All devices</Link></>} />
      <Tabs<Tab> value={tab} onChange={setTab} tabs={[{ id: 'overview', label: 'Overview' }, { id: 'configs', label: 'Configurations' }, { id: 'health', label: 'Health & metrics' }, { id: 'connections', label: 'Connections' }, { id: 'activity', label: 'Incidents & alerts' }]} />
      {tab === 'overview' && <Overview device={d} reload={dev.reload} />}
      {tab === 'configs' && <Configs device={d} />}
      {tab === 'health' && <HealthTab device={d} />}
      {tab === 'connections' && <Connections device={d} />}
      {tab === 'activity' && <Activity device={d} />}
    </>
  )
}

function Overview({ device: d, reload }: { device: Device; reload: () => void }) {
  const { can } = useAuth()
  const nav = useNavigate()
  const toast = useToast()
  const [edit, setEdit] = useState(false)
  const [remove, setRemove] = useState(false)
  const [cred, setCred] = useState(false)
  const canWrite = can('write_inventory')
  const meta = useFetch<CredentialMeta | null>(() => (can('view_secrets') && d.has_credentials ? get<CredentialMeta>(`/devices/${d.id}/credentials`) : Promise.resolve(null)), [d.id, d.has_credentials])
  return (
    <div className="grid grid-2">
      <Card title="Details" actions={canWrite && <><Button size="sm" onClick={() => setEdit(true)}>Edit</Button><Button size="sm" variant="danger" onClick={() => setRemove(true)}>Delete</Button></>}>
        <dl className="kv">
          <dt>Hostname</dt><dd>{d.hostname ?? '—'}</dd>
          <dt>Management IP</dt><dd className="mono">{d.mgmt_ip ?? '—'}</dd>
          <dt>Vendor / model</dt><dd>{[d.vendor, d.model].filter(Boolean).join(' ') || '—'}</dd>
          <dt>Serial number</dt><dd>{d.serial_number ?? '—'}</dd>
          <dt>OS version</dt><dd>{d.os_version ?? '—'}</dd>
          <dt>Site</dt><dd>{d.site_name}</dd>
          <dt>Created</dt><dd>{fmtDate(d.created_at)}</dd>
          <dt>Updated</dt><dd>{fmtDate(d.updated_at)}</dd>
        </dl>
      </Card>
      <Card title="Management credentials" actions={canWrite && <Button size="sm" onClick={() => setCred(true)}>{d.has_credentials ? 'Replace secret' : 'Set credentials'}</Button>}>
        {!d.has_credentials ? <div className="muted">No credentials stored.</div> : meta.data ? (
          <dl className="kv"><dt>Username</dt><dd>{meta.data.username}</dd><dt>Secret</dt><dd>•••••••• (write-only, never shown)</dd><dt>Updated</dt><dd>{fmtDate(meta.data.updated_at)}</dd></dl>
        ) : <div className="muted">Credentials are stored (encrypted). Details are visible to network engineers and administrators only.</div>}
      </Card>
      {edit && <DeviceForm device={d} onClose={() => setEdit(false)} onSaved={reload} />}
      {cred && <CredentialForm device={d} onClose={() => setCred(false)} onSaved={() => { reload(); meta.reload() }} />}
      {remove && <ConfirmDialog title={`Delete ${d.name}?`} danger confirmLabel="Delete device" message="Only decommissioned devices can be deleted. Links, configuration history and metrics of the device are removed too."
        onClose={() => setRemove(false)} onConfirm={async () => { await del(`/devices/${d.id}`); toast.success('Device deleted'); nav('/devices') }} />}
    </div>
  )
}

function CredentialForm({ device, onClose, onSaved }: { device: Device; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [username, setUsername] = useState('')
  const [secret, setSecret] = useState('')
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try { await put(`/devices/${device.id}/credentials`, { username: username.trim(), secret }); toast.success('Credentials saved'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={`Credentials for ${device.name}`} onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Username" value={username} onChange={setUsername} error={errs.username} required autoComplete="off" />
      <TextField label="Secret" type="password" value={secret} onChange={setSecret} error={errs.secret} required autoComplete="new-password" hint="Stored encrypted. It can never be read back." />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Save</Button></div>
    </Modal>
  )
}

/* ------------------------- Configurations ------------------------- */
function Configs({ device }: { device: Device }) {
  const { can } = useAuth()
  const toast = useToast()
  const list = usePagedList<ConfigMeta>(`/devices/${device.id}/configs`, {}, 10)
  const [view, setView] = useState<number | null>(null)
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const [diffReq, setDiffReq] = useState<{ from?: number; to?: number } | null>(null)
  const [creating, setCreating] = useState(false)
  const [restore, setRestore] = useState<ConfigMeta | null>(null)
  const canWrite = can('write_config')
  const versions = (list.data?.items ?? []).map((c) => ({ value: String(c.version), label: `v${c.version}` }))
  return (
    <div className="stack">
      <Card title="Version history" actions={canWrite && <Button size="sm" variant="primary" onClick={() => setCreating(true)}>New version</Button>}>
        {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
        {list.loading && !list.data ? <Spinner /> : list.data && (
          <>
            <div className="filters">
              <SelectField label="Compare from" value={from} onChange={setFrom} options={versions} allowEmpty emptyLabel="Select version" />
              <SelectField label="Compare to" value={to} onChange={setTo} options={versions} allowEmpty emptyLabel="Latest" />
              <Button disabled={!from} onClick={() => setDiffReq({ from: Number(from), to: to ? Number(to) : undefined })}>Compare versions</Button>
              {list.data.total > 1 && <Button onClick={() => setDiffReq({})}>Diff latest vs previous</Button>}
            </div>
            <DataTable rows={list.data.items} rowKey={(c) => c.id} empty={<Empty title="No configuration versions yet" hint={canWrite ? 'Create the first version to start tracking changes.' : undefined} />}
              columns={[
                { key: 'v', header: 'Version', render: (c) => <strong>v{c.version}</strong> },
                { key: 'c', header: 'Comment', render: (c) => c.comment ?? '—' },
                { key: 'a', header: 'Author', render: (c) => c.author_name ?? '—' },
                { key: 'l', header: 'Lines', render: (c) => c.line_count },
                { key: 'ck', header: 'Checksum', render: (c) => <span className="mono">{c.checksum.slice(0, 10)}</span> },
                { key: 'd', header: 'Created', render: (c) => fmtDate(c.created_at) },
                { key: 'x', header: '', render: (c) => <div className="row gap-sm"><Button size="sm" onClick={() => setView(c.version)}>View</Button>{canWrite && c.version !== list.data!.items[0].version && <Button size="sm" onClick={() => setRestore(c)}>Restore</Button>}</div> },
              ]} />
            <Pagination page={list.data} onPage={list.setPageNo} />
          </>
        )}
      </Card>
      {view !== null && <ConfigViewer deviceId={device.id} version={view} onClose={() => setView(null)} />}
      {diffReq && <DiffViewer deviceId={device.id} from={diffReq.from} to={diffReq.to} onClose={() => setDiffReq(null)} />}
      {creating && <NewConfig deviceId={device.id} onClose={() => setCreating(false)} onSaved={list.reload} />}
      {restore && <ConfirmDialog title={`Restore v${restore.version}?`} confirmLabel="Restore" message="A new version is appended with the content of this version. History is never rewritten."
        onClose={() => setRestore(null)} onConfirm={async () => { await post(`/devices/${device.id}/configs/${restore.version}/restore`); toast.success(`Restored v${restore.version} as a new version`); list.reload() }} />}
    </div>
  )
}

function ConfigViewer({ deviceId, version, onClose }: { deviceId: string; version: number; onClose: () => void }) {
  const c = useFetch<ConfigFull>(() => get(`/devices/${deviceId}/configs/${version}`), [deviceId, version])
  return (
    <Modal title={`Configuration v${version}`} onClose={onClose} wide>
      {c.loading ? <Spinner /> : c.error ? <ErrorBanner error={c.error} onRetry={c.reload} /> : <pre className="code">{c.data!.content}</pre>}
      <div className="modal-actions"><Button onClick={onClose}>Close</Button></div>
    </Modal>
  )
}

function DiffViewer({ deviceId, from, to, onClose }: { deviceId: string; from?: number; to?: number; onClose: () => void }) {
  const d = useFetch<ConfigDiff>(() => get(`/devices/${deviceId}/configs/diff`, { from, to }), [deviceId, from, to])
  return (
    <Modal title="Configuration comparison" onClose={onClose} wide>
      {d.loading ? <Spinner /> : d.error ? <ErrorBanner error={d.error} /> : (
        <>
          <div className="row gap-sm wrap" style={{ marginBottom: 10 }}>
            <strong>v{d.data!.from_version} → v{d.data!.to_version}</strong>
            <Badge value="added" tone="good" label={`+${d.data!.stats.added}`} /><Badge value="removed" tone="bad" label={`−${d.data!.stats.removed}`} /><span className="muted">{d.data!.stats.unchanged} unchanged</span>
            {d.data!.redacted && <Badge value="masked" tone="warn" label="Secrets masked" />}
          </div>
          {d.data!.identical ? <Empty title="The versions are identical" /> : (
            <div className="diff" aria-label="diff">
              {d.data!.changes.map((c, i) => (
                <div key={i} className={c.type}><span className="n">{c.old_line ?? ''}</span><span className="n">{c.new_line ?? ''}</span><span>{c.type === 'added' ? '+ ' : '- '}{c.text}</span></div>
              ))}
            </div>
          )}
        </>
      )}
      <div className="modal-actions"><Button onClick={onClose}>Close</Button></div>
    </Modal>
  )
}

function NewConfig({ deviceId, onClose, onSaved }: { deviceId: string; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const latest = useFetch<ConfigFull | null>(() => get<ConfigFull>(`/devices/${deviceId}/configs/latest`).catch(() => null), [deviceId])
  const [content, setContent] = useState<string | null>(null)
  const [comment, setComment] = useState('')
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const text = content ?? latest.data?.content ?? ''
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try { await post(`/devices/${deviceId}/configs`, { content: text, comment: comment.trim() || undefined }); toast.success('Configuration version created'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title="New configuration version" onClose={onClose} wide>
      {latest.loading ? <Spinner /> : <>
        {general && <div className="banner banner-error" role="alert">{general}</div>}
        <TextArea label="Configuration" value={text} onChange={setContent} rows={14} mono required error={errs.content} hint="Starts from the latest version. Identical content is rejected." />
        <TextField label="Comment" value={comment} onChange={setComment} error={errs.comment} />
        <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Save version</Button></div>
      </>}
    </Modal>
  )
}

/* ------------------------- Health ------------------------- */
function Sparkline({ points }: { points: MetricPoint[] }) {
  const pts = [...points].reverse()
  if (pts.length < 2) return <div className="muted">Not enough data points.</div>
  const vals = pts.map((p) => p.value)
  const min = Math.min(...vals), max = Math.max(...vals), span = max - min || 1
  const W = 600, H = 120
  const path = pts.map((p, i) => `${i === 0 ? 'M' : 'L'}${(i / (pts.length - 1)) * W},${H - 8 - ((p.value - min) / span) * (H - 16)}`).join(' ')
  return (
    <div>
      <svg viewBox={`0 0 ${W} ${H}`} width="100%" height="140" role="img" aria-label="metric history chart" preserveAspectRatio="none"><path d={path} fill="none" stroke="#0f766e" strokeWidth="2" vectorEffect="non-scaling-stroke" /></svg>
      <div className="row between muted"><span>min {min.toFixed(1)}</span><span>{pts.length} samples</span><span>max {max.toFixed(1)}</span></div>
    </div>
  )
}

function HealthTab({ device }: { device: Device }) {
  const { can } = useAuth()
  const toast = useToast()
  const health = useFetch<DeviceHealth>(() => get(`/devices/${device.id}/health`), [device.id], 20000)
  const [metric, setMetric] = useState('')
  const sel = metric || health.data?.latest_metrics[0]?.metric_name || ''
  const series = useFetch<{ points: MetricPoint[] }>(() => (sel ? get(`/devices/${device.id}/metrics`, { metric: sel, limit: 200 }) : Promise.resolve({ points: [] })), [device.id, sel], 20000)
  const events = usePagedList<EventRow>('/events', { device_id: device.id }, 8)
  const [ingest, setIngest] = useState(false)
  const [addEvent, setAddEvent] = useState(false)
  const canIngest = can('ingest_telemetry')
  if (health.loading && !health.data) return <Spinner />
  if (health.error && !health.data) return <ErrorBanner error={health.error} onRetry={health.reload} />
  const h = health.data!
  return (
    <div className="stack">
      <div className="grid grid-auto">
        <Stat label="Health" value={<Badge value={h.health} />} />
        <Stat label="Critical alerts" value={h.open_alerts.critical} tone={h.open_alerts.critical ? 'bad' : 'good'} />
        <Stat label="Warning alerts" value={h.open_alerts.warning} tone={h.open_alerts.warning ? 'warn' : 'good'} />
        <Stat label="Last seen" value={<span style={{ fontSize: 18 }}>{relTime(h.last_seen)}</span>} />
      </div>
      <Card title="Metrics" actions={canIngest && <Button size="sm" onClick={() => setIngest(true)}>Record sample</Button>}>
        {h.latest_metrics.length === 0 ? <Empty title="No metrics reported yet" /> : (
          <>
            <div className="filters"><SelectField label="Metric" value={sel} onChange={setMetric} options={h.latest_metrics.map((m) => m.metric_name)} /></div>
            <DataTable rows={h.latest_metrics} rowKey={(m) => m.metric_name} columns={[
              { key: 'n', header: 'Metric', render: (m) => <span className="mono">{m.metric_name}</span> },
              { key: 'v', header: 'Latest value', render: (m) => m.value },
              { key: 't', header: 'Recorded', render: (m) => relTime(m.recorded_at) },
            ]} />
            <div style={{ marginTop: 16 }}>{series.loading ? <Spinner /> : <Sparkline points={series.data?.points ?? []} />}</div>
          </>
        )}
      </Card>
      <Card title="Event history" actions={canIngest && <Button size="sm" onClick={() => setAddEvent(true)}>Log event</Button>}>
        {events.error && <ErrorBanner error={events.error} onRetry={events.reload} />}
        {events.data && <>
          <DataTable rows={events.data.items} rowKey={(e) => e.id} empty={<div className="muted">No events recorded.</div>} columns={[
            { key: 's', header: 'Severity', render: (e) => <Badge value={e.severity} /> },
            { key: 't', header: 'Type', render: (e) => <span className="mono">{e.event_type}</span> },
            { key: 'm', header: 'Message', render: (e) => e.message },
            { key: 'c', header: 'When', render: (e) => fmtDate(e.created_at) },
          ]} />
          <Pagination page={events.data} onPage={events.setPageNo} />
        </>}
      </Card>
      {ingest && <IngestForm deviceId={device.id} onClose={() => setIngest(false)} onSaved={() => { health.reload(); series.reload(); toast.success('Sample recorded') }} />}
      {addEvent && <EventForm deviceId={device.id} onClose={() => setAddEvent(false)} onSaved={events.reload} />}
    </div>
  )
}

function IngestForm({ deviceId, onClose, onSaved }: { deviceId: string; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [metric, setMetric] = useState('cpu_percent')
  const [value, setValue] = useState('')
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    if (value.trim() === '' || Number.isNaN(Number(value))) { setErrs({ value: 'Enter a number' }); setBusy(false); return }
    try {
      const r = await post<{ ingested: number; alerts_created: string[]; alerts_auto_resolved: number }>(`/devices/${deviceId}/metrics`, { samples: [{ metric: metric.trim(), value: Number(value) }] })
      if (r.alerts_created.length) toast.error(`${r.alerts_created.length} alert(s) triggered`)
      onSaved(); onClose()
    } catch (e) { const r = formErrors(e); setErrs({ metric: r.fields['samples[0].metric'] ?? '', value: r.fields['samples[0].value'] ?? '' }); setGeneral(r.general ?? Object.values(r.fields)[0] ?? null); setBusy(false) }
  }
  return (
    <Modal title="Record metric sample" onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Metric" value={metric} onChange={setMetric} error={errs.metric} hint="lowercase letters, digits, _ and ." required />
      <TextField label="Value" value={value} onChange={setValue} error={errs.value} required />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Record</Button></div>
    </Modal>
  )
}

function EventForm({ deviceId, onClose, onSaved }: { deviceId: string; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const [f, setF] = useState({ event_type: '', severity: 'info' as EventSeverity, message: '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try { await post(`/devices/${deviceId}/events`, { event_type: f.event_type.trim(), severity: f.severity, message: f.message.trim() }); toast.success('Event logged'); onSaved(); onClose() }
    catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title="Log event" onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <TextField label="Event type" value={f.event_type} onChange={(v) => setF({ ...f, event_type: v })} error={errs.event_type} required placeholder="interface_flap" />
      <SelectField label="Severity" value={f.severity} onChange={(v) => setF({ ...f, severity: (v || 'info') as EventSeverity })} options={EVENT_SEVERITIES} />
      <TextArea label="Message" value={f.message} onChange={(v) => setF({ ...f, message: v })} error={errs.message} required rows={3} />
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Log event</Button></div>
    </Modal>
  )
}

/* ------------------------- Connections ------------------------- */
function Connections({ device }: { device: Device }) {
  const { can } = useAuth()
  const toast = useToast()
  const nb = useFetch<{ neighbors: Neighbor[] }>(() => get(`/devices/${device.id}/neighbors`), [device.id])
  const links = usePagedList<NetLink>('/links', { device_id: device.id }, 20)
  const [adding, setAdding] = useState(false)
  const canWrite = can('write_inventory')
  const setStatus = async (l: NetLink, s: LinkStatus) => {
    try { await patch(`/links/${l.id}`, { status: s }); toast.success('Link updated'); links.reload(); nb.reload() } catch (e) { toast.error(errMsg(e)) }
  }
  const remove = async (l: NetLink) => {
    try { await del(`/links/${l.id}`); toast.success('Link removed'); links.reload(); nb.reload() } catch (e) { toast.error(errMsg(e)) }
  }
  return (
    <div className="stack">
      <Card title="Neighbours">
        {nb.error ? <ErrorBanner error={nb.error} onRetry={nb.reload} /> : nb.loading ? <Spinner /> : (
          <DataTable rows={nb.data!.neighbors} rowKey={(n) => n.link_id} empty={<Empty title="No connected devices" />} columns={[
            { key: 'n', header: 'Neighbour', render: (n) => <Link to={`/devices/${n.neighbor_id}`}>{n.neighbor_name}</Link> },
            { key: 't', header: 'Type', render: (n) => <Badge value={n.neighbor_type} tone="neutral" /> },
            { key: 'li', header: 'Local ↔ remote', render: (n) => <span className="mono">{n.local_interface} ↔ {n.remote_interface}</span> },
            { key: 'ls', header: 'Link', render: (n) => <Badge value={n.link_status} /> },
            { key: 'ns', header: 'Neighbour status', render: (n) => <Badge value={n.neighbor_status} /> },
          ]} />
        )}
      </Card>
      <Card title="Links" actions={canWrite && <Button size="sm" variant="primary" onClick={() => setAdding(true)}>Add link</Button>}>
        {links.error ? <ErrorBanner error={links.error} onRetry={links.reload} /> : links.data && <>
          <DataTable rows={links.data.items} rowKey={(l) => l.id} empty={<Empty title="No links" />} columns={[
            { key: 'a', header: 'A side', render: (l) => <>{l.device_a_name} <span className="mono muted">{l.a_interface}</span></> },
            { key: 'b', header: 'B side', render: (l) => <>{l.device_b_name} <span className="mono muted">{l.b_interface}</span></> },
            { key: 't', header: 'Type', render: (l) => <Badge value={l.link_type} tone="neutral" /> },
            { key: 'bw', header: 'Bandwidth', render: (l) => (l.bandwidth_mbps ? `${l.bandwidth_mbps} Mbps` : '—') },
            { key: 's', header: 'Status', render: (l) => canWrite ? (
              <select aria-label={`status of link ${l.a_interface}`} value={l.status} onChange={(e) => setStatus(l, e.target.value as LinkStatus)} style={{ width: 'auto' }}>{LINK_STATUSES.map((s) => <option key={s} value={s}>{s}</option>)}</select>
            ) : <Badge value={l.status} /> },
            ...(canWrite ? [{ key: 'x', header: '', render: (l: NetLink) => <Button size="sm" variant="danger" onClick={() => remove(l)}>Remove</Button> }] : []),
          ]} />
          <Pagination page={links.data} onPage={links.setPageNo} />
        </>}
      </Card>
      {adding && <LinkForm device={device} onClose={() => setAdding(false)} onSaved={() => { links.reload(); nb.reload() }} />}
    </div>
  )
}

function LinkForm({ device, onClose, onSaved }: { device: Device; onClose: () => void; onSaved: () => void }) {
  const toast = useToast()
  const devices = useFetch<Page<Device>>(() => get('/devices', { per_page: 100 }), [])
  const [f, setF] = useState({ other: '', a_interface: '', b_interface: '', link_type: 'ethernet' as LinkType, bandwidth: '' })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    try {
      await post('/links', { device_a_id: device.id, device_b_id: f.other || undefined, a_interface: f.a_interface.trim(), b_interface: f.b_interface.trim(), link_type: f.link_type, bandwidth_mbps: f.bandwidth ? Number(f.bandwidth) : undefined })
      toast.success('Link created'); onSaved(); onClose()
    } catch (e) { const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false) }
  }
  return (
    <Modal title={`Add link from ${device.name}`} onClose={onClose}>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <SelectField label="Connect to" required value={f.other} onChange={(v) => setF({ ...f, other: v })} allowEmpty emptyLabel="Select a device…" options={(devices.data?.items ?? []).filter((d) => d.id !== device.id).map((d) => ({ value: d.id, label: d.name }))} error={errs.device_b_id} />
      <div className="form-grid">
        <TextField label={`Interface on ${device.name}`} value={f.a_interface} onChange={(v) => setF({ ...f, a_interface: v })} error={errs.a_interface} required placeholder="Gi0/1" />
        <TextField label="Remote interface" value={f.b_interface} onChange={(v) => setF({ ...f, b_interface: v })} error={errs.b_interface} required placeholder="Gi0/24" />
        <SelectField label="Link type" value={f.link_type} onChange={(v) => setF({ ...f, link_type: (v || 'ethernet') as LinkType })} options={LINK_TYPES} />
        <TextField label="Bandwidth (Mbps)" value={f.bandwidth} onChange={(v) => setF({ ...f, bandwidth: v })} error={errs.bandwidth_mbps} type="number" />
      </div>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>Create link</Button></div>
    </Modal>
  )
}

/* ------------------------- Incidents & alerts ------------------------- */
function Activity({ device }: { device: Device }) {
  const incidents = usePagedList<IncidentRow>('/incidents', { device_id: device.id }, 8)
  const alerts = usePagedList<Alert>('/alerts', { device_id: device.id }, 8)
  return (
    <div className="grid grid-2">
      <Card title="Incidents">
        {incidents.error ? <ErrorBanner error={incidents.error} onRetry={incidents.reload} /> : incidents.data && <DataTable rows={incidents.data.items} rowKey={(i) => i.id} empty={<div className="muted">No incidents for this device.</div>} columns={[
          { key: 's', header: 'Sev', render: (i) => <Badge value={i.severity} /> },
          { key: 't', header: 'Title', render: (i) => <Link to={`/incidents/${i.id}`}>{i.title}</Link> },
          { key: 'st', header: 'Status', render: (i) => <Badge value={i.status} /> },
        ]} />}
      </Card>
      <Card title="Alerts">
        {alerts.error ? <ErrorBanner error={alerts.error} onRetry={alerts.reload} /> : alerts.data && <DataTable rows={alerts.data.items} rowKey={(a) => a.id} empty={<div className="muted">No alerts for this device.</div>} columns={[
          { key: 's', header: 'Severity', render: (a) => <Badge value={a.severity} /> },
          { key: 'm', header: 'Message', render: (a) => a.message },
          { key: 'st', header: 'Status', render: (a) => <Badge value={a.status} /> },
        ]} />}
      </Card>
    </div>
  )
}
