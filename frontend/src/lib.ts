export function titleCase(s: string | null | undefined): string {
  if (!s) return '—'
  return s.replace(/_/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase())
}

export function fmtDate(iso: string | null | undefined): string {
  if (!iso) return '—'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return '—'
  return d.toLocaleString(undefined, { year: 'numeric', month: 'short', day: '2-digit', hour: '2-digit', minute: '2-digit' })
}

export function relTime(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return '—'
  const t = new Date(iso).getTime()
  if (Number.isNaN(t)) return '—'
  const diff = Math.round((now - t) / 1000)
  const abs = Math.abs(diff)
  const unit = abs < 60 ? [abs, 's'] : abs < 3600 ? [Math.round(abs / 60), 'm'] : abs < 86400 ? [Math.round(abs / 3600), 'h'] : [Math.round(abs / 86400), 'd']
  return diff >= 0 ? `${unit[0]}${unit[1]} ago` : `in ${unit[0]}${unit[1]}`
}

/** Convert a value for <input type="datetime-local"> (local time) into an ISO UTC string. */
export function localInputToIso(v: string): string {
  return new Date(v).toISOString()
}

export function isoToLocalInput(iso: string): string {
  const d = new Date(iso)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}

export function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : 'Unexpected error'
}

export type Tone = 'neutral' | 'good' | 'warn' | 'bad' | 'info' | 'muted'

const TONES: Record<string, Tone> = {
  active: 'good', up: 'good', healthy: 'good', succeeded: 'good', approved: 'good', implemented: 'good', completed: 'good', resolved: 'good', closed: 'muted', info: 'info',
  maintenance: 'warn', degraded: 'warn', warning: 'warn', pending_approval: 'warn', in_progress: 'info', running: 'info', acknowledged: 'info', investigating: 'info', mitigated: 'warn', medium: 'warn', high: 'bad', scheduled: 'info', normal: 'neutral', open: 'bad',
  offline: 'bad', down: 'bad', critical: 'bad', failed: 'bad', rejected: 'bad', rolled_back: 'bad', emergency: 'bad', error: 'bad', sev1: 'bad', sev2: 'bad', sev3: 'warn', sev4: 'info',
  decommissioned: 'muted', cancelled: 'muted', draft: 'muted', unknown: 'muted', low: 'info', standard: 'neutral',
}
export function toneFor(v: string): Tone { return TONES[v] ?? 'neutral' }

export function csvOrNull(v: string): string | null {
  const t = v.trim()
  return t === '' ? null : t
}
