// Build a release with embedded assets, then run: node --test tests/e2e.mjs
// Override CODEY_BIN to exercise another build. Traffic stays on loopback unless CODEY_TEST_PUBLIC_HTTP=1 opts into a HEAD request to example.com.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { writeFile, access, mkdir, mkdtemp, readFile, realpath, rm } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import test from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const windows = process.platform === 'win32'
const bin = resolve(
  process.env.CODEY_BIN ||
    fileURLToPath(new URL('../target/release/' + (windows ? 'codey.exe' : 'codey'), import.meta.url)),
)
const loopback = '127.0.0.1'
const messages = (content) => [{ role: 'user', content }]

async function listen(server) {
  server.listen(0, loopback)
  await once(server, 'listening')
  return server.address().port
}

async function launch(home) {
  const socket = createServer()
  const port = await listen(socket)
  await new Promise((resolve) => socket.close(resolve))
  const origin = 'http://' + loopback + ':' + port
  const child = spawn(bin, ['--web', '--port', String(port)], {
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
    env: { ...process.env, CODEY_HOME: home, NO_PROXY: loopback, no_proxy: loopback },
  })
  let diagnostic = ''
  child.stderr.on('data', (bytes) => {
    diagnostic += bytes.toString()
  })
  const closed = once(child, 'close')
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill()
    await closed
  }
  try {
    for (let i = 0; i < 150; i++) {
      if (child.exitCode !== null) throw new Error('Codey exited during startup. ' + diagnostic)
      const page = await fetch(origin, { signal: AbortSignal.timeout(1000) }).catch(() => null)
      if (!page) {
        await delay(75)
        continue
      }
      assert.equal(page.status, 200, 'Run npm run release to embed the UI.')
      const token = (await page.text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)?.[1]
      assert.match(token || '', /^[a-f0-9-]{36}$/)
      const post = (
        body,
        headers = {},
        signal = AbortSignal.timeout(
          process.env.CODEY_TEST_LONG_STREAM && body.op === 'run' ? 240000 : 12000,
        ),
      ) =>
        fetch(origin + '/api', {
          method: 'POST',
          signal,
          body: JSON.stringify(body),
          headers: { origin, 'content-type': 'application/json', 'x-codey': token, ...headers },
        })
      const rpc = async (op, data = {}) => {
        const response = await post({ op, ...data })
        const result = await response.json()
        assert.equal(response.status, 200, op + ' failed: ' + result?.error)
        return result
      }
      const run = async (request, approve, expectError = false) => {
        const response = await post({ op: 'run', mode: 'agent', ...request })
        assert.match(response.headers.get('content-type'), /application\/x-ndjson/)
        const events = []
        let buffer = ''
        for await (const chunk of response.body.pipeThrough(new TextDecoderStream())) {
          const lines = (buffer + chunk).split('\n')
          buffer = lines.pop()
          for (const line of lines.filter(Boolean)) {
            const ev = JSON.parse(line)
            events.push(ev)
            if (ev.event === 'approval') {
              assert.ok(approve, 'Unexpected approval for ' + ev.name)
              await rpc('approve', { id: ev.id, allow: await approve(ev) })
            }
          }
        }
        assert.equal(buffer, '')
        assert.equal(events.at(-1)?.event, 'end')
        const error = events.find((e) => e.event === 'error')
        assert.equal(Boolean(error), expectError, error?.text || 'Expected the run to fail.')
        return {
          events,
          value: events.find((e) => e.event === 'result')?.value,
          text: events
            .filter((e) => e.event === 'text')
            .map((e) => e.text)
            .join(''),
        }
      }
      return { post, rpc, run, stop, token }
    }
    throw new Error('Timed out starting Codey. ' + diagnostic)
  } catch (error) {
    await stop()
    throw error
  }
}

