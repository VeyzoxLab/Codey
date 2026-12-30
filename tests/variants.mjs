import assert from 'node:assert/strict'
import test from 'node:test'
import { buildPlan } from '../scripts/variant.mjs'

const ambient = Object.freeze({
  CODEY_HOME: 'shared',
  CODEY_BUILD_SUPABASE_KEY: 'unwanted',
  codey_supabase_url: 'unwanted',
  CARGO_TARGET_DIR: 'shared',
})
const fixture = () =>
  'CODEY_SUPABASE_URL=https://example.invalid/\nCODEY_SUPABASE_KEY=sb_publishable_fixture'
for (const mode of ['dev', 'desktop', 'release', 'check']) {
  test('isolated build variants for ' + mode, () => {
    const a = buildPlan('community', mode, ambient, () => assert.fail('Community read deployment file'))
    const b = buildPlan('official', mode, ambient, fixture)
    assert.ok(!Object.keys(a.env).some((k) => /supabase/i.test(k)))
    assert.equal(b.env.CODEY_BUILD_SUPABASE_URL, 'https://example.invalid')
    assert.equal(b.env.CODEY_BUILD_SUPABASE_KEY, 'sb_publishable_fixture')
    assert.notEqual(a.env.CODEY_HOME, b.env.CODEY_HOME)
    assert.notEqual(a.env.CARGO_TARGET_DIR, b.env.CARGO_TARGET_DIR)
    assert.notEqual(a.dist, b.dist)
    assert.ok(!a.args.includes('--features'))
    assert.ok(b.args.includes('--features'))
    if (mode === 'dev') assert.deepEqual([a.args.at(-1), b.args.at(-1)], ['4180', '4181'])
    for (const plan of [a, b]) assert.equal(plan.args.includes('--release'), mode === 'release')
  })
}
test('Official rejects incomplete or privileged configuration', () => {
  for (const data of [
    '',
    fixture().replace('sb_publishable_', 'sb_secret_'),
    fixture().replace('https:', 'http:'),
  ]) {
    assert.throws(() => buildPlan('official', 'release', {}, () => data), /publishable key/)
  }
})
