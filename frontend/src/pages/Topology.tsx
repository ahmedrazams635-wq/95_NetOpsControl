import { useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { get } from '../api/client'
import { useFetch } from '../api/hooks'
import type { Neighbor, PathResult, TopoNode, Topology as Topo } from '../api/types'
import { Badge, Button, Card, DataTable, ErrorBanner, PageHeader, SelectField, Spinner } from '../components/ui'
import { titleCase } from '../lib'
import { useSites } from './Devices'

const W = 900, H = 560
const NODE_COLOR: Record<string, string> = { active: '#16a34a', maintenance: '#d97706', offline: '#dc2626', decommissioned: '#94a3b8' }
const EDGE_COLOR: Record<string, string> = { up: '#64748b', degraded: '#d97706', down: '#dc2626' }
const GLYPH: Record<string, string> = { router: 'R', switch: 'S', firewall: 'F', server: 'V', access_point: 'A', load_balancer: 'L' }

/** Deterministic force-directed layout (no external dependency). */
export function layout(nodes: { id: string }[], edges: { source: string; target: string }[]): Record<string, { x: number; y: number }> {
  const pos: Record<string, { x: number; y: number; vx: number; vy: number }> = {}
  const n = nodes.length
  nodes.forEach((nd, i) => {
    const a = (i / Math.max(n, 1)) * Math.PI * 2
    pos[nd.id] = { x: W / 2 + Math.cos(a) * 220, y: H / 2 + Math.sin(a) * 180, vx: 0, vy: 0 }
  })
  for (let it = 0; it < 250; it++) {
    for (let i = 0; i < n; i++) {
      for (let j = i + 1; j < n; j++) {
        const a = pos[nodes[i].id], b = pos[nodes[j].id]
        let dx = a.x - b.x, dy = a.y - b.y
        const d2 = Math.max(dx * dx + dy * dy, 25)
        const f = 9000 / d2, d = Math.sqrt(d2)
        dx /= d; dy /= d
        a.vx += dx * f; a.vy += dy * f; b.vx -= dx * f; b.vy -= dy * f
      }
    }
    for (const e of edges) {
      const a = pos[e.source], b = pos[e.target]
      if (!a || !b) continue
      const dx = b.x - a.x, dy = b.y - a.y, d = Math.sqrt(dx * dx + dy * dy) || 1
      const f = (d - 110) * 0.04
      a.vx += (dx / d) * f; a.vy += (dy / d) * f; b.vx -= (dx / d) * f; b.vy -= (dy / d) * f
    }
    for (const id of Object.keys(pos)) {
      const p = pos[id]
      p.vx += (W / 2 - p.x) * 0.004; p.vy += (H / 2 - p.y) * 0.004
      p.x = Math.min(W - 30, Math.max(30, p.x + p.vx * 0.5)); p.y = Math.min(H - 30, Math.max(30, p.y + p.vy * 0.5))
      p.vx *= 0.6; p.vy *= 0.6
    }
  }
  return Object.fromEntries(Object.entries(pos).map(([k, v]) => [k, { x: v.x, y: v.y }]))
}

export default function Topology() {
  const sites = useSites()
  const [siteId, setSiteId] = useState('')
  const topo = useFetch<Topo>(() => get('/topology', { site_id: siteId }), [siteId], 30000)
  const [sel, setSel] = useState<string | null>(null)
  const [target, setTarget] = useState('')
  const [path, setPath] = useState<PathResult | null>(null)
  const [pathErr, setPathErr] = useState<string | null>(null)
  const nodes = topo.data?.nodes
  const edges = topo.data?.edges
  const pos = useMemo(() => (nodes && edges ? layout(nodes, edges) : {}), [nodes, edges])
  const neighbors = useFetch<{ neighbors: Neighbor[] }>(() => (sel ? get(`/devices/${sel}/neighbors`) : Promise.resolve({ neighbors: [] })), [sel])
  const selNode = nodes?.find((x) => x.id === sel)
  const pathIds = new Set(path?.path.map((p) => p.id) ?? [])

  const trace = async () => {
    if (!sel || !target) return
    setPathErr(null)
    try { setPath(await get<PathResult>('/topology/path', { from: sel, to: target })) } catch (e) { setPath(null); setPathErr(e instanceof Error ? e.message : 'Failed') }
  }
  const pick = (n: TopoNode) => { setSel(n.id); setPath(null); setPathErr(null); setTarget('') }

  return (
    <>
      <PageHeader title="Network topology" subtitle="Devices and the links between them. Select a device to inspect relationships." />
      <div className="filters"><SelectField label="Site" value={siteId} onChange={(v) => { setSiteId(v); setSel(null); setPath(null) }} options={(sites.data?.items ?? []).map((s) => ({ value: s.id, label: s.code }))} allowEmpty emptyLabel="All sites" /></div>
      {topo.error && <ErrorBanner error={topo.error} onRetry={topo.reload} />}
      {topo.loading && !topo.data ? <Spinner /> : topo.data && (
        <div className="grid" style={{ gridTemplateColumns: 'minmax(0, 2fr) minmax(280px, 1fr)' }}>
          <div>
            {topo.data.nodes.length === 0 ? <div className="card"><div className="empty"><div className="empty-title">No devices to draw</div></div></div> : (
              <svg className="topo" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Network topology diagram">
                {topo.data.edges.map((e) => {
                  const a = pos[e.source], b = pos[e.target]
                  if (!a || !b) return null
                  const onPath = pathIds.has(e.source) && pathIds.has(e.target)
                  return <line key={e.id} x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={onPath ? '#2563eb' : EDGE_COLOR[e.status]} strokeWidth={onPath ? 4 : 2} strokeDasharray={e.status === 'down' ? '5 4' : undefined}><title>{`${e.a_interface} ↔ ${e.b_interface} · ${e.link_type} · ${e.status}`}</title></line>
                })}
                {topo.data.nodes.map((n) => {
                  const p = pos[n.id]
                  if (!p) return null
                  return (
                    <g key={n.id} className={`node ${sel === n.id ? 'sel' : ''}`} transform={`translate(${p.x},${p.y})`} onClick={() => pick(n)} tabIndex={0} role="button" aria-label={`${n.name}, ${n.device_type}, ${n.status}`} onKeyDown={(e) => { if (e.key === 'Enter') pick(n) }}>
                      <circle r={n.criticality === 'critical' ? 17 : 14} fill="#fff" stroke={pathIds.has(n.id) ? '#2563eb' : NODE_COLOR[n.status]} strokeWidth={3} />
                      <text textAnchor="middle" dy="4" style={{ fontWeight: 700 }}>{GLYPH[n.device_type]}</text>
                      <text textAnchor="middle" dy="30">{n.name}</text>
                    </g>
                  )
                })}
              </svg>
            )}
            <div className="row gap wrap muted" style={{ marginTop: 8, fontSize: 12 }}>
              {Object.entries(NODE_COLOR).map(([k, c]) => <span key={k}><span style={{ color: c }}>●</span> {titleCase(k)}</span>)}
              <span>R router · S switch · F firewall · V server · A access point · L load balancer</span>
              <span>Dashed red line = link down, amber = degraded</span>
            </div>
          </div>
          <Card title={selNode ? selNode.name : 'Device details'}>
            {!selNode ? <div className="muted">Select a device in the diagram.</div> : (
              <div className="stack">
                <div className="row gap-sm wrap"><Badge value={selNode.device_type} tone="neutral" /><Badge value={selNode.status} /><Badge value={selNode.criticality} /></div>
                <Link to={`/devices/${selNode.id}`}>Open device page →</Link>
                <h4 style={{ margin: 0 }}>Neighbours</h4>
                {neighbors.loading ? <Spinner /> : neighbors.error ? <ErrorBanner error={neighbors.error} /> : (
                  <DataTable rows={neighbors.data!.neighbors} rowKey={(x) => x.link_id} empty={<div className="muted">No links</div>} columns={[
                    { key: 'n', header: 'Device', render: (x) => <a href="#select" onClick={(ev) => { ev.preventDefault(); const nn = topo.data!.nodes.find((q) => q.id === x.neighbor_id); if (nn) pick(nn) }}>{x.neighbor_name}</a> },
                    { key: 'i', header: 'Ports', render: (x) => <span className="mono">{x.local_interface}↔{x.remote_interface}</span> },
                    { key: 's', header: 'Link', render: (x) => <Badge value={x.link_status} /> },
                  ]} />
                )}
                <h4 style={{ margin: 0 }}>Trace path</h4>
                <SelectField label="Destination" value={target} onChange={setTarget} allowEmpty emptyLabel="Select a device…" options={topo.data.nodes.filter((x) => x.id !== sel).map((x) => ({ value: x.id, label: x.name }))} />
                <Button onClick={trace} disabled={!target}>Trace over active links</Button>
                {pathErr && <div className="banner banner-error">{pathErr}</div>}
                {path && (path.reachable ? <div className="banner banner-info">{path.hops} hop(s): {path.path.map((p) => p.name).join(' → ')}</div> : <div className="banner banner-warn">No path over links that are up.</div>)}
              </div>
            )}
          </Card>
        </div>
      )}
    </>
  )
}