// One local HTTP server speaks both OpenAI-compatible SSE and MCP JSON-RPC.
// Keep a record of messages to verify actual round trips and account isolation.
async function fixture() {
  const traffic = []
  const server = createServer(async (req, res) => {
    let raw = ''
    req.setEncoding('utf8')
    for await (const chunk of req) raw += chunk
    const body = raw ? JSON.parse(raw) : {}
    traffic.push({ path: req.url, body, auth: req.headers.authorization })
    const json = (data) => {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify(data))
    }
    if (req.url === '/v1/models')
      return json({
        data: [
          {
            id: 'alpha',
            supported_reasoning_efforts: ['low', 'future'],
            default_reasoning_effort: 'low',
            private_metadata: 'omit-me',
          },
          { id: 'beta', supported_reasoning_efforts: [] },
        ],
      })
    if (req.url === '/mcp') {
      const results = {
        'server/discover': { supportedVersions: [req.headers['mcp-protocol-version']] },
        'tools/list': {
          tools: [
            {
              name: 'fixtureEcho',
              description: 'Echo a value',
              inputSchema: { type: 'object', properties: { text: { type: 'string' } } },
            },
          ],
        },
        'tools/call': { content: [{ type: 'text', text: body.params?.arguments?.text }] },
      }
      return json({ jsonrpc: '2.0', id: body.id, result: results[body.method] })
    }
    if (req.url !== '/v1/chat/completions') return res.writeHead(404).end()
    const prompt = body.messages.find((m) => m.role === 'user')?.content
    const hits = traffic.filter((t) => t.body.messages?.some((m) => m.content === prompt)).length
    if (prompt === 'fail 503' || (prompt === 'resume stream' && hits === 2))
      return res.writeHead(503).end()
    if (prompt === 'fail 401') return res.writeHead(401).end()
    if (prompt === 'fallback 429' && body.model === 'alpha') return res.writeHead(429).end()
    res.writeHead(200, { 'content-type': 'text/event-stream' })
    const send = (delta, finish_reason = null) => {
      const value = { choices: [{ index: 0, delta, finish_reason }] }
      res.write('data: ' + JSON.stringify(value) + '\n\n')
    }
    if (prompt === 'stall stream') {
      if (hits === 1) {
        send({ content: 'first ' })
        return
      }
      send({ content: 'second' }, 'stop')
      return res.end()
    }
    if (prompt === 'healthy long stream') {
      for (let n = 0; n < 13; n++) {
        if (res.destroyed) return
        send({ content: '✓' })
        await delay(15000)
      }
      send({ content: 'ok' }, 'stop')
      return res.end()
    }
    const last = body.messages.at(-1)
    if (prompt === 'resume stream' && hits === 3) {
      send({ content: 'Đã ghi ' })
      send({
        tool_calls: [
          {
            index: 0,
            id: 'unfinished',
            type: 'function',
            function: { name: 'add_task', arguments: '{' },
          },
        ],
      })
      return res.end()
    }
    if (prompt === 'resume stream' && hits === 4) {
      send({ content: 'Đã ' })
      send({ content: 'ghi xong.' }, 'stop')
    } else if (last.content === 'test effort' || last.content === 'fallback 429') {
      send({ content: 'ok' }, 'stop')
    } else if (last.role === 'user') {
      const code = last.content === 'code'
      const name = code ? 'code_mode' : 'add_task'
      const args = JSON.stringify(
        code
          ? { code: 'return (await codemode.list_tasks()).map(t => t.title)' }
          : { title: 'SSE ' + last.content },
      )
      send({
        tool_calls: [
          { id: 'call-42', index: 0, type: 'function', function: { name, arguments: args.slice(0, 6) } },
        ],
      })
      send({ tool_calls: [{ index: 0, function: { arguments: args.slice(6) } }] }, 'tool_calls')
    } else {
      send({ content: 'Đã ' })
      send({ content: 'kiểm tra.' }, 'stop')
    }
    res.end('data: [DONE]\n\n')
  })
  const port = await listen(server)
  return {
    url: 'http://' + loopback + ':' + port,
    traffic,
    close: () => {
      server.close()
      server.closeAllConnections()
    },
  }
}

