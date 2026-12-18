import { describe, expect, it } from 'vitest'
import { layout } from './Topology'

describe('topology layout', () => {
  const nodes = ['a', 'b', 'c', 'd'].map((id) => ({ id }))
  const edges = [{ source: 'a', target: 'b' }, { source: 'b', target: 'c' }, { source: 'c', target: 'd' }]
  it('positions every node inside the canvas', () => {
    const pos = layout(nodes, edges)
    for (const n of nodes) {
      expect(pos[n.id].x).toBeGreaterThanOrEqual(30)
      expect(pos[n.id].x).toBeLessThanOrEqual(870)
      expect(pos[n.id].y).toBeGreaterThanOrEqual(30)
      expect(pos[n.id].y).toBeLessThanOrEqual(530)
    }
  })
  it('is deterministic', () => {
    expect(layout(nodes, edges)).toEqual(layout(nodes, edges))
  })
  it('keeps connected nodes closer than unconnected ones', () => {
    const pos = layout(nodes, edges)
    const dist = (a: string, b: string) => Math.hypot(pos[a].x - pos[b].x, pos[a].y - pos[b].y)
    expect(dist('a', 'b')).toBeLessThan(dist('a', 'd') + 1)
  })
  it('handles an empty graph', () => {
    expect(layout([], [])).toEqual({})
  })
})
