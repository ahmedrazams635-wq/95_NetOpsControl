export const API_BASE_URL: string = (import.meta.env.VITE_API_BASE_URL ?? 'http://localhost:8000/api/v1').replace(/\/+$/, '')

export interface ApiFieldError { field: string; message: string }

export class ApiError extends Error {
  status: number
  code: string
  details: unknown
  constructor(status: number, code: string, message: string, details?: unknown) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
    this.details = details
  }
  /** Field-level validation errors from a 422 response, keyed by field path. */
  get fieldErrors(): Record<string, string> {
    const out: Record<string, string> = {}
    if (Array.isArray(this.details)) {
      for (const d of this.details as ApiFieldError[]) {
        if (d && typeof d.field === 'string') out[d.field] = d.message
      }
    }
    return out
  }
}

const TOKEN_KEY = 'netops.token'
const ORG_KEY = 'netops.org'

let token: string | null = null
let orgId: string | null = null
let onUnauthorized: (() => void) | null = null

try {
  token = sessionStorage.getItem(TOKEN_KEY)
  orgId = sessionStorage.getItem(ORG_KEY)
} catch { /* storage unavailable */ }

export function setToken(t: string | null) {
  token = t
  try { if (t) sessionStorage.setItem(TOKEN_KEY, t); else sessionStorage.removeItem(TOKEN_KEY) } catch { /* ignore */ }
}
export function getToken() { return token }
export function setOrgId(id: string | null) {
  orgId = id
  try { if (id) sessionStorage.setItem(ORG_KEY, id); else sessionStorage.removeItem(ORG_KEY) } catch { /* ignore */ }
}
export function getOrgId() { return orgId }
export function setUnauthorizedHandler(fn: (() => void) | null) { onUnauthorized = fn }

export type Query = Record<string, string | number | boolean | null | undefined>

export function buildQuery(q?: Query): string {
  if (!q) return ''
  const sp = new URLSearchParams()
  for (const [k, v] of Object.entries(q)) {
    if (v === undefined || v === null || v === '') continue
    sp.set(k, String(v))
  }
  const s = sp.toString()
  return s ? `?${s}` : ''
}

export async function api<T>(method: string, path: string, opts: { query?: Query; body?: unknown; skipAuth?: boolean; signal?: AbortSignal } = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (opts.body !== undefined) headers['Content-Type'] = 'application/json'
  if (!opts.skipAuth && token) headers.Authorization = `Bearer ${token}`
  if (!opts.skipAuth && orgId) headers['X-Organization-Id'] = orgId
  let res: Response
  try {
    res = await fetch(`${API_BASE_URL}${path}${buildQuery(opts.query)}`, {
      method,
      headers,
      body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
      signal: opts.signal,
    })
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') throw e
    throw new ApiError(0, 'network_error', 'Cannot reach the NetOps Control API. Check your connection and the API address.')
  }
  if (res.status === 204) return undefined as T
  let data: unknown = null
  const text = await res.text()
  if (text) { try { data = JSON.parse(text) } catch { data = null } }
  if (!res.ok) {
    const env = (data as { error?: { code?: string; message?: string; details?: unknown } } | null)?.error
    const err = new ApiError(res.status, env?.code ?? 'error', env?.message ?? `Request failed (${res.status})`, env?.details)
    if (res.status === 401 && !opts.skipAuth && onUnauthorized) onUnauthorized()
    throw err
  }
  return data as T
}

export const get = <T>(path: string, query?: Query, signal?: AbortSignal) => api<T>('GET', path, { query, signal })
export const post = <T>(path: string, body?: unknown) => api<T>('POST', path, { body: body ?? {} })
export const patch = <T>(path: string, body: unknown) => api<T>('PATCH', path, { body })
export const put = <T>(path: string, body: unknown) => api<T>('PUT', path, { body })
export const del = <T = void>(path: string) => api<T>('DELETE', path)