test(
  'Codey local harness',
  { timeout: process.env.CODEY_TEST_LONG_STREAM ? 310000 : 90000 },
  async (t) => {
    await access(bin)
    const tmp = await realpath(tmpdir())
    const directory = await mkdtemp(join(tmp, 'codey-e2e-'))
    const home = join(directory, 'data')
    const root = join(directory, 'project')
    let app, mock
    t.after(async () => {
      await app?.stop()
      mock?.close()
      const target = await realpath(directory)
      assert.equal(dirname(target), tmp)
      assert.ok(basename(target).startsWith('codey-e2e-'))
      await rm(target, { recursive: true, maxRetries: 4 })
    })
    await mkdir(root)
    mock = await fixture()
    app = await launch(home)
    const save = (kind, item) => app.rpc('save', { kind, item })
    const allow = (name) => (event) => {
      assert.equal(event.name, name)
      return true
    }
    const accounts = []

    await t.test('session headers, local Todo commands and persistent threads', async () => {
      assert.equal((await app.post({ op: 'load' }, { 'x-codey': '' })).status, 403)
      assert.equal((await app.post({ op: 'load' }, { origin: 'https://invalid.example' })).status, 403)
      assert.equal((await app.rpc('load')).home, home)
      await save('settings', { id: 'main', root, disabled: [] })
      const { events } = await app.run({ messages: messages('/todo Viết kiểm thử') })
      const task = events.find((e) => e.event === 'task').item
      assert.equal(task.title, 'Viết kiểm thử')
      assert.match((await app.run({ messages: messages('/today') })).text, /Viết kiểm thử/)
      const saved = await save('threads', { title: 'E2E', messages: messages('Xin chào') })
      const index = await app.rpc('load', { summary: true })
      const entry = index.threads.find((t) => t.id === saved.id)
      assert.equal(entry.unloaded, true)
      assert.deepEqual(entry.messages, [])
      assert.ok((await app.rpc('thread_search', { query: 'CHÀO' })).includes(saved.id))
      assert.equal((await app.post({ op: 'save', kind: 'threads', item: entry })).status, 400)
      assert.deepEqual(await app.rpc('thread_get', { id: saved.id }), saved)
      assert.equal(mock.traffic.length, 0)
    })

    await t.test('disabling a tool while approval is open prevents the pending write', async () => {
      const { settings } = await app.rpc('load')
      const script = 'return codemode.write_file({path:"pending.txt",content:"must not be saved"})'
      try {
        const result = await app.run(
          { root, script },
          async (event) => {
            assert.equal(event.name, 'write_file')
            await save('settings', { ...settings, disabled: ['write_file'] })
            return true
          },
          true,
        )
        assert.ok(
          result.events.some((e) => e.event === 'error' && /write_file is disabled/.test(e.text)),
        )
        await assert.rejects(access(join(root, 'pending.txt')), { code: 'ENOENT' })
      } finally {
        await save('settings', settings)
      }
    })

    await t.test('local commands remain available when a saved workspace goes offline', async () => {
      const missing = join(root, 'disconnected')
      const chat = await save('threads', { title: 'Offline', root: missing, messages: [] })
      const request = { thread: chat.id, root: missing }
      const today = await app.run({ ...request, account: 'not-needed', messages: messages('/today') })
      assert.match(today.text, /Viết kiểm thử/)
      const chatOnly = await app.run({ ...request, mode: 'chat', messages: messages('Xin chào') })
      assert.match(chatOnly.text, /local command|lệnh cục bộ/i)
      await app.run({ ...request, script: 'return await codemode.list_files({})' }, undefined, true)
      assert.equal(mock.traffic.length, 0)
    })

    await t.test(
      'one-command SDK grants under Turbo, denied Internet and real Node verification',
      { skip: !windows },
      async () => {
        const sdk = join(directory, 'test SDK')
        await mkdir(sdk)
        await writeFile(join(sdk, 'factor.cjs'), 'module.exports=7')
        const { settings } = await app.rpc('load')
        const command = 'node calculate.cjs'
        const run = (args, approve, expectError = false) =>
          app.run(
            {
              root,
              script: 'return codemode.verify_changes(' + JSON.stringify({ command, ...args }) + ')',
            },
            approve,
            expectError,
          )
        try {
          await save('settings', { ...settings, approvalPolicy: 'turbo' })
          const content = [
            "const fs=require('fs'), dir=process.env.CODEY_SDK || " + JSON.stringify(sdk),
            "try { fs.writeFileSync(dir+'/unexpected.txt','write'); process.exit(2) } catch {}",
            "console.log(6*require(dir+'/factor.cjs'))",
          ].join('\n')
          await app.run({
            root,
            script:
              'return codemode.write_file(' + JSON.stringify({ path: 'calculate.cjs', content }) + ')',
          })
          await run({ network: true }, undefined, true)
          let reviews = 0
          await run(
            { network: true, justification: 'Test deny', command: 'Set-Content denied.txt no' },
            (ev) => {
              reviews++
              assert.equal(ev.args.network, true)
              return false
            },
            true,
          )
          await assert.rejects(access(join(root, 'denied.txt')))
          assert.equal((await run({})).value.passed, false)
          const result = await run({ sdk_path: sdk, justification: 'Load factor module' }, (ev) => {
            reviews++
            assert.equal(ev.args.sdk_path, sdk)
            assert.equal(ev.args.command, command)
            return true
          })
          assert.equal(reviews, 2)
          const connect = await run(
            {
              command:
                process.env.CODEY_TEST_PUBLIC_HTTP === '1'
                  ? 'curl.exe -q -I -sS --max-time 7 https://example.com/; exit $LASTEXITCODE'
                  : "if ($env:CODEY_SDK) { exit 1 }; 'Internet capability requested'",
              network: true,
              justification: 'Check outbound Internet without SDK access',
            },
            (ev) => {
              reviews++
              assert.equal(ev.args.network, true)
              return true
            },
          )
          assert.equal(reviews, 3)
          assert.equal(connect.value.passed, true, JSON.stringify(connect.value))
          if (process.env.CODEY_TEST_PUBLIC_HTTP === '1')
            assert.match(connect.value.stdout, /HTTP\/\S+ 200/)
          assert.equal(result.value.passed, true, JSON.stringify(result.value))
          assert.equal(result.value.stdout.trim(), '42')
          await assert.rejects(access(join(sdk, 'unexpected.txt')))
          assert.equal((await run({})).value.passed, false)
          await run(
            { sdk_path: directory, justification: 'Invalid ancestor' },
            allow('verify_changes'),
            true,
          )
        } finally {
          await save('settings', settings)
        }
      },
    )

    await t.test('multiple accounts persist across restart without exposing API keys', async () => {
      for (const model of ['alpha', 'beta']) {
        const account = await save('accounts', {
          name: model,
          provider: 'compatible',
          base: mock.url + '/v1',
          model,
          key: windows ? 'fixture-key-' + model : '',
        })
        assert.equal(account.hasKey, windows)
        assert.equal(account.key, undefined)
        accounts.push(account)
      }
      const token = app.token
      await app.stop()
      app = await launch(home)
      assert.notEqual(app.token, token)
      const saved = await app.rpc('load')
      assert.equal(saved.settings.root, root)
      const original = saved.threads.find((thread) => thread.title === 'E2E')
      assert.equal(original.messages[0].content, 'Xin chào')
      assert.ok(saved.tasks.some((task) => task.title === 'Viết kiểm thử'))
      assert.equal(saved.accounts.length, 2)
      assert.ok(!JSON.stringify(saved).includes('fixture-key-'))
      assert.deepEqual(await app.rpc('models', { item: accounts[0] }), ['alpha', 'beta'])
      if (windows) {
        const item = { ...accounts[0], base: mock.url + '/changed' }
        assert.equal((await app.post({ op: 'save', kind: 'accounts', item })).status, 400)
      }
    })

    await t.test('429 fallback logs the account that served the response', async () => {
      const { DatabaseSync } = await import('node:sqlite')
      const { settings } = await app.rpc('load')
      await save('settings', { ...settings, fallbackAccount: accounts[1].id })
      try {
        const result = await app.run({
          account: accounts[0].id,
          mode: 'chat',
          messages: messages('fallback 429'),
        })
        assert.equal(result.text, 'ok')
        assert.equal(result.events.filter((e) => e.event === 'provider_fallback').length, 1)
        const db = new DatabaseSync(join(home, 'codey.sqlite'), { readOnly: true })
        try {
          const row = db
            .prepare('SELECT account_id, model FROM usage_log ORDER BY rowid DESC LIMIT 1')
            .get()
          assert.equal(row.account_id, accounts[1].id)
          assert.equal(row.model, 'beta')
        } finally {
          db.close()
        }
      } finally {
        await save('settings', settings)
      }
    })

    await t.test('effort is scoped to a saved model and respects a refreshed catalog', async () => {
      const a = accounts[0]
      const catalog = await app.rpc('models', { item: a, detailed: true })
      assert.deepEqual(catalog[0].efforts, ['low', 'future'])
      assert.equal(catalog[0].defaultEffort, 'low')
      assert.ok(!JSON.stringify(catalog).includes('omit-me'))
      const send = async (model, account = a.id) => {
        await app.run({ account, model, mode: 'chat', messages: messages('test effort') })
        return mock.traffic.at(-1).body.reasoning_effort
      }
      await save('accounts', { ...a, effort: 'low' })
      assert.equal(await send('alpha'), 'low')
      assert.equal(await send('beta'), undefined)
      await save('accounts', { ...a, effortByModel: { alpha: 'future', beta: 'low' } })
      assert.equal(await send('alpha'), 'future')
      assert.equal(await send('beta'), undefined)
      assert.equal(await send('alpha', accounts[1].id), undefined)
      await save('accounts', { ...a, effortByModel: { alpha: 'retired' } })
      assert.equal(await send('alpha'), undefined)
      await save('accounts', a)
      assert.equal(await send('alpha'), undefined)
      const invalid = { ...a, effortByModel: { alpha: 'high"\nextra=true' } }
      assert.equal((await app.post({ op: 'save', kind: 'accounts', item: invalid })).status, 400)
    })

    await t.test('Code Mode enforces workspace approvals and read-only Plan policy', async () => {
      const file = join(root, 'note.txt')
      const script = 'return codemode.write_file({path:"note.txt", content:"Đã lưu"})'
      await app.run({ mode: 'plan', script }, undefined, true)
      await app.run({ script }, () => false, true)
      await assert.rejects(access(file), { code: 'ENOENT' })
      const created = await app.run({ script }, allow('write_file'))
      assert.equal(created.value.created, true)
      assert.equal(await readFile(file, 'utf8'), 'Đã lưu')
      const read = await app.run(
        {
          mode: 'plan',
          script: 'async () => (await codemode.read_file({path:"note.txt"})).content',
        },
        allow('read_file'),
      )
      assert.equal(read.value, 'Đã lưu')
      const denied = await app.run(
        { script: script.replace('Đã lưu', 'thay thế') },
        (event) => {
          assert.equal(event.before.content, 'Đã lưu')
          return false
        },
        true,
      )
      assert.ok(denied.events.some((e) => e.event === 'tool' && e.ok === false))
      assert.equal(await readFile(file, 'utf8'), 'Đã lưu')
    })

    await t.test('streamed tool arguments, result feedback and selected credentials', async () => {
      for (const mode of ['agent', 'plan', 'code']) {
        const account = accounts[mode === 'agent' ? 0 : 1]
        const start = mock.traffic.length
        const run = await app.run(
          { mode, account: account.id, messages: messages(mode) },
          mode === 'agent' ? allow('add_task') : undefined,
          mode === 'plan',
        )
        const hops = mock.traffic.slice(start)
        assert.equal(hops.length, mode === 'plan' ? 3 : 2)
        for (const hop of hops) {
          assert.equal(hop.body.model, account.model)
          assert.equal(hop.body.stream, true)
          assert.equal(hop.auth, windows ? 'Bearer fixture-key-' + account.model : undefined)
        }
        const names = hops[0].body.tools.map((t) => t.function.name)
        if (mode === 'plan') {
          // The fixture deliberately requests an unadvertised mutation. Reject
          // each attempt before dispatch, including two corrective retries.
          assert.equal(run.events.filter((e) => e.event === 'invalid_tool_call').length, 2)
          assert.ok(!names.includes('add_task'))
          assert.ok(!run.events.some((e) => e.event === 'tool'))
          continue
        }
        const last = hops[1].body.messages.at(-1)
        assert.equal(last.role, 'tool')
        assert.equal(last.tool_call_id, 'call-42')
        const output = JSON.parse(last.content)
        if (mode === 'code') {
          assert.deepEqual(names, ['code_mode'])
          assert.ok(output.includes('SSE agent'))
        } else {
          assert.equal(output.title, 'SSE agent')
        }
        assert.equal(run.text, 'Đã kiểm tra.')
      }
      const tasks = (await app.rpc('load')).tasks.filter((t) => t.title.startsWith('SSE '))
      assert.deepEqual(
        tasks.map((t) => t.title),
        ['SSE agent'],
      )
    })

    await t.test('project threads share one todo, with no implicit standalone root', async () => {
      const p = await save('projects', { name: 'Codey', root })
      const q = await save('projects', { name: 'Empty', root: '' })
      const create = (projectId) => save('threads', { projectId, title: 'Project chat', messages: [] })
      const [a, b, c, standalone] = await Promise.all([
        create(p.id),
        create(p.id),
        create(q.id),
        create(''),
      ])
      const task = (
        await app.run({ thread: a.id, messages: messages('/todo unique-project-task') })
      ).events.find((e) => e.event === 'task').item
      assert.equal(task.projectId, p.id)
      assert.match(
        (await app.run({ thread: b.id, messages: messages('/today') })).text,
        /unique-project-task/,
      )
      for (const thread of [c.id, standalone.id]) {
        assert.doesNotMatch(
          (await app.run({ thread, messages: messages('/today') })).text,
          /unique-project-task/,
        )
        for (const folder of [undefined, '', root])
          assert.equal(
            (
              await app.post({
                op: 'workspace',
                thread,
                root: folder,
                tool: 'list_files',
                args: { path: '.' },
              })
            ).status,
            400,
          )
        await app.run(
          { thread, script: 'return codemode.delete_task({id:"' + task.id + '"})' },
          allow('delete_task'),
          true,
        )
      }
      const view = { op: 'workspace', thread: b.id, tool: 'list_files', args: { path: '.' } }
      assert.equal((await app.post(view)).status, 200)
      const write = await app.run(
        {
          thread: a.id,
          script: `return codemode.write_file({path:"answer.js",content:"console.log(6 * 7)"})`,
        },
        allow('write_file'),
      )
      assert.ok(write.value.created)
      const verify = await app.run(
        { thread: b.id, script: `return codemode.verify_changes({command:"node answer.js"})` },
        allow('verify_changes'),
      )
      assert.equal(verify.value.passed, true, verify.value.stderr)
      assert.equal(verify.value.stdout.trim(), '42')
      const scheduled = await app.rpc('schedule_save', {
        thread: b.id,
        item: { kind: 'agent_prompt', name: 'check', target: 'review', interval_minutes: 60 },
      })
      await app.rpc('schedule_run_now', { id: scheduled.id })
      const scheduledTask = (await app.rpc('load')).projectTasks.find((t) => t.note === 'review')
      assert.equal(scheduledTask.projectId, p.id)
      await save('projects', { ...p, root: '' })
      assert.equal((await app.post({ ...view, root })).status, 400)
      assert.equal((await app.rpc('load')).projectTasks.length, 2)
      await app.rpc('delete', { kind: 'projects', id: p.id })
      const after = await app.rpc('load')
      assert.equal(after.projectTasks.length, 0)
      assert.ok(!(await app.rpc('schedules_list')).some((s) => s.id === scheduled.id))
      assert.equal(await readFile(join(root, 'answer.js'), 'utf8'), 'console.log(6 * 7)')
      assert.equal(after.threads.find((t) => t.id === a.id).projectId, '')
      assert.equal((await app.post(view)).status, 400)
    })
    if (process.env.CODEY_TEST_LONG_STREAM) {
      await t.test('195 seconds of healthy SSE without a reconnect', async () => {
        const [result, stalled] = await Promise.all(
          ['healthy long stream', 'stall stream'].map((prompt) =>
            app.run({ account: accounts[0].id, messages: messages(prompt) }),
          ),
        )
        assert.equal(stalled.text, 'first second')
        assert.equal(stalled.events.filter((e) => e.event === 'network_retry').length, 1)
        assert.equal(result.text, '✓'.repeat(13) + 'ok')
        assert.ok(!result.events.some((e) => e.event === 'network_retry'))
      })
    }
    await t.test(
      '503 and interrupted SSE resume after a completed tool without duplicating edits or partial text',
      async () => {
        const start = mock.traffic.length
        const request = { account: accounts[0].id, messages: messages('resume stream') }
        const result = await app.run(request, allow('add_task'))
        assert.equal(result.text, 'Đã ghi xong.')
        assert.equal(result.events.filter((e) => e.event === 'network_retry').length, 2)
        assert.equal(result.events.filter((e) => e.event === 'tool').length, 1)
        const turns = mock.traffic.slice(start)
        assert.equal(turns.length, 4)
        const history = turns.at(-1).body.messages
        assert.equal(history.at(-2).content, 'Đã ghi ')
        assert.equal(history.at(-3).role, 'tool')
        assert.ok(!history.some((m) => m.tool_calls?.some((call) => call.id === 'unfinished')))
        assert.equal(
          (await app.rpc('load')).tasks.filter((t) => t.title === 'SSE resume stream').length,
          1,
        )
        for (const [prompt, count] of [
          ['fail 401', 1],
          ['fail 503', 3],
        ]) {
          const before = mock.traffic.length
          await app.run({ ...request, messages: messages(prompt) }, undefined, true)
          assert.equal(mock.traffic.length - before, count)
        }
      },
    )

    await t.test('auto_edit only grants workspace operations, never Todo mutations', async () => {
      const { settings, tasks } = await app.rpc('load')
      await save('settings', { ...settings, approvalPolicy: 'auto_edit' })
      try {
        const file = await app.run({
          script: "return codemode.write_file({path:'auto-edit.txt',content:'local'})",
        })
        assert.equal(file.value.created, true)
        for (const [name, args] of [
          ['add_task', { title: 'Should require consent' }],
          ['update_task', { id: tasks[0].id, done: true }],
        ]) {
          const result = await app.run(
            { script: 'return codemode.' + name + '(' + JSON.stringify(args) + ')' },
            () => false,
            true,
          )
          const request = result.events.find((event) => event.event === 'approval')
          assert.equal(request.name, name)
          assert.ok(result.events.some((e) => e.event === 'approval_end' && e.id === request.id))
        }
        assert.deepEqual((await app.rpc('load')).tasks, tasks)
      } finally {
        await save('settings', settings)
      }
    })

    await t.test('MCP discovery, approval and dispatch from JavaScript', async () => {
      const connector = await app.rpc('connect', {
        item: {
          type: 'mcp',
          url: mock.url + '/mcp',
          name: 'Test',
          enabled: true,
        },
      })
      assert.equal(connector.tools[0].name, 'fixtureEcho')
      const script =
        "const [m] = codemode.search('fixtureEcho'); return codemode.call(m.name, {text:'Chào'})"
      const out = await app.run({ script }, (event) => {
        assert.equal(event.target.url, mock.url + '/mcp')
        return true
      })
      assert.equal(out.value.content[0].text, 'Chào')
      assert.equal(mock.traffic.filter((x) => x.body.method === 'tools/call').length, 1)
      await app.rpc('delete', { kind: 'apps', id: connector.id })
      assert.deepEqual((await app.rpc('load')).apps, [])
    })

    await t.test('disconnect cancels outstanding approval without executing a tool', async () => {
      const controller = new AbortController()
      const response = await app.post(
        {
          op: 'run',
          mode: 'agent',
          script: "return codemode.add_task({title:'Cancelled'})",
        },
        {},
        AbortSignal.any([controller.signal, AbortSignal.timeout(5000)]),
      )
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
      let line = ''
      while (!line.includes('\n')) {
        const { done, value } = await reader.read()
        assert.equal(done, false)
        line += value
      }
      const pending = JSON.parse(line.split('\n')[0])
      assert.equal(pending.event, 'approval')
      controller.abort()
      await delay(300)
      const stale = await app.post({ op: 'approve', id: pending.id, allow: false })
      assert.equal(stale.status, 400)
      assert.ok(!(await app.rpc('load')).tasks.some((t) => t.title === 'Cancelled'))
    })
  },
)
