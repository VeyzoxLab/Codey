// Exercise the installed production API with temporary, isolated data.
// After npm run release, use node --test tests/changes.mjs or set CODEY_BIN.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { access, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises'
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
          signal: AbortSignal.timeout(15000),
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

test(
  'Workspace changes through the Code Mode approval and history APIs',
  { timeout: 60000 },
  async (t) => {
    await access(bin)
    const tmp = await realpath(tmpdir())
    const directory = await mkdtemp(join(tmp, 'codey-changes-'))
    const home = join(directory, 'profile')
    const root = join(directory, 'project')
    const other = join(directory, 'other')
    let app
    t.after(async () => {
      await app?.stop()
      const target = await realpath(directory)
      assert.equal(dirname(target), tmp)
      assert.ok(basename(target).startsWith('codey-changes-'))
      await rm(target, { recursive: true, maxRetries: 5 })
    })
    await Promise.all([mkdir(root), mkdir(other)])
    app = await launch(home)
    const select = (path) =>
      app.rpc('save', { kind: 'settings', item: { id: 'main', root: path, disabled: [] } })
    await select(root)
    const thread = await app.rpc('save', {
      kind: 'threads',
      item: { title: 'File review', root, messages: [] },
    })
    const scope = { thread: thread.id, root }
    const list = () => app.rpc('changes', scope)
    const detail = (id) => app.rpc('change', { ...scope, id })
    const undo = (id, status = 200) => app.rpc('undo', { ...scope, id }, status)
    const approve = () => true

    async function write(path, content, decide, expected = 'written') {
      const args = { path, content }
      const response = await app.post({
        op: 'run',
        mode: 'agent',
        activity: true,
        ...scope,
        script: 'return await codemode.write_file(' + JSON.stringify(args) + ')',
      })
      assert.match(response.headers.get('content-type') || '', /application\/x-ndjson/)
      const events = []
      const stream = createInterface({ input: Readable.fromWeb(response.body), crlfDelay: Infinity })
      for await (const line of stream) {
        const event = JSON.parse(line)
        events.push(event)
        if (event.event === 'approval') {
          assert.equal(event.name, 'write_file')
          assert.equal(event.root, root)
          assert.deepEqual(event.args, args)
          const allow = await decide(event.before)
          await app.rpc('approve', { id: event.id, allow })
        }
      }
      const of = (kind) => events.filter((event) => event.event === kind)
      assert.equal(events.at(-1)?.event, 'end')
      assert.equal(of('approval').length, 1)
      assert.equal(of('error').length, expected === 'rejected' ? 1 : 0, of('error')[0]?.text)
      assert.equal(of('change').length, expected === 'written' ? 1 : 0)
      if (expected === 'rejected') {
        assert.equal(of('result').length, 0)
        return
      }
      const result = of('result')[0].value
      assert.equal(result.written, expected === 'written')
      assert.deepEqual(result.change, of('change')[0]?.item ?? null)
      return result.change
    }

    await t.test(
      'review before writing, persist history and undo the exact bytes after restart',
      async () => {
        const path = 'note.txt'
        const file = join(root, path)
        const before = '\uFEFFHeader\r\nTên cũ\r\nTail'
        const after = '\uFEFFHeader\r\nTên mới\r\nTail'
        await writeFile(file, before)
        assert.deepEqual(await list(), [])
        const edit = await write(path, after, async (preview) => {
          assert.equal(await readFile(file, 'utf8'), before)
          assert.equal(preview.exists, true)
          assert.equal(preview.content, before)
          assert.equal(preview.added, 1)
          assert.equal(preview.removed, 1)
          assert.equal(preview.truncated, false)
          assert.deepEqual(
            preview.diff.map((row) => [row.kind, row.old, row.new, row.text]),
            [
              ['context', 1, 1, '\uFEFFHeader'],
              ['remove', 2, null, 'Tên cũ'],
              ['add', null, 2, 'Tên mới'],
              ['context', 3, 3, 'Tail'],
            ],
          )
          return true
        })
        assert.equal(edit.thread, thread.id)
        assert.equal(edit.created, false)
        assert.equal(edit.path, path)
        assert.equal(edit.before, undefined)
        assert.equal(edit.after, undefined)
        assert.equal(await readFile(file, 'utf8'), after)
        await write(path, after, approve, 'unchanged')
        await app.stop()
        app = await launch(home)
        assert.deepEqual(await list(), [edit])
        const review = await detail(edit.id)
        assert.equal(review.before, before)
        assert.equal(review.after, after)
        assert.equal(review.canUndo, true)
        assert.equal(review.diff[2].text, 'Tên mới')

        // The thread keeps its original workspace even if the default changes.
        await select(other)
        assert.deepEqual(await app.rpc('changes'), [])
        await app.rpc('change', { id: edit.id }, 400)
        await app.rpc('undo', { id: edit.id }, 400)
        assert.equal(await readFile(file, 'utf8'), after)
        const restored = await undo(edit.id)
        assert.equal(restored.undone, true)
        assert.equal(restored.canUndo, false)
        assert.equal((await list())[0].undone, true)
        assert.deepEqual(await readFile(file), Buffer.from(before))
        await undo(edit.id, 400)
        await select(root)
      },
    )

    await t.test('denial and stale approvals leave external edits and history untouched', async () => {
      const previous = await list()
      const path = 'conflict.txt'
      const file = join(root, path)
      await write(path, 'proposal', () => false, 'rejected')
      await assert.rejects(access(file), { code: 'ENOENT' })
      await write(
        path,
        'proposal',
        async (before) => {
          assert.equal(before.exists, false)
          await writeFile(file, 'created during approval')
          return true
        },
        'rejected',
      )
      assert.equal(await readFile(file, 'utf8'), 'created during approval')
      await write(
        path,
        'second proposal',
        async (before) => {
          assert.equal(before.content, 'created during approval')
          await writeFile(file, 'edited during approval')
          return true
        },
        'rejected',
      )
      assert.equal(await readFile(file, 'utf8'), 'edited during approval')
      assert.deepEqual(await list(), previous)
    })

    await t.test('undo removes only new files that still match the recorded revision', async () => {
      const created = await write('nested/new.txt', 'new', approve)
      assert.equal(created.created, true)
      const file = join(root, 'nested', 'new.txt')
      assert.equal(await readFile(file, 'utf8'), 'new')
      assert.equal((await undo(created.id)).undone, true)
      await assert.rejects(access(file), { code: 'ENOENT' })
      await access(join(root, 'nested'))

      const next = await write('nested/new.txt', 'recreated', approve)
      await writeFile(file, 'external content')
      const conflict = await detail(next.id)
      assert.equal(conflict.canUndo, false)
      assert.ok(conflict.reason)
      await undo(next.id, 400)
      assert.equal((await list())[0].undone, false)
      assert.equal(await readFile(file, 'utf8'), 'external content')
    })
  },
)
