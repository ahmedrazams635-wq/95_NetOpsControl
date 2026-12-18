import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from 'react'
import { ApiError } from '../api/client'
import { titleCase, toneFor, type Tone } from '../lib'
import type { Page } from '../api/types'

export function Badge({ value, tone, label }: { value: string; tone?: Tone; label?: string }) {
  return <span className={`badge badge-${tone ?? toneFor(value)}`}>{label ?? titleCase(value)}</span>
}

type BtnProps = ButtonHTMLAttributes<HTMLButtonElement> & { variant?: 'primary' | 'secondary' | 'danger' | 'ghost'; size?: 'sm' | 'md'; busy?: boolean }
export function Button({ variant = 'secondary', size = 'md', busy, children, disabled, className = '', ...rest }: BtnProps) {
  return (
    <button type="button" className={`btn btn-${variant} btn-${size} ${className}`} disabled={disabled || busy} {...rest}>
      {busy && <span className="spinner spinner-sm" aria-hidden />}
      {children}
    </button>
  )
}

export function Spinner({ label = 'Loading…' }: { label?: string }) {
  return <div className="loading" role="status"><span className="spinner" aria-hidden />{label}</div>
}

export function ErrorBanner({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  if (!error) return null
  const e = error instanceof ApiError ? error : null
  const forbidden = e?.status === 403
  return (
    <div className="banner banner-error" role="alert">
      <div>
        <strong>{forbidden ? 'Access denied' : e?.status === 0 ? 'Connection problem' : 'Something went wrong'}</strong>
        <div>{error instanceof Error ? error.message : 'Unexpected error'}</div>
      </div>
      {onRetry && !forbidden && <Button size="sm" onClick={onRetry}>Retry</Button>}
    </div>
  )
}

export function Empty({ title, hint, action }: { title: string; hint?: string; action?: ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-title">{title}</div>
      {hint && <div className="muted">{hint}</div>}
      {action}
    </div>
  )
}

export function Card({ title, actions, children, className = '' }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`card ${className}`}>
      {(title || actions) && (
        <header className="card-head">
          <h3>{title}</h3>
          <div className="row gap-sm">{actions}</div>
        </header>
      )}
      <div className="card-body">{children}</div>
    </section>
  )
}

export function PageHeader({ title, subtitle, actions }: { title: string; subtitle?: string; actions?: ReactNode }) {
  return (
    <div className="page-head">
      <div>
        <h1>{title}</h1>
        {subtitle && <p className="muted">{subtitle}</p>}
      </div>
      <div className="row gap-sm wrap">{actions}</div>
    </div>
  )
}

export function Stat({ label, value, tone, hint }: { label: string; value: ReactNode; tone?: Tone; hint?: string }) {
  return (
    <div className={`stat ${tone ? `stat-${tone}` : ''}`}>
      <div className="stat-label">{label}</div>
      <div className="stat-value">{value}</div>
      {hint && <div className="stat-hint">{hint}</div>}
    </div>
  )
}

export function Tabs<T extends string>({ tabs, value, onChange }: { tabs: { id: T; label: string }[]; value: T; onChange: (t: T) => void }) {
  return (
    <div className="tabs" role="tablist">
      {tabs.map((t) => (
        <button key={t.id} role="tab" aria-selected={value === t.id} className={`tab ${value === t.id ? 'active' : ''}`} onClick={() => onChange(t.id)} type="button">
          {t.label}
        </button>
      ))}
    </div>
  )
}

export interface Column<T> { key: string; header: string; render: (row: T) => ReactNode; className?: string }

