import { useState } from 'react'
import { NavLink, Outlet, useLocation } from 'react-router-dom'
import { useAuth } from '../auth/AuthContext'
import type { Permission } from '../api/types'
import { Button } from './ui'
import { titleCase } from '../lib'

interface NavItem { to: string; label: string; perm?: Permission; platformOnly?: boolean }
interface NavSection { title: string; items: NavItem[] }

export const NAV: NavSection[] = [
  { title: 'Overview', items: [{ to: '/', label: 'Dashboard' }, { to: '/reports', label: 'Reports & analytics' }] },
  { title: 'Infrastructure', items: [{ to: '/sites', label: 'Sites' }, { to: '/devices', label: 'Devices' }, { to: '/topology', label: 'Topology' }, { to: '/documents', label: 'Documentation' }] },
  { title: 'Change management', items: [{ to: '/changes', label: 'Change requests' }, { to: '/maintenance', label: 'Maintenance windows' }] },
  { title: 'Operations', items: [{ to: '/incidents', label: 'Incidents' }, { to: '/alerts', label: 'Alerts & rules' }, { to: '/events', label: 'Event history' }] },
  { title: 'Administration', items: [{ to: '/audit', label: 'Audit log', perm: 'read_audit' }, { to: '/users', label: 'Users', perm: 'manage_users' }, { to: '/organizations', label: 'Organizations', perm: 'manage_organizations' }, { to: '/account', label: 'My account' }] },
]

export function Layout() {
  const { me, logout, can, isPlatformAdmin, orgs, orgId, switchOrg } = useAuth()
  const [open, setOpen] = useState(false)
  const loc = useLocation()
  const noOrg = isPlatformAdmin && !orgId

  return (
    <div className="shell">
      <aside className={`sidebar ${open ? 'open' : ''}`} aria-label="Primary navigation">
        <div className="brand"><span className="brand-mark">N</span> NetOps Control</div>
        <nav className="nav" onClick={() => setOpen(false)}>
          {NAV.map((sec) => {
            const items = sec.items.filter((i) => !i.perm || can(i.perm))
            if (items.length === 0) return null
            return (
              <div key={sec.title}>
                <div className="nav-group">{sec.title}</div>
                {items.map((i) => <NavLink key={i.to} to={i.to} end={i.to === '/'}>{i.label}</NavLink>)}
              </div>
            )
          })}
        </nav>
      </aside>
      <div className="main">
        <header className="topbar">
          <div className="row gap-sm">
            <Button className="menu-btn" variant="ghost" aria-label="Toggle navigation" onClick={() => setOpen((o) => !o)}>☰</Button>
            {isPlatformAdmin && (
              <div className="row gap-sm">
                <label htmlFor="org-switch" className="muted">Organization</label>
                <select id="org-switch" value={orgId ?? ''} onChange={(e) => switchOrg(e.target.value)} style={{ width: 'auto', minWidth: 200 }}>
                  {orgs.length === 0 && <option value="">No organizations</option>}
                  {orgs.map((o) => <option key={o.id} value={o.id}>{o.name}{o.is_active ? '' : ' (inactive)'}</option>)}
                </select>
              </div>
            )}
          </div>
          <div className="row gap">
            <div className="user-chip">
              <div>{me?.user.full_name}</div>
              <small>{titleCase(me?.user.role)}</small>
            </div>
            <Button size="sm" onClick={logout}>Sign out</Button>
          </div>
        </header>
        <main className="content" key={`${loc.pathname === '/' ? 'home' : 'page'}-${orgId ?? 'none'}`}>
          {noOrg && loc.pathname !== '/organizations' && loc.pathname !== '/account'
            ? <div className="banner banner-warn">Create or select an organization to use organization-scoped screens.</div>
            : <Outlet />}
        </main>
      </div>
    </div>
  )
}
