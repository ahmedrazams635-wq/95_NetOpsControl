import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { ApiError, api, get, getOrgId, getToken, setOrgId, setToken, setUnauthorizedHandler } from '../api/client'
import type { LoginResponse, Me, Org, Page, Permission } from '../api/types'

type Status = 'loading' | 'authed' | 'anon'

interface AuthValue {
  status: Status
  me: Me | null
  orgs: Org[]
  orgId: string | null
  /** Incremented whenever the active organization changes so org-scoped screens can remount. */
  orgEpoch: number
  sessionExpired: boolean
  isPlatformAdmin: boolean
  can: (p: Permission) => boolean
  login: (email: string, password: string) => Promise<void>
  logout: () => void
  switchOrg: (id: string) => void
  refreshOrgs: () => Promise<void>
  clearExpired: () => void
}

const Ctx = createContext<AuthValue | null>(null)

export function AuthProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<Status>(getToken() ? 'loading' : 'anon')
  const [me, setMe] = useState<Me | null>(null)
  const [orgs, setOrgs] = useState<Org[]>([])
  const [orgId, setOrg] = useState<string | null>(getOrgId())
  const [orgEpoch, setEpoch] = useState(0)
  const [sessionExpired, setExpired] = useState(false)

  const reset = useCallback(() => {
    setToken(null)
    setOrgId(null)
    setMe(null)
    setOrgs([])
    setOrg(null)
    setStatus('anon')
  }, [])

  const bootstrap = useCallback(async () => {
    const profile = await get<Me>('/auth/me')
    if (profile.user.role === 'platform_admin') {
      const list = await get<Page<Org>>('/organizations', { per_page: 100 })
      setOrgs(list.items)
      const current = getOrgId()
      const chosen = list.items.find((o) => o.id === current) ?? list.items.find((o) => o.is_active) ?? list.items[0] ?? null
      setOrgId(chosen?.id ?? null)
      setOrg(chosen?.id ?? null)
    }
    setMe(profile)
    setStatus('authed')
  }, [])

  useEffect(() => {
    setUnauthorizedHandler(() => { setExpired(true); reset() })
    return () => setUnauthorizedHandler(null)
  }, [reset])

  useEffect(() => {
    if (getToken()) {
      bootstrap().catch((e) => {
        if (!(e instanceof ApiError && e.status === 401)) reset()
      })
    }
  }, [bootstrap, reset])

  const login = useCallback(async (email: string, password: string) => {
    const res = await api<LoginResponse>('POST', '/auth/login', { body: { email, password }, skipAuth: true })
    setToken(res.access_token)
    setExpired(false)
    try {
      await bootstrap()
    } catch (e) {
      reset()
      throw e
    }
  }, [bootstrap, reset])

  const logout = useCallback(() => { setExpired(false); reset() }, [reset])

  const switchOrg = useCallback((id: string) => {
    setOrgId(id)
    setOrg(id)
    setEpoch((n) => n + 1)
  }, [])

  const refreshOrgs = useCallback(async () => {
    const list = await get<Page<Org>>('/organizations', { per_page: 100 })
    setOrgs(list.items)
  }, [])

  const value = useMemo<AuthValue>(() => ({
    status, me, orgs, orgId, orgEpoch, sessionExpired,
    isPlatformAdmin: me?.user.role === 'platform_admin',
    can: (p) => !!me?.permissions.includes(p),
    login, logout, switchOrg, refreshOrgs,
    clearExpired: () => setExpired(false),
  }), [status, me, orgs, orgId, orgEpoch, sessionExpired, login, logout, switchOrg, refreshOrgs])

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>
}

export function useAuth(): AuthValue {
  const v = useContext(Ctx)
  if (!v) throw new Error('useAuth must be used inside AuthProvider')
  return v
}
