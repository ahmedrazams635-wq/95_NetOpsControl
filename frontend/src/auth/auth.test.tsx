import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import App from '../App'
import { setOrgId, setToken, setUnauthorizedHandler } from '../api/client'
import { ToastProvider } from '../components/ui'
import { AuthProvider } from './AuthContext'

const USER = { id: 'u1', org_id: 'o1', email: 'x@example.com', full_name: 'Test User', role: 'auditor', is_active: true, created_at: '2026-01-01T00:00:00Z' }

type Handler = (url: string, init: RequestInit) => { status: number; body: unknown }
function stub(handler: Handler) {
  const calls: { url: string; init: RequestInit }[] = []
  vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
    calls.push({ url, init })
    const r = handler(url, init)
    return { ok: r.status < 400, status: r.status, text: async () => JSON.stringify(r.body) }
  }))
  return calls
}

function renderApp(path = '/') {
  return render(<MemoryRouter initialEntries={[path]}><ToastProvider><AuthProvider><App /></AuthProvider></ToastProvider></MemoryRouter>)
}

describe('authentication & route protection', () => {
  beforeEach(() => { setToken(null); setOrgId(null); setUnauthorizedHandler(null) })
  afterEach(() => vi.unstubAllGlobals())

  it('redirects anonymous users to the login page', async () => {
    stub(() => ({ status: 200, body: {} }))
    renderApp('/devices')
    expect(await screen.findByRole('button', { name: 'Sign in' })).toBeInTheDocument()
  })

  it('shows an error for bad credentials without treating it as an expired session', async () => {
    stub(() => ({ status: 401, body: { error: { code: 'unauthorized', message: 'Invalid email or password' } } }))
    renderApp('/')
    await userEvent.type(await screen.findByLabelText(/email/i), 'x@example.com')
    await userEvent.type(screen.getByLabelText(/password/i), 'wrongpass1')
    await userEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText('Invalid email or password')).toBeInTheDocument()
    expect(screen.queryByText(/session expired/i)).not.toBeInTheDocument()
  })

  it('validates empty credentials client-side', async () => {
    const calls = stub(() => ({ status: 200, body: {} }))
    renderApp('/')
    await userEvent.click(await screen.findByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText(/enter your email and password/i)).toBeInTheDocument()
    expect(calls).toHaveLength(0)
  })

  it('signs in and renders navigation driven by server permissions', async () => {
    stub((url) => {
      if (url.endsWith('/auth/login')) return { status: 200, body: { access_token: 't', token_type: 'Bearer', expires_in: 3600, user: USER } }
      if (url.endsWith('/auth/me')) return { status: 200, body: { user: USER, effective_org_id: 'o1', permissions: ['read_audit'] } }
      if (url.includes('/dashboard/summary')) return { status: 200, body: { sites: 1, devices_by_status: { active: 2 }, devices_by_type: {}, links_by_status: {}, open_incidents_by_severity: {}, active_alerts_by_severity: {}, unacknowledged_critical_alerts: 0, changes_by_status: {}, pending_approvals: 0, upcoming_maintenance: [] } }
      return { status: 200, body: { items: [], page: 1, per_page: 15, total: 0, total_pages: 0 } }
    })
    renderApp('/')
    await userEvent.type(await screen.findByLabelText(/email/i), 'x@example.com')
    await userEvent.type(screen.getByLabelText(/password/i), 'NetOpsDemo2026!')
    await userEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText('Operations dashboard')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Audit log' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Users' })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Organizations' })).not.toBeInTheDocument()
  })

  it('blocks a page the role lacks permission for', async () => {
    setToken('t')
    stub((url) => (url.endsWith('/auth/me') ? { status: 200, body: { user: USER, effective_org_id: 'o1', permissions: [] } } : { status: 200, body: {} }))
    renderApp('/audit')
    expect(await screen.findByText('Access denied')).toBeInTheDocument()
  })

  it('returns to login with an expiry notice when the token is rejected', async () => {
    setToken('stale')
    stub(() => ({ status: 401, body: { error: { code: 'unauthorized', message: 'Token expired' } } }))
    renderApp('/')
    await waitFor(() => expect(screen.getByRole('button', { name: 'Sign in' })).toBeInTheDocument())
    expect(await screen.findByText(/session expired/i)).toBeInTheDocument()
  })
})
