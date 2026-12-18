import { describe, expect, it } from 'vitest'
import { csvOrNull, isoToLocalInput, localInputToIso, relTime, titleCase, toneFor } from './lib'

describe('lib helpers', () => {
  it('title-cases snake_case values', () => {
    expect(titleCase('pending_approval')).toBe('Pending Approval')
    expect(titleCase(null)).toBe('—')
  })
  it('maps statuses to tones', () => {
    expect(toneFor('offline')).toBe('bad')
    expect(toneFor('active')).toBe('good')
    expect(toneFor('whatever')).toBe('neutral')
  })
  it('formats relative times in both directions', () => {
    const now = Date.parse('2026-12-14T12:00:00Z')
    expect(relTime('2026-12-14T11:55:00Z', now)).toBe('5m ago')
    expect(relTime('2026-12-14T14:00:00Z', now)).toBe('in 2h')
    expect(relTime(null)).toBe('—')
  })
  it('round-trips local datetime input values', () => {
    const iso = '2026-12-20T09:30:00.000Z'
    expect(localInputToIso(isoToLocalInput(iso))).toBe(iso)
  })
  it('normalises blank strings to null', () => {
    expect(csvOrNull('  ')).toBeNull()
    expect(csvOrNull(' a ')).toBe('a')
  })
})
