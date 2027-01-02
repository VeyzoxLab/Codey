// Exercise the local vault RPC and secret injection through the release binary.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { access, mkdir, mkdtemp, realpath, rm } from 'node:fs/promises'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { Readable } from 'node:stream'
import test from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const exe = process.platform === 'win32' ? 'codey.exe' : 'codey'
const bin = resolve(
  process.env.CODEY_BIN || fileURLToPath(new URL('../target/release/' + exe, import.meta.url)),
)
const host = '127.0.0.1'
const windows = process.platform === 'win32'

async function launch(home) {
  const socket = createServer().listen(0, host)
  await once(socket, 'listening')
  const port = socket.address().port
  await new Promise((resolve) => socket.close(resolve))
  const origin = 'http://' + host + ':' + port
  const child = spawn(bin, ['--web', '--port', String(port)], {
    stdio: ['ignore', 'ignore', 'inherit'],
    env: { ...process.env, CODEY_HOME: home, NO_PROXY: host, no_proxy: host },
    windowsHide: true,
  })
  const closed = once(child, 'close')
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill()
    await closed
  }
  try {
    for (let n = 0; n < 150; n++) {
      assert.equal(child.exitCode, null, 'Codey exited before serving the UI')
      const page = await fetch(origin, { signal: AbortSignal.timeout(1000) }).catch(() => null)
      if (!page) {
        await delay(75)
        continue
      }
      const token = (await page.text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)?.[1]
      assert.match(token || '', /^[a-f0-9-]{36}$/)
      const post = (body) =>
        fetch(origin + '/api', {
          method: 'POST',
          body: JSON.stringify(body),
          signal: AbortSignal.timeout(30000),
          headers: { origin, 'content-type': 'application/json', 'x-codey': token },
        })
      const rpc = async (op, data = {}, expected = 200) => {
        const response = await post({ op, ...data })
        const result = await response.json()
        assert.equal(
          response.status,
          expected,
          op + ' returned ' + response.status + ' ' + (result.error || ''),
        )
        if (expected !== 200) assert.ok(result.error)
        return result
      }
      assert.equal((await rpc('load')).home, home)
      return { post, rpc, stop }
    }
    throw new Error('Timed out launching Codey')
  } catch (error) {
    await stop()
    throw error
  }
}

