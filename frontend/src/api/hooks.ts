import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError, get, type Query } from './client'
import type { Page } from './types'

export interface FetchState<T> {
  data: T | null
  error: ApiError | null
  loading: boolean
  reload: () => void
}

/**
 * Loads data with an async function. Re-runs when `deps` change or `reload()` is called.
 * `pollMs` enables background polling that pauses while the tab is hidden.
 */
export function useFetch<T>(fn: (signal: AbortSignal) => Promise<T>, deps: unknown[], pollMs?: number): FetchState<T> {
  const [data, setData] = useState<T | null>(null)
  const [error, setError] = useState<ApiError | null>(null)
  const [loading, setLoading] = useState(true)
  const [tick, setTick] = useState(0)
  const fnRef = useRef(fn)
  fnRef.current = fn

  useEffect(() => {
    const ctrl = new AbortController()
    const run = async (silent: boolean) => {
      if (!silent) setLoading(true)
      try {
        const res = await fnRef.current(ctrl.signal)
        if (ctrl.signal.aborted) return
        setData(res)
        setError(null)
      } catch (e) {
        if (ctrl.signal.aborted) return
        setError(e instanceof ApiError ? e : new ApiError(0, 'error', e instanceof Error ? e.message : 'Unexpected error'))
      } finally {
        if (!ctrl.signal.aborted) setLoading(false)
      }
    }
    void run(false)
    let timer: ReturnType<typeof setInterval> | undefined
    if (pollMs) {
      timer = setInterval(() => { if (document.visibilityState === 'visible') void run(true) }, pollMs)
    }
    return () => { ctrl.abort(); if (timer) clearInterval(timer) }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick, pollMs])

  const reload = useCallback(() => setTick((t) => t + 1), [])
  return { data, error, loading, reload }
}

export function useDebounced<T>(value: T, ms = 300): T {
  const [v, setV] = useState(value)
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms)
    return () => clearTimeout(t)
  }, [value, ms])
  return v
}

export function usePagedList<T>(path: string, filters: Query, perPage = 15, pollMs?: number) {
  const [pageNo, setPageNo] = useState(1)
  const key = JSON.stringify(filters)
  const prevKey = useRef(key)
  useEffect(() => {
    if (prevKey.current !== key) { prevKey.current = key; setPageNo(1) }
  }, [key])
  const state = useFetch<Page<T>>((signal) => get<Page<T>>(path, { ...filters, page: pageNo, per_page: perPage }, signal), [path, key, pageNo, perPage], pollMs)
  return { ...state, pageNo, setPageNo }
}
