// Isolated profile. Never read developer credentials or contact a live project.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import test from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const bin = resolve(
  process.env.CODEY_BIN || fileURLToPath(new URL('../target/release/codey.exe', import.meta.url)),
)
const host = '127.0.0.1'
async function listen(server) {
  server.listen(0, host)
  await once(server, 'listening')
  return 'http://' + host + ':' + server.address().port
}

async function launch(t, url, profile) {
  const home = profile || (await mkdtemp(join(tmpdir(), 'codey-cloud-')))
  const env = { ...process.env, CODEY_HOME: home, NO_PROXY: host, no_proxy: host }
  delete env.CODEY_SUPABASE_URL
  delete env.CODEY_SUPABASE_KEY
  if (url !== undefined) {
    env.CODEY_SUPABASE_URL = url
    env.CODEY_SUPABASE_KEY = 'sb_publishable_mock'
  }
  const reservation = createServer()
  const origin = await listen(reservation)
  await new Promise((done) => reservation.close(done))
  const child = spawn(bin, ['--web', '--port', new URL(origin).port], {
    windowsHide: true,
    env,
  })
  const closed = once(child, 'close')
  const stop = async () => {
    if (child.exitCode === null && !child.killed) child.kill()
    await closed
  }
  t.after(async () => {
    await stop()
    if (!profile) await rm(home, { recursive: true, force: true, maxRetries: 4 })
  })
  for (let i = 0; i < 150; i++) {
    assert.equal(child.exitCode, null, 'App exited during startup')
    const page = await fetch(origin, { signal: AbortSignal.timeout(1200) }).catch(() => null)
    if (!page) {
      await delay(75)
      continue
    }
    const token = (await page.text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)?.[1]
    assert.ok(token, 'Build the release with the embedded UI')
    const rpc = async (op, args = {}, status = 200) => {
      const response = await fetch(origin + '/api', {
        method: 'POST',
        signal: AbortSignal.timeout(12000),
        headers: { origin, 'content-type': 'application/json', 'x-codey': token },
        body: JSON.stringify({ op, ...args }),
      })
      const body = await response.json()
      assert.equal(response.status, status, op + ' ' + (body?.error || 'unexpected result'))
      return body
    }
    return Object.assign(rpc, { stop })
  }
  throw new Error('Timed out starting Codey')
}

test('Offline mode rejects cloud calls and keeps local tasks', async (t) => {
  const rpc = await launch(t, '')
  const data = await rpc('load')
  assert.equal(data.cloudConfigured, false)
  assert.equal(data.cloud, null)
  const item = await rpc('save', { kind: 'tasks', item: { title: 'Offline' }, scope: '' })
  assert.ok((await rpc('load')).tasks.some((row) => row.id === item.id))
  for (const op of ['cloud_signup', 'cloud_login', 'cloud_recover', 'cloud_sync', 'cloud_logout']) {
    const response = await rpc(op, { email: 'offline@example.test', password: 'fixture' }, 400)
    assert.match(response.error, /not configured/)
  }
})

test(
  'Restoring the same Supabase project restores its session after offline use',
  { skip: process.platform !== 'win32' && 'Windows DPAPI required', timeout: 60000 },
  async (t) => {
    const { server, register, errors } = fakeSupabase()
    const url = await listen(server)
    const home = await mkdtemp(join(tmpdir(), 'codey-restore-'))
    const login = register('restore@example.test')
    let rpc
    try {
      const file = join(home, '.env')
      await writeFile(file, 'CODEY_SUPABASE_URL=' + url + '/\nCODEY_SUPABASE_KEY=sb_publishable_mock\n')
      rpc = await launch(t, undefined, home)
      assert.equal((await rpc('load')).cloudConfigured, true)
      const session = await rpc('cloud_login', { email: login.email, password: 'fixture' })
      await rpc('save', { kind: 'tasks', item: { title: 'Account task' }, scope: session.scope })
      await rpc.stop()
      for (const override of ['', 'https://different.example.test']) {
        rpc = await launch(t, override, home)
        const local = await rpc('load')
        assert.equal(local.cloud, null)
        assert.equal(local.cloudConfigured, Boolean(override))
        assert.ok(!local.tasks.some((task) => task.title === 'Account task'))
        await rpc('cloud_logout', { scope: session.scope }, 400)
        await rpc.stop()
      }
      rpc = await launch(t, url, home)
      const restored = await rpc('load')
      assert.equal(restored.cloud.scope, session.scope)
      assert.equal(restored.tasks[0].title, 'Account task')
      assert.deepEqual(errors, [])
    } finally {
      await rpc?.stop()
      server.closeAllConnections()
      server.close()
      await rm(home, { recursive: true, force: true, maxRetries: 4 })
    }
  },
)

