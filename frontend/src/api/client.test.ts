import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError, api, buildQuery, get, setOrgId, setToken, setUnauthorizedHandler } from './client'

function mockFetch(status: number, body: unknown) {
  const fn = vi.fn().mockResolvedValue({ ok: status >= 200 && status < 300, status, text: () => Promise.resolve(body === undefined ? '' : JSON.stringify(body)) })
  vi.stubGlobal('fetch', fn)
  return fn
}

describe('api client', () => {
  beforeEach(() => { setToken(null); setOrgId(null); setUnauthorizedHandler(null) })
  afterEach(() => vi.unstubAllGlobals())

  it('builds query strings and skips empty values', () => {
    expect(buildQuery({ a: 1, b: '', c: undefined, d: null, e: 'x y', f: false })).toBe('?a=1&e=x+y&f=false')
    expect(buildQuery()).toBe('')
  })

  it('sends bearer token and organization header when set', async () => {
    setToken('tok'); setOrgId('org-1')
    const f = mockFetch(200, { ok: true })
    await get('/devices', { page: 2 })
    const [url, init] = f.mock.calls[0]
    expect(String(url)).toContain('/devices?page=2')
    expect(init.headers.Authorization).toBe('Bearer tok')
    expect(init.headers['X-Organization-Id']).toBe('org-1')
  })

  it('does not send auth headers on public calls', async () => {
    setToken('tok'); setOrgId('org-1')
    const f = mockFetch(200, {})
    await api('POST', '/auth/login', { body: { email: 'a', password: 'b' }, skipAuth: true })
    expect(f.mock.calls[0][1].headers.Authorization).toBeUndefined()
    expect(f.mock.calls[0][1].headers['X-Organization-Id']).toBeUndefined()
  })

  it('maps the error envelope and field errors', async () => {
    mockFetch(422, { error: { code: 'validation_failed', message: 'Request validation failed', details: [{ field: 'samples[2].metric', message: 'bad' }] } })
    const err = (await get('/x').catch((e: unknown) => e)) as ApiError
    expect(err).toBeInstanceOf(ApiError)
    expect(err.status).toBe(422)
    expect(err.code).toBe('validation_failed')
    expect(err.fieldErrors['samples[2].metric']).toBe('bad')
  })

  it('invokes the unauthorized handler on 401 for authenticated calls only', async () => {
    const h = vi.fn(); setUnauthorizedHandler(h)
    mockFetch(401, { error: { code: 'unauthorized', message: 'Invalid token' } })
    await get('/auth/me').catch(() => undefined)
    expect(h).toHaveBeenCalledTimes(1)
    await api('POST', '/auth/login', { body: {}, skipAuth: true }).catch(() => undefined)
    expect(h).toHaveBeenCalledTimes(1)
  })

  it('reports network failures as a friendly ApiError', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('failed')))
    const err = (await get('/x').catch((e: unknown) => e)) as ApiError
    expect(err.status).toBe(0)
    expect(err.code).toBe('network_error')
  })

  it('returns undefined for 204 responses', async () => {
    mockFetch(204, undefined)
    expect(await api('DELETE', '/sites/1')).toBeUndefined()
  })
})
