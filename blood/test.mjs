import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { loadBlood, loadPriority } from '../public/priority.js'

test('Blood and JS agree on every priority, deadline and completion state', async (t) => {
  const uri = new URL('../public/priority.wasm', import.meta.url)
  const bytes = await readFile(uri)
  const binary = new WebAssembly.Module(bytes)
  assert.deepEqual(WebAssembly.Module.imports(binary), [])
  const { exports } = new WebAssembly.Instance(binary)
  exports.__wasm_call_ctors?.()
  const fetch = t.mock.method(globalThis, 'fetch', async (url) => {
    assert.equal(url.href, uri.href)
    return new Response(bytes)
  })
  const loaded = await loadPriority()
  const engine = await loadBlood()
  fetch.mock.mockImplementation(async () => {
    throw new Error('offline')
  })
  const offline = await loadPriority()
  const offlineEngine = await loadBlood()
  assert.notEqual(loaded, offline)
  assert.equal(engine.wasm, true)
  assert.equal(offlineEngine.wasm, false)

  for (const level of [0, 1, 2]) {
    for (let days = -365; days <= 366; days++) {
      for (const done of [0, 1]) {
        const expected = exports.rank_task(level, days, done)
        assert.equal(loaded(level, days, done), expected)
        assert.equal(offline(level, days, done), expected)
        if (done) assert.equal(expected, -1)
      }
    }
  }

  // Verify score_match parity when exported by Blood WASM
  if (typeof exports.score_match === 'function') {
    for (const qlen of [0, 1, 4, 12]) {
      for (const tlen of [0, 4, 16, 80, 220]) {
        for (const exact of [0, 1]) {
          for (const prefix of [0, 1]) {
            for (const boundary of [0, 1]) {
              for (const pos of [-1, 0, 5, 40, 150]) {
                const expected = exports.score_match(qlen, tlen, exact, prefix, boundary, pos)
                assert.equal(engine.score_match(qlen, tlen, exact, prefix, boundary, pos), expected)
                assert.equal(
                  offlineEngine.score_match(qlen, tlen, exact, prefix, boundary, pos),
                  expected,
                )
              }
            }
          }
        }
      }
    }
  }

  // Verify context_health parity when exported by Blood WASM
  if (typeof exports.context_health === 'function') {
    for (const [ub, mb, mc, mm] of [
      [0, 20_000_000, 0, 40],
      [5_000_000, 20_000_000, 2, 40],
      [10_000_000, 20_000_000, 10, 40],
      [18_500_000, 20_000_000, 38, 40],
      [25_000_000, 20_000_000, 50, 40],
      [-100, 1000, -1, 10],
      [500, 1000, 0, 0],
    ]) {
      const expected = exports.context_health(ub, mb, mc, mm)
      assert.equal(engine.context_health(ub, mb, mc, mm), expected)
      assert.equal(offlineEngine.context_health(ub, mb, mc, mm), expected)
    }
  }
})