function gate() {
  let resolve
  const promise = new Promise((done) => {
    resolve = done
  })
  return { promise, resolve }
}

function fakeSupabase() {
  const users = new Map()
  const errors = []
  function register(email) {
    const user = {
      email,
      id: randomUUID(),
      rows: new Map(),
      requests: [],
      batches: [],
      offsets: [],
      profile: undefined,
      barrier: null,
    }
    users.set(email, user)
    return user
  }
  const server = createServer(async (req, res) => {
    const json = (value, status = 200) =>
      res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value))
    try {
      const url = new URL(req.url, 'http://' + host)
      const q = url.searchParams
      assert.equal(req.headers.apikey, 'sb_publishable_mock')
      let text = ''
      for await (const chunk of req) text += chunk
      const payload = text ? JSON.parse(text) : undefined
      if (url.pathname === '/auth/v1/token') {
        assert.equal(q.get('grant_type'), 'password')
        const { email, id } = users.get(payload.email)
        return json({
          user: { email, id },
          access_token: 'test-' + id,
          refresh_token: 'mock-refresh',
          expires_in: 3600,
        })
      }
      const user = [...users.values()].find((u) => req.headers.authorization === 'Bearer test-' + u.id)
      assert.ok(user, 'Missing or wrong access token')
      if (url.pathname === '/auth/v1/logout') return json({})
      user.requests.push({ method: req.method, path: req.url, payload })
      if (req.method !== 'POST') assert.equal(q.get('user_id'), 'eq.' + user.id)
      if (req.method === 'GET' && user.barrier) {
        const { entered, release } = user.barrier
        user.barrier = null
        entered.resolve()
        await release.promise
      }
      if (url.pathname === '/rest/v1/user_profiles') {
        if (req.method === 'GET') return json(user.profile ? [user.profile] : [])
        assert.equal(payload.user_id, user.id)
        if (req.method === 'PATCH') assert.equal(q.get('updated_at'), 'eq.' + user.profile.updated_at)
        user.profile = payload
        return json([payload])
      }
      assert.equal(url.pathname, '/rest/v1/user_tasks')
      if (req.method === 'GET') {
        assert.equal(q.get('order'), 'id.asc')
        assert.match(req.headers.prefer, /count=exact/)
        // Simulate a project whose row cap is smaller than Codey's requested page.
        const start = Number(q.get('offset'))
        user.offsets.push(start)
        const limit = Math.min(373, Number(q.get('limit')))
        const rows = [...user.rows.keys()]
          .sort()
          .slice(start, start + limit)
          .map((id) => user.rows.get(id))
        const end = rows.length ? start + '-' + (start + rows.length - 1) : '*'
        res.setHeader('Content-Range', end + '/' + user.rows.size)
        return json(rows, start + rows.length < user.rows.size ? 206 : 200)
      }
      assert.match(req.headers.prefer, /return=representation/)
      if (req.method === 'PATCH') {
        assert.equal(payload.user_id, user.id)
        assert.equal(q.get('id'), 'eq.' + payload.id)
        const previous = user.rows.get(payload.id)
        assert.ok(previous)
        if (user.race === payload.id) {
          previous.title = 'New remote edit'
          previous.updated_ms = Date.now() + 60000
          user.race = null
        }
        if (q.get('updated_ms') !== 'eq.' + previous.updated_ms) return json([])
        user.rows.set(payload.id, payload)
        return json([payload])
      }
      assert.equal(req.method, 'POST')
      assert.equal(q.get('on_conflict'), 'user_id,id')
      assert.match(req.headers.prefer, /resolution=ignore-duplicates/)
      assert.ok(Array.isArray(payload) && payload.length > 0 && payload.length <= 200)
      const keys = Object.keys(payload[0]).sort()
      const inserted = []
      for (const row of payload) {
        assert.equal(row.user_id, user.id)
        assert.deepEqual(Object.keys(row).sort(), keys, 'PostgREST bulk rows must have equal keys')
        if (user.rows.has(row.id)) continue
        user.rows.set(row.id, row)
        inserted.push(row)
      }
      user.batches.push(inserted)
      return json(inserted, 201)
    } catch (e) {
      errors.push(e)
      json({}, 500)
    }
  })
  return { server, register, errors }
}

