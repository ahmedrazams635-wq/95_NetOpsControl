import { useState, type FormEvent } from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router-dom'
import { useAuth } from '../auth/AuthContext'
import { Button, TextField } from '../components/ui'

export default function Login() {
  const { login, status, sessionExpired, clearExpired } = useAuth()
  const nav = useNavigate()
  const loc = useLocation()
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const from = (loc.state as { from?: string } | null)?.from ?? '/'

  if (status === 'authed') return <Navigate to={from} replace />

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (!email.trim() || !password) { setError('Enter your email and password.'); return }
    setBusy(true); setError(null); clearExpired()
    try {
      await login(email.trim(), password)
      nav(from, { replace: true })
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Sign-in failed')
      setBusy(false)
    }
  }

  return (
    <div className="login-wrap">
      <form className="login-card" onSubmit={submit} noValidate>
        <h1>NetOps Control</h1>
        <p className="muted">Network infrastructure operations &amp; change management</p>
        {sessionExpired && <div className="banner banner-warn" role="alert">Your session expired. Please sign in again.</div>}
        {error && <div className="banner banner-error" role="alert">{error}</div>}
        <TextField label="Email" type="email" value={email} onChange={setEmail} autoComplete="username" required />
        <TextField label="Password" type="password" value={password} onChange={setPassword} autoComplete="current-password" required />
        <Button type="submit" variant="primary" busy={busy} style={{ width: '100%', justifyContent: 'center' }}>Sign in</Button>
      </form>
    </div>
  )
}