export function DataTable<T>({ columns, rows, rowKey, onRowClick, empty }: { columns: Column<T>[]; rows: T[]; rowKey: (r: T) => string; onRowClick?: (r: T) => void; empty?: ReactNode }) {
  if (rows.length === 0) return <>{empty ?? <Empty title="Nothing to show" />}</>
  return (
    <div className="table-wrap">
      <table className="table">
        <thead>
          <tr>{columns.map((c) => <th key={c.key} className={c.className}>{c.header}</th>)}</tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={rowKey(r)} className={onRowClick ? 'clickable' : ''} onClick={onRowClick ? () => onRowClick(r) : undefined}>
              {columns.map((c) => <td key={c.key} className={c.className} data-label={c.header}>{c.render(r)}</td>)}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

export function Pagination({ page, onPage }: { page: Pick<Page<unknown>, 'page' | 'total' | 'total_pages' | 'per_page'>; onPage: (p: number) => void }) {
  if (page.total_pages <= 1) return page.total > 0 ? <div className="pager muted">{page.total} result{page.total === 1 ? '' : 's'}</div> : null
  return (
    <div className="pager">
      <span className="muted">{page.total} results · page {page.page} of {page.total_pages}</span>
      <div className="row gap-sm">
        <Button size="sm" disabled={page.page <= 1} onClick={() => onPage(page.page - 1)}>Previous</Button>
        <Button size="sm" disabled={page.page >= page.total_pages} onClick={() => onPage(page.page + 1)}>Next</Button>
      </div>
    </div>
  )
}

export function Modal({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose() }
    document.addEventListener('keydown', onKey)
    ref.current?.querySelector<HTMLElement>('input,select,textarea,button')?.focus()
    return () => document.removeEventListener('keydown', onKey)
  }, [onClose])
  return (
    <div className="modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className={`modal ${wide ? 'modal-wide' : ''}`} role="dialog" aria-modal="true" aria-label={title} ref={ref}>
        <header className="modal-head">
          <h2>{title}</h2>
          <button className="icon-btn" onClick={onClose} aria-label="Close" type="button">×</button>
        </header>
        <div className="modal-body">{children}</div>
      </div>
    </div>
  )
}

/** Form field wrapper with label and inline validation message. */
export function Field({ label, error, hint, required, children }: { label: string; error?: string; hint?: string; required?: boolean; children: (id: string) => ReactNode }) {
  const id = useId()
  return (
    <div className={`field ${error ? 'field-error' : ''}`}>
      <label htmlFor={id}>{label}{required && <span className="req"> *</span>}</label>
      {children(id)}
      {error ? <div className="field-msg" role="alert">{error}</div> : hint ? <div className="field-hint">{hint}</div> : null}
    </div>
  )
}

export function TextField({ label, value, onChange, error, hint, required, type = 'text', placeholder, autoComplete, disabled }: { label: string; value: string; onChange: (v: string) => void; error?: string; hint?: string; required?: boolean; type?: string; placeholder?: string; autoComplete?: string; disabled?: boolean }) {
  return (
    <Field label={label} error={error} hint={hint} required={required}>
      {(id) => <input id={id} type={type} value={value} placeholder={placeholder} autoComplete={autoComplete} disabled={disabled} onChange={(e) => onChange(e.target.value)} />}
    </Field>
  )
}

export function TextArea({ label, value, onChange, error, hint, required, rows = 4, mono }: { label: string; value: string; onChange: (v: string) => void; error?: string; hint?: string; required?: boolean; rows?: number; mono?: boolean }) {
  return (
    <Field label={label} error={error} hint={hint} required={required}>
      {(id) => <textarea id={id} rows={rows} className={mono ? 'mono' : ''} value={value} onChange={(e) => onChange(e.target.value)} />}
    </Field>
  )
}

export function SelectField<T extends string>({ label, value, onChange, options, error, hint, required, allowEmpty, emptyLabel = 'Any', disabled }: { label: string; value: T | ''; onChange: (v: T | '') => void; options: readonly (T | { value: T; label: string })[]; error?: string; hint?: string; required?: boolean; allowEmpty?: boolean; emptyLabel?: string; disabled?: boolean }) {
  return (
    <Field label={label} error={error} hint={hint} required={required}>
      {(id) => (
        <select id={id} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value as T | '')}>
          {allowEmpty && <option value="">{emptyLabel}</option>}
          {options.map((o) => {
            const v = typeof o === 'string' ? o : o.value
            const l = typeof o === 'string' ? titleCase(o) : o.label
            return <option key={v} value={v}>{l}</option>
          })}
        </select>
      )}
    </Field>
  )
}

