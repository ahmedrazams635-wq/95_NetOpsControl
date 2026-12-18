import { Navigate, Route, Routes, useLocation } from 'react-router-dom'
import type { ReactElement } from 'react'
import { useAuth } from './auth/AuthContext'
import { Layout } from './components/Layout'
import { Spinner, Empty } from './components/ui'
import type { Permission } from './api/types'
import Login from './pages/Login'
import Dashboard from './pages/Dashboard'
import Sites from './pages/Sites'
import Devices from './pages/Devices'
import DeviceDetail from './pages/DeviceDetail'
import Topology from './pages/Topology'
import Changes from './pages/Changes'
import ChangeDetail from './pages/ChangeDetail'
import Maintenance from './pages/Maintenance'
import Incidents from './pages/Incidents'
import IncidentDetail from './pages/IncidentDetail'
import Alerts from './pages/Alerts'
import Events from './pages/Events'
import Documents from './pages/Documents'
import Audit from './pages/Audit'
import Reports from './pages/Reports'
import Users from './pages/Users'
import Organizations from './pages/Organizations'
import Account from './pages/Account'

export function RequireAuth({ children }: { children: ReactElement }) {
  const { status } = useAuth()
  const loc = useLocation()
  if (status === 'loading') return <Spinner label="Restoring session…" />
  if (status === 'anon') return <Navigate to="/login" replace state={{ from: loc.pathname + loc.search }} />
  return children
}

export function RequirePermission({ perm, children }: { perm: Permission; children: ReactElement }) {
  const { can } = useAuth()
  if (!can(perm)) return <Empty title="Access denied" hint="Your role does not have permission to view this page." />
  return children
}

export default function App() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route element={<RequireAuth><Layout /></RequireAuth>}>
        <Route index element={<Dashboard />} />
        <Route path="sites" element={<Sites />} />
        <Route path="devices" element={<Devices />} />
        <Route path="devices/:id" element={<DeviceDetail />} />
        <Route path="topology" element={<Topology />} />
        <Route path="changes" element={<Changes />} />
        <Route path="changes/:id" element={<ChangeDetail />} />
        <Route path="maintenance" element={<Maintenance />} />
        <Route path="incidents" element={<Incidents />} />
        <Route path="incidents/:id" element={<IncidentDetail />} />
        <Route path="alerts" element={<Alerts />} />
        <Route path="events" element={<Events />} />
        <Route path="documents" element={<Documents />} />
        <Route path="reports" element={<Reports />} />
        <Route path="audit" element={<RequirePermission perm="read_audit"><Audit /></RequirePermission>} />
        <Route path="users" element={<RequirePermission perm="manage_users"><Users /></RequirePermission>} />
        <Route path="organizations" element={<RequirePermission perm="manage_organizations"><Organizations /></RequirePermission>} />
        <Route path="account" element={<Account />} />
        <Route path="*" element={<Empty title="Page not found" />} />
      </Route>
    </Routes>
  )
}
