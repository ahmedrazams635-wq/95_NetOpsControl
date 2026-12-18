import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { get, patch, post } from '../api/client'
import { useDebounced, useFetch, usePagedList } from '../api/hooks'
import { CRITICALITIES, DEVICE_STATUSES, DEVICE_TYPES, type Criticality, type Device, type DeviceStatus, type DeviceType, type Page, type Site } from '../api/types'
import { useAuth } from '../auth/AuthContext'
import { Badge, Button, DataTable, ErrorBanner, FilterBar, Modal, PageHeader, Pagination, SelectField, Spinner, TextField, formErrors, useToast } from '../components/ui'
import { csvOrNull } from '../lib'

export function useSites() {
  return useFetch<Page<Site>>(() => get('/sites', { per_page: 100 }), [])
}

export function DeviceForm({ device, onClose, onSaved }: { device?: Device; onClose: () => void; onSaved: (d: Device) => void }) {
  const toast = useToast()
  const sites = useSites()
  const [f, setF] = useState({
    site_id: device?.site_id ?? '', name: device?.name ?? '', hostname: device?.hostname ?? '', device_type: (device?.device_type ?? 'router') as DeviceType,
    vendor: device?.vendor ?? '', model: device?.model ?? '', serial_number: device?.serial_number ?? '', mgmt_ip: device?.mgmt_ip ?? '', os_version: device?.os_version ?? '',
    status: (device?.status ?? 'active') as DeviceStatus, criticality: (device?.criticality ?? 'medium') as Criticality,
  })
  const [errs, setErrs] = useState<Record<string, string>>({})
  const [general, setGeneral] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const set = (k: keyof typeof f) => (v: string) => setF((s) => ({ ...s, [k]: v }))
  const submit = async () => {
    setBusy(true); setErrs({}); setGeneral(null)
    const body = { site_id: f.site_id || undefined, name: f.name.trim(), hostname: csvOrNull(f.hostname), device_type: f.device_type, vendor: csvOrNull(f.vendor), model: csvOrNull(f.model), serial_number: csvOrNull(f.serial_number), mgmt_ip: csvOrNull(f.mgmt_ip), os_version: csvOrNull(f.os_version), status: f.status, criticality: f.criticality }
    try {
      const saved = device ? await patch<Device>(`/devices/${device.id}`, body) : await post<Device>('/devices', body)
      toast.success(device ? 'Device updated' : 'Device created')
      onSaved(saved); onClose()
    } catch (e) {
      const r = formErrors(e); setErrs(r.fields); setGeneral(r.general); setBusy(false)
    }
  }
  return (
    <Modal title={device ? `Edit ${device.name}` : 'New device'} onClose={onClose} wide>
      {general && <div className="banner banner-error" role="alert">{general}</div>}
      <div className="form-grid">
        <SelectField label="Site" required value={f.site_id} onChange={set('site_id')} options={(sites.data?.items ?? []).map((s) => ({ value: s.id, label: `${s.code} — ${s.name}` }))} allowEmpty emptyLabel="Select a site…" error={errs.site_id} />
        <TextField label="Name" value={f.name} onChange={set('name')} error={errs.name} required />
        <SelectField label="Type" value={f.device_type} onChange={set('device_type')} options={DEVICE_TYPES} error={errs.device_type} />
        <TextField label="Management IP" value={f.mgmt_ip} onChange={set('mgmt_ip')} error={errs.mgmt_ip} placeholder="10.0.0.1" />
        <TextField label="Hostname" value={f.hostname} onChange={set('hostname')} error={errs.hostname} />
        <TextField label="Vendor" value={f.vendor} onChange={set('vendor')} error={errs.vendor} />
        <TextField label="Model" value={f.model} onChange={set('model')} error={errs.model} />
        <TextField label="Serial number" value={f.serial_number} onChange={set('serial_number')} error={errs.serial_number} />
        <TextField label="OS version" value={f.os_version} onChange={set('os_version')} error={errs.os_version} />
        <SelectField label="Status" value={f.status} onChange={set('status')} options={DEVICE_STATUSES} error={errs.status} />
        <SelectField label="Criticality" value={f.criticality} onChange={set('criticality')} options={CRITICALITIES} error={errs.criticality} />
      </div>
      <div className="modal-actions"><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} onClick={submit}>{device ? 'Save changes' : 'Create device'}</Button></div>
    </Modal>
  )
}

export default function Devices() {
  const { can } = useAuth()
  const nav = useNavigate()
  const sites = useSites()
  const [q, setQ] = useState('')
  const [siteId, setSiteId] = useState('')
  const [type, setType] = useState<DeviceType | ''>('')
  const [status, setStatus] = useState<DeviceStatus | ''>('')
  const [crit, setCrit] = useState<Criticality | ''>('')
  const dq = useDebounced(q)
  const list = usePagedList<Device>('/devices', { q: dq, site_id: siteId, device_type: type, status, criticality: crit })
  const [creating, setCreating] = useState(false)

  return (
    <>
      <PageHeader title="Devices" subtitle="Network device and infrastructure inventory" actions={can('write_inventory') && <Button variant="primary" onClick={() => setCreating(true)}>New device</Button>} />
      <FilterBar>
        <TextField label="Search" value={q} onChange={setQ} placeholder="Name, hostname, IP, serial" />
        <SelectField label="Site" value={siteId} onChange={setSiteId} options={(sites.data?.items ?? []).map((s) => ({ value: s.id, label: s.code }))} allowEmpty emptyLabel="All sites" />
        <SelectField label="Type" value={type} onChange={setType} options={DEVICE_TYPES} allowEmpty emptyLabel="All types" />
        <SelectField label="Status" value={status} onChange={setStatus} options={DEVICE_STATUSES} allowEmpty emptyLabel="All statuses" />
        <SelectField label="Criticality" value={crit} onChange={setCrit} options={CRITICALITIES} allowEmpty emptyLabel="Any" />
      </FilterBar>
      {list.error && <ErrorBanner error={list.error} onRetry={list.reload} />}
      {list.loading && !list.data ? <Spinner /> : list.data && (
        <>
          <div className="card"><DataTable rows={list.data.items} rowKey={(d) => d.id} onRowClick={(d) => nav(`/devices/${d.id}`)}
            empty={<div className="empty"><div className="empty-title">No devices match</div><div className="muted">Adjust the filters or add a device.</div></div>}
            columns={[
              { key: 'n', header: 'Name', render: (d) => <Link to={`/devices/${d.id}`} onClick={(e) => e.stopPropagation()}><strong>{d.name}</strong></Link> },
              { key: 't', header: 'Type', render: (d) => <Badge value={d.device_type} tone="neutral" /> },
              { key: 's', header: 'Site', render: (d) => d.site_name },
              { key: 'ip', header: 'Mgmt IP', render: (d) => <span className="mono">{d.mgmt_ip ?? '—'}</span> },
              { key: 'v', header: 'Vendor / model', render: (d) => [d.vendor, d.model].filter(Boolean).join(' ') || '—' },
              { key: 'st', header: 'Status', render: (d) => <Badge value={d.status} /> },
              { key: 'c', header: 'Criticality', render: (d) => <Badge value={d.criticality} /> },
            ]} /></div>
          <Pagination page={list.data} onPage={list.setPageNo} />
        </>
      )}
      {creating && <DeviceForm onClose={() => setCreating(false)} onSaved={(d) => nav(`/devices/${d.id}`)} />}
    </>
  )
}