export function FilterBar({ children }: { children: ReactNode }) {
  return <div className="filters">{children}</div>
}

/* ---------- Toasts ---------- */
interface Toast { id: number; kind: 'success' | 'error'; text: string }
const ToastCtx = createContext<{ success: (t: string) => void; error: (t: string) => void } | null>(null)

export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<Toast[]>([])
  const idRef = useRef(0)
  const push = useCallback((kind: Toast['kind'], text: string) => {
    const id = ++idRef.current
    setItems((s) => [...s, { id, kind, text }])
    setTimeout(() => setItems((s) => s.filter((t) => t.id !== id)), kind === 'error' ? 7000 : 4000)
  }, [])
  const api = useMemo(() => ({ success: (t: string) => push('success', t), error: (t: string) => push('error', t) }), [push])
  return (
    <ToastCtx.Provider value={api}>
      {children}
      <div className="toasts" aria-live="polite">
        {items.map((t) => <div key={t.id} className={`toast toast-${t.kind}`} role={t.kind === 'error' ? 'alert' : 'status'}>{t.text}</div>)}
      </div>
    </ToastCtx.Provider>
  )
}

export function useToast() {
  const v = useContext(ToastCtx)
  if (!v) throw new Error('useToast must be used inside ToastProvider')
  return v
}

/** Confirm dialog with optional required text (e.g. rejection comment). */
export function ConfirmDialog({ title, message, confirmLabel = 'Confirm', danger, onConfirm, onClose, input }: { title: string; message?: ReactNode; confirmLabel?: string; danger?: boolean; onConfirm: (text: string) => Promise<void>; onClose: () => void; input?: { label: string; required?: boolean; multiline?: boolean } }) {
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const submit = async () => {
    if (input?.required && !text.trim()) { setErr(`${input.label} is required`); return }
    setBusy(true); setErr(null)
    try { await onConfirm(text.trim()); onClose() } catch (e) { setErr(e instanceof Error ? e.message : 'Failed'); setBusy(false) }
  }
  return (
    <Modal title={title} onClose={onClose}>
      {message && <p>{message}</p>}
      {input && (input.multiline
        ? <TextArea label={input.label} value={text} onChange={setText} required={input.required} rows={3} />
        : <TextField label={input.label} value={text} onChange={setText} required={input.required} />)}
      {err && <div className="banner banner-error" role="alert">{err}</div>}
      <div className="modal-actions">
        <Button onClick={onClose} disabled={busy}>Cancel</Button>
        <Button variant={danger ? 'danger' : 'primary'} busy={busy} onClick={submit}>{confirmLabel}</Button>
      </div>
    </Modal>
  )
}

/** Simple horizontal bar list for count maps. */
export function BarList({ data, order, toneOf }: { data: Record<string, number>; order?: string[]; toneOf?: (k: string) => Tone }) {
  const keys = order ? order.filter((k) => k in data).concat(Object.keys(data).filter((k) => !order.includes(k))) : Object.keys(data)
  const max = Math.max(1, ...keys.map((k) => data[k]))
  if (keys.length === 0) return <div className="muted">No data</div>
  return (
    <div className="bars">
      {keys.map((k) => (
        <div className="bar-row" key={k}>
          <span className="bar-label">{titleCase(k)}</span>
          <div className="bar-track"><div className={`bar-fill bar-${toneOf ? toneOf(k) : toneFor(k)}`} style={{ width: `${(data[k] / max) * 100}%` }} /></div>
          <span className="bar-val">{data[k]}</span>
        </div>
      ))}
    </div>
  )
}

/** Maps API errors to field messages and a general message for forms. */
export function formErrors(e: unknown): { fields: Record<string, string>; general: string | null } {
  if (e instanceof ApiError) {
    const fields = e.fieldErrors
    return { fields, general: Object.keys(fields).length ? null : e.message }
  }
  return { fields: {}, general: e instanceof Error ? e.message : 'Unexpected error' }
}