test(
  'Supabase profiles, consent, conditional sync and stale responses',
  {
    skip: process.platform !== 'win32' && 'Windows DPAPI required',
    timeout: 60000,
  },
  async (t) => {
    const { server, register, errors } = fakeSupabase()
    const url = await listen(server)
    t.after(() => {
      server.closeAllConnections()
      server.close()
      assert.deepEqual(errors, [])
    })
    const a = register('a@example.test')
    const b = register('b@example.test')
    const rpc = await launch(t, url)
    const login = (user) => rpc('cloud_login', { email: user.email, password: 'fixture-only' })
    const lease = ({ scope, revision }) => ({ scope, revision })
    const enable = (session) =>
      rpc('cloud_prefs', { ...lease(session), syncTasks: true, syncSettings: true })
    const save = (kind, item, scope = '') => rpc('save', { kind, item, scope })
    const offline = await save('tasks', { title: 'Offline only', note: 'private offline' })
    const config = {
      id: 'main',
      root: '',
      approvalPolicy: 'strict',
      disabled: ['run_command'],
      loadProjectRules: false,
      rememberDrafts: true,
      instructions: 'Local instructions',
    }
    await save('settings', config)
    const draft = await save('drafts', { text: 'Not sent', queue: [{ input: 'pending' }], files: [] })
    let session = await login(a)
    assert.equal(session.syncTasks, false)
    assert.equal(session.syncSettings, false)
    assert.equal(JSON.stringify(session).includes('mock-refresh'), false)
    assert.deepEqual((await rpc('load')).tasks, [])
    assert.equal((await rpc('load')).settings.instructions, undefined)
    await rpc('cloud_sync', lease(session))
    assert.equal(a.requests.length, 0)
    await rpc('cloud_import', { ...lease(session) }, 400)
    const copy = await rpc('cloud_import', { ...lease(session), tasks: true })
    assert.equal(copy.imported, 1)
    assert.deepEqual(
      (await rpc('load')).tasks.map((v) => v.id),
      [offline.id],
    )
    const again = await rpc('cloud_import', { ...lease(copy.cloud), tasks: true, settings: true })
    assert.equal(again.imported, 0)
    assert.equal((await rpc('load')).settings.instructions, config.instructions)
    assert.equal(a.requests.length, 0)
    session = await enable(again.cloud)
    await rpc('cloud_sync', lease(again.cloud), 400)
    const todo = await save('tasks', { title: 'A personal task', note: 'private A' }, session.scope)
    const removed = await save(
      'tasks',
      { title: 'Delete before sync', note: 'do not upload' },
      session.scope,
    )
    await rpc('delete', { scope: session.scope, kind: 'tasks', id: removed.id })
    await rpc('cloud_sync', lease(session))
    assert.deepEqual(
      a.batches.map((batch) => batch.length),
      [3],
    )
    assert.equal(a.rows.get(removed.id).deleted, true)
    assert.equal(a.rows.get(removed.id).note, '')
    assert.equal(a.rows.get(todo.id).note, 'private A')
    assert.equal(a.profile.settings.instructions, config.instructions)
    for (const key of [
      'approvalPolicy',
      'disabled',
      'rememberDrafts',
      'loadProjectRules',
      'root',
      'active',
      'subagents',
    ])
      assert.ok(!(key in a.profile.settings))
    a.profile.settings = {
      _updated: Date.now() + 30000,
      approvalPolicy: 'auto_edit',
      disabled: [],
      rememberDrafts: false,
      loadProjectRules: true,
      tone: 'concise',
    }
    await rpc('cloud_sync', lease(session))
    const after = await rpc('load')
    assert.equal(after.settings.tone, 'concise')
    for (const key of ['approvalPolicy', 'disabled', 'rememberDrafts', 'loadProjectRules'])
      assert.deepEqual(after.settings[key], config[key])
    assert.deepEqual(after.drafts, [draft])
    session = await rpc('cloud_prefs', { ...lease(session), displayName: 'Updated name' })
    await rpc('cloud_sync', lease(session))
    assert.equal(a.profile.display_name, 'Updated name', 'Rename survives different device clocks')
    await rpc('cloud_logout', lease(session))
    assert.equal((await rpc('load')).settings.instructions, config.instructions)
    assert.ok(!(await rpc('load')).tasks.some((v) => v.id === todo.id))

    let other = await login(b)
    assert.equal(other.syncTasks, false)
    assert.equal(other.syncSettings, false)
    assert.deepEqual((await rpc('load')).tasks, [])
    await rpc('save', { scope: session.scope, kind: 'tasks', item: todo }, 400)
    await rpc('delete', { scope: session.scope, kind: 'tasks', id: todo.id }, 400)
    await rpc('cloud_logout', lease(session), 400)
    await rpc('cloud_sync', lease(other))
    assert.equal(b.requests.length, 0)
    other = await enable(other)
    await rpc('cloud_sync', lease(other))
    assert.equal(b.rows.size, 0)
    assert.equal(b.profile.settings.instructions, undefined)

    // A newer row on the final page must not be mistaken for a new local task.
    const last = 'ffffffff-ffff-4fff-bfff-ffffffffffff'
    await save('tasks', { id: last, title: 'Old' }, other.scope)
    for (let i = 0; i < 1001; i++) {
      const id = '00000000-0000-4000-8000-' + String(i).padStart(12, '0')
      b.rows.set(id, { id, user_id: b.id, updated_ms: 1, deleted: false, title: 'B ' + i })
    }
    b.rows.set(last, {
      id: last,
      user_id: b.id,
      updated_ms: Date.now() + 10000,
      deleted: false,
      title: 'Newest on last page',
    })
    b.offsets = []
    const merged = await rpc('cloud_sync', lease(other))
    assert.equal(merged.tasks.length, 1002)
    assert.deepEqual(b.offsets, [0, 373, 746])
    assert.equal(merged.tasks.find((row) => row.id === last).title, 'Newest on last page')
    assert.equal(b.batches.length, 0)
    const edit = merged.tasks.find((row) => row.id !== last)
    await save('tasks', { ...edit, title: 'Edit from this device' }, other.scope)
    b.race = edit.id
    await rpc('cloud_sync', lease(other), 400)
    assert.equal(b.rows.get(edit.id).title, 'New remote edit')
    const remote = await rpc('cloud_sync', lease(other))
    assert.equal(remote.tasks.find((row) => row.id === edit.id).title, 'New remote edit')

    async function invalidate(action) {
      const entered = gate(),
        release = gate()
      b.barrier = { entered, release }
      const work = rpc('cloud_sync', lease(other), 400)
      try {
        await Promise.race([
          entered.promise,
          work.then(() => assert.fail('No request before invalidation')),
        ])
        await action()
      } finally {
        release.resolve()
      }
      await work
    }
    await invalidate(async () => {
      other = await rpc('cloud_prefs', { ...lease(other), syncSettings: false })
    })
    assert.equal((await rpc('load')).cloud.syncSettings, false)
    await invalidate(async () => {
      await rpc('cloud_logout', lease(other))
    })
    assert.equal((await rpc('load')).cloud, null)
    const resumed = await login(a)
    assert.notEqual(resumed.scope, session.scope)
    assert.equal(resumed.syncTasks, true)
    assert.equal(resumed.syncSettings, true)
    assert.equal((await rpc('load')).tasks.length, 2)
    await rpc('cloud_sync', lease(session), 400)
    assert.doesNotMatch(JSON.stringify(b.requests), /private A|private offline|Local instructions/)
  },
)