test('Local vault scopes, hidden values, injection and redaction', { timeout: 120000 }, async (t) => {
  await access(bin)
  const tmp = await realpath(tmpdir())
  const directory = await mkdtemp(join(tmp, 'codey-vault-'))
  const home = join(directory, 'profile')
  const root = join(directory, 'project')
  let app
  t.after(async () => {
    await app?.stop()
    const target = await realpath(directory)
    assert.equal(dirname(target), tmp)
    assert.ok(basename(target).startsWith('codey-vault-'))
    await rm(target, { recursive: true, maxRetries: 5 })
  })
  await mkdir(root)
  app = await launch(home)
  await app.rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, disabled: [], approvalPolicy: 'auto_review' },
  })
  const project = await app.rpc('save', {
    kind: 'projects',
    item: { name: 'Vault Project', root },
  })
  const threadA = await app.rpc('save', {
    kind: 'threads',
    item: { title: 'Vault A', projectId: project.id, messages: [] },
  })
  const threadB = await app.rpc('save', {
    kind: 'threads',
    item: { title: 'Vault B', projectId: project.id, messages: [] },
  })
  const solo = await app.rpc('save', {
    kind: 'threads',
    item: { title: 'Vault Solo', root, messages: [] },
  })
  const secrets = [
    'project-s3cr3t-value',
    'thread-s3cr3t-value',
    'thread-only-secret',
    'project-only-secret',
  ]
  const save = (thread, item, expected = 200) => app.rpc('vault_save', { thread, item }, expected)
  const list = (thread) => app.rpc('vault_list', { thread })

  await save(threadA.id, {
    name: 'API_KEY',
    scope: 'project',
    value: 'project-s3cr3t-value',
    note: 'project key',
  })
  await save(threadA.id, {
    name: 'API_KEY',
    scope: 'thread',
    value: 'thread-s3cr3t-value',
    note: 'thread key',
  })
  await save(threadA.id, {
    name: 'THREAD_ONLY',
    scope: 'thread',
    value: 'thread-only-secret',
  })
  await save(threadA.id, {
    name: 'PROJECT_KEY',
    scope: 'project',
    value: 'project-only-secret',
  })
  await save(threadA.id, { name: 'PATH', scope: 'thread', value: 'project-s3cr3t-value' }, 400)
  await save(threadA.id, { name: 'SHORT', scope: 'thread', value: 'abc' }, 400)
  await save(threadA.id, { name: 'EMPTY', scope: 'thread' }, 400)

  const first = await list(threadA.id)
  const firstText = JSON.stringify(first)
  for (const secret of secrets) assert.ok(!firstText.includes(secret), 'secret leaked in list')
  assert.equal(first.entries.length, 4)
  assert.ok(first.entries.some((entry) => entry.name === 'PROJECT_KEY' && entry.scope === 'project'))
  assert.ok(
    first.entries.some(
      (entry) => entry.name === 'API_KEY' && entry.scope === 'project' && entry.note === 'project key',
    ),
  )
  assert.ok(
    first.entries.some(
      (entry) => entry.name === 'API_KEY' && entry.scope === 'thread' && entry.note === 'thread key',
    ),
  )
  const other = await list(threadB.id)
  assert.deepEqual(other.entries.map((entry) => entry.name).sort(), ['API_KEY', 'PROJECT_KEY'])
  assert.ok(!JSON.stringify(other).includes('thread-only-secret'))
  assert.deepEqual((await list(solo.id)).entries, [])

  const threadEntry = first.entries.find((entry) => entry.name === 'API_KEY' && entry.scope === 'thread')
  await app.rpc('vault_delete', { thread: threadB.id, id: threadEntry.id }, 400)
  await app.rpc('vault_delete', { thread: threadA.id, id: threadEntry.id })
  const afterDelete = await list(threadA.id)
  assert.equal(afterDelete.entries.length, 3)
  assert.ok(!afterDelete.entries.some((entry) => entry.name === 'API_KEY' && entry.scope === 'thread'))
  await save(threadA.id, {
    name: 'API_KEY',
    scope: 'project',
    note: 'updated note',
  })
  const updated = await list(threadA.id)
  assert.equal(updated.entries.length, 3)
  assert.ok(
    updated.entries.some(
      (entry) => entry.name === 'API_KEY' && entry.scope === 'project' && entry.note === 'updated note',
    ),
  )

  await save(threadA.id, {
    name: 'API_KEY',
    scope: 'thread',
    value: 'thread-s3cr3t-value',
    note: 'thread key',
  })
  const scope = { thread: threadA.id, root }
  const leakCommand = windows
    ? 'Write-Output ("vault=" + $env:API_KEY + "|" + $env:THREAD_ONLY + "|" + $env:PROJECT_KEY)'
    : 'printf "vault=%s|%s|%s" "$API_KEY" "$THREAD_ONLY" "$PROJECT_KEY"'
  const script = [
    'const listed = await codemode.call("vault_list", {})',
    `const injected = await codemode.call("vault_inject", ${JSON.stringify({
      command: leakCommand,
      vault: ['API_KEY', 'THREAD_ONLY', 'PROJECT_KEY'],
    })})`,
    `const viaRun = await codemode.call("run_command", ${JSON.stringify({
      command: leakCommand,
      vault: ['API_KEY', 'THREAD_ONLY', 'PROJECT_KEY'],
    })})`,
    'return { listed, injected, viaRun }',
  ].join('\n')
  const response = await app.post({
    op: 'run',
    mode: 'agent',
    activity: true,
    ...scope,
    script,
  })
  assert.match(response.headers.get('content-type') || '', /application\/x-ndjson/)
  const events = []
  const approvals = []
  const stream = createInterface({ input: Readable.fromWeb(response.body), crlfDelay: Infinity })
  for await (const line of stream) {
    const event = JSON.parse(line)
    events.push(event)
    const serialized = JSON.stringify(event)
    for (const secret of secrets) {
      assert.ok(!serialized.includes(secret), `${event.event} event leaked a vault secret`)
    }
    if (event.event === 'approval') {
      approvals.push(event)
      assert.ok(
        ['vault_inject', 'run_command'].includes(event.name),
        'unexpected approval ' + event.name,
      )
      assert.ok(Array.isArray(event.args.vault))
      assert.match(event.reason || '', /Vault secret injection requires approval/)
      await app.rpc('approve', { id: event.id, allow: true })
    }
  }
  assert.equal(events.at(-1)?.event, 'end')
  assert.equal(events.filter((event) => event.event === 'error').length, 0)
  assert.deepEqual(
    approvals.map((event) => event.name),
    ['vault_inject', 'run_command'],
    'auto_review must still ask before injecting vault secrets',
  )
  const result = events.find((event) => event.event === 'result')?.value
  assert.ok(result, 'missing script result')
  const resultText = JSON.stringify(result)
  for (const secret of secrets) assert.ok(!resultText.includes(secret), 'secret leaked in result')
  assert.deepEqual(result.listed.map((entry) => entry.name).sort(), [
    'API_KEY',
    'API_KEY',
    'PROJECT_KEY',
    'THREAD_ONLY',
  ])
  assert.ok(result.injected.stdout.includes('[vault:API_KEY]'), JSON.stringify(result.injected))
  assert.ok(result.injected.stdout.includes('[vault:THREAD_ONLY]'))
  assert.ok(result.injected.stdout.includes('[vault:PROJECT_KEY]'))
  assert.ok(result.viaRun.stdout.includes('[vault:PROJECT_KEY]'))
  await app.stop()
  app = undefined
})
