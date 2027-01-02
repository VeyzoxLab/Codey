// End-to-end verification of Codey v0.5 AI Coding Harness features.
// Exercises the compiled release binary against local mock OpenAI + web servers.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdir, mkdtemp, readFile, unlink, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { chromium } from 'playwright-core'

const host = '127.0.0.1'
async function listen(server) {
  server.listen(0, host)
  await once(server, 'listening')
  return server.address().port
}

await mkdir('qa-output', { recursive: true })
const home = await mkdtemp(resolve('qa-output/harness-v2-'))
const root = join(home, 'workspace')
await mkdir(join(root, 'src'), { recursive: true })
await writeFile(join(root, 'Cargo.toml'), '[package]\nname = "fixture"\nversion = "0.1.0"\n')
await writeFile(
  join(root, 'AGENTS.md'),
  '# Workspace Rules\nAlways prefer Graphify before broad grep.\n',
)
await writeFile(join(root, 'src/AGENTS.md'), '# Source Rules\nUse apply_patch for multi-file edits.\n')
await writeFile(join(root, '.gitignore'), 'ignored-note.txt\n*.ignored\n')
await writeFile(join(root, 'ignored-note.txt'), 'codey gitignore sentinel')
await writeFile(
  join(root, 'src/auth.rs'),
  'pub fn check_session(tok: &str) -> bool { !tok.is_empty() }\n',
)
await writeFile(
  join(root, 'src/handler.rs'),
  'use crate::auth;\npub fn route() -> bool { check_session("ok") }\n' +
    '// padding for realistic repo size so Graphify saves tokens vs naive grep\n'.repeat(120),
)
await mkdir(join(root, '.codey/skills/repo-tour'), { recursive: true })
await writeFile(
  join(root, '.codey/skills/repo-tour/SKILL.md'),
  '---\nname: Repo Tour\ndescription: Trace the repository\n---\nRead AGENTS.md first, then trace the main entry point.\n',
)
const compactPaths = ['one', 'two', 'three', 'four', 'five', 'six'].map((name) => `src/${name}.rs`)
for (const rel of compactPaths) {
  await writeFile(
    join(root, rel),
    `pub fn ${rel.replace('src/', '').replace('.rs', '')}_helper() -> bool { check_session("ok") }\n` +
      '// padding for realistic repo size so Graphify saves tokens vs naive grep\n'.repeat(120),
  )
}
const fakeLsp = join(root, '.codey/fake-lsp.cjs')
await writeFile(
  fakeLsp,
  `const fs = require('fs')
let buffer = Buffer.alloc(0)
function send(obj) {
  const s = JSON.stringify(obj)
  process.stdout.write('Content-Length: ' + Buffer.byteLength(s) + '\\r\\n\\r\\n' + s)
}
function handle(msg) {
  if (msg.method === 'initialize') {
    send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: { textDocumentSync: 1 } } })
    return
  }
  if (msg.method === 'initialized') return
  if (msg.method === 'textDocument/didOpen' || msg.method === 'textDocument/didChange') {
    const td = msg.params.textDocument
    const text = msg.method === 'textDocument/didOpen' ? td.text : msg.params.contentChanges[0].text
    const diags = text.includes('bad')
      ? [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 3 } }, severity: 1, message: 'Found bad token', source: 'fake', code: 'E1' }]
      : []
    send({ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: { uri: td.uri, diagnostics: diags } })
  }
}
process.stdin.on('data', (chunk) => {
  buffer = Buffer.concat([buffer, chunk])
  for (;;) {
    const index = buffer.indexOf('\\r\\n\\r\\n')
    if (index < 0) return
    const header = buffer.slice(0, index).toString()
    const match = /content-length:\\s*(\\d+)/i.exec(header)
    if (!match) return
    const length = Number(match[1])
    if (buffer.length < index + 4 + length) return
    const body = buffer.slice(index + 4, index + 4 + length).toString()
    buffer = buffer.slice(index + 4 + length)
    handle(JSON.parse(body))
  }
})
`,
)

// Mock HTML page for browser & web_fetch tests
const webServer = createServer((req, res) => {
  if (req.url === '/page') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
    res.end(
      '<!doctype html><html><head><title>Codey Browser Demo</title></head><body><h1>Hello Harness</h1><p id="status">Waiting</p><button id="btn" onclick="document.getElementById(\'status\').textContent=\'Clicked!\'">Click Me</button><input id="query" placeholder="Type here" style="position:absolute;left:100px;top:200px;width:180px;height:40px" oninput="document.title=this.value"><input type="password" value="secret-fixture"></body></html>',
    )
    return
  }
  res.writeHead(404).end('not found')
})
const webPort = await listen(webServer)
const webUrl = `http://${host}:${webPort}/page`

// Mock OpenAI-compatible server
let roundCounter = 0
const mock = createServer(async (req, res) => {
  let raw = ''
  for await (const c of req) raw += c
  const body = raw ? JSON.parse(raw) : {}
  const json = (d) => res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(d))
  if (req.url === '/v1/models') return json({ data: [{ id: 'mock-harness' }] })
  if (!req.url.endsWith('/chat/completions')) return res.writeHead(404).end()

  const last = body.messages.at(-1)
  roundCounter++
  let message
  const policyCall = (name, args, step = name) => ({
    role: 'assistant',
    content: null,
    tool_calls: [
      { id: 'policy-' + step, type: 'function', function: { name, arguments: JSON.stringify(args) } },
    ],
  })
  if (last.content === 'test-worktree') {
    message = policyCall('create_subagent', { name: 'Patch worker', can_write: true })
  } else if (
    last.name === 'create_subagent' &&
    body.messages.some((m) => m.content === 'test-worktree')
  ) {
    message = policyCall('invoke_subagent', {
      agent: JSON.parse(last.content).id,
      prompt: 'isolated-edit',
      isolation: 'worktree',
    })
  } else if (last.content === 'isolated-edit') {
    message = policyCall('write_file', { path: 'result.txt', content: 'worker output' }, 'isolated')
  } else if (last.content === 'pause-for-panel') {
    message = policyCall('create_subagent', { name: 'Panel worker', can_write: true })
  } else if (
    last.name === 'create_subagent' &&
    body.messages.some((m) => m.content === 'pause-for-panel')
  ) {
    message = policyCall('invoke_subagent', {
      agent: JSON.parse(last.content).id,
      prompt: 'panel-edit',
      max_rounds: 1,
    })
  } else if (last.content === 'panel-edit') {
    message = policyCall('write_file', { path: 'src/panel.txt', content: 'panel edit' }, 'panel-write')
  } else if (
    last.name === 'invoke_subagent' &&
    body.messages.some((m) => m.content === 'pause-for-panel')
  ) {
    message = { role: 'assistant', content: 'Waiting for the user to resume.' }
  } else if (last.content === 'test-auto-worker') {
    message = policyCall('create_subagent', { name: 'Builder', can_write: true })
  } else if (
    last.name === 'create_subagent' &&
    body.messages.some((m) => m.content === 'test-auto-worker')
  ) {
    message = policyCall('invoke_subagent', {
      agent: JSON.parse(last.content).id,
      prompt: 'worker-auto-write',
    })
  } else if (last.content === 'worker-auto-write') {
    message = policyCall('write_file', { path: 'src/auto.txt', content: 'worker-auto-ok' })
  } else if (last.tool_call_id === 'policy-write_file') {
    message = policyCall('run_command', { command: 'Get-Content src/auto.txt' })
  } else if (last.tool_call_id === 'policy-run_command') {
    message = policyCall('verify_changes', { command: 'echo verified' })
  } else if (last.tool_call_id === 'policy-verify_changes') {
    message = policyCall('write_file', { path: 'package.json', content: '{}' }, 'sensitive')
  } else if (last.role === 'user' && last.content === 'test-tasks') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 't-add-1',
          type: 'function',
          function: {
            name: 'add_task',
            arguments: JSON.stringify({
              title: 'Task Alpha',
              date: '2026-12-30',
              dueTime: '14:30',
              recurrence: 'daily',
              order: 1,
            }),
          },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-web-fetch') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'w-fetch-1',
          type: 'function',
          function: {
            name: 'web_fetch',
            arguments: JSON.stringify({ url: webUrl, allow_local: true }),
          },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-graph') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'g-1',
          type: 'function',
          function: { name: 'graph_query', arguments: JSON.stringify({ query: 'check_session' }) },
        },
      ],
    }
  } else if (last.role === 'user' && ['test-subagent', 'test-subagent-resume'].includes(last.content)) {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-create',
          type: 'function',
          function: { name: 'create_subagent', arguments: JSON.stringify({ name: 'Inspector' }) },
        },
      ],
    }
  } else if (
    last.name === 'create_subagent' &&
    body.messages.some((m) => m.content === 'test-subagent')
  ) {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-1',
          type: 'function',
          function: {
            name: 'invoke_subagent',
            arguments: JSON.stringify({ agent: JSON.parse(last.content).id, prompt: 'sub-inspect-src' }),
          },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'sub-inspect-src') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-read-1',
          type: 'function',
          function: { name: 'read_file', arguments: JSON.stringify({ path: 'src/auth.rs' }) },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-truncation') {
    return json({
      choices: [
        {
          index: 0,
          message: { role: 'assistant', content: 'Item 1..22; Item 23 ' },
          finish_reason: 'length',
        },
      ],
      usage: { prompt_tokens: 80, completion_tokens: 40 },
    })
  } else if (
    last.role === 'user' &&
    typeof last.content === 'string' &&
    last.content.startsWith('Continue seamlessly')
  ) {
    message = { role: 'assistant', content: 'finished; Item 24 done.' }
  } else if (last.name === 'create_subagent') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-res-1',
          type: 'function',
          function: {
            name: 'invoke_subagent',
            arguments: JSON.stringify({
              agent: JSON.parse(last.content).id,
              prompt: 'sub-budget-step',
              max_rounds: 1,
            }),
          },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'sub-budget-step') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-b-1',
          type: 'function',
          function: { name: 'read_file', arguments: JSON.stringify({ path: 'src/auth.rs' }) },
        },
      ],
    }
  } else if (
    last.role === 'tool' &&
    last.name === 'invoke_subagent' &&
    last.content.includes('budget_reached')
  ) {
    const parsed = JSON.parse(last.content)
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'sa-resume-call',
          type: 'function',
          function: {
            name: 'resume_subagent',
            arguments: JSON.stringify({ id: parsed.id, extra_rounds: 2 }),
          },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-budget-warn') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'bw-1',
          type: 'function',
          function: { name: 'read_rules', arguments: '{}' },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-budget-extend') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'be-1',
          type: 'function',
          function: { name: 'read_rules', arguments: '{}' },
        },
      ],
    }
  } else if (
    last.role === 'user' &&
    typeof last.content === 'string' &&
    last.content.includes('granted +50%')
  ) {
    message = { role: 'assistant', content: 'Extended and finished cleanly.' }
  } else if (last.role === 'user' && last.content === 'test-thinking-tools') {
    return json({
      choices: [
        {
          index: 0,
          message: {
            role: 'assistant',
            reasoning_content:
              'Kiểm tra src/auth.rs trước khi kết luận.\nĐọc thêm AGENTS.md để nắm quy tắc dự án.',
            content: null,
            tool_calls: [
              {
                id: 'tt-1',
                type: 'function',
                function: { name: 'read_file', arguments: JSON.stringify({ path: 'src/auth.rs' }) },
              },
              {
                id: 'tt-2',
                type: 'function',
                function: { name: 'read_rules', arguments: '{}' },
              },
              {
                id: 'tt-3',
                type: 'function',
                function: {
                  name: 'search_files',
                  arguments: JSON.stringify({ query: 'check_session' }),
                },
              },
            ],
          },
          finish_reason: 'tool_calls',
        },
      ],
      usage: { prompt_tokens: 180, completion_tokens: 60 },
    })
  } else if (last.role === 'tool' && last.tool_call_id === 'tt-3') {
    return json({
      choices: [
        {
          index: 0,
          message: {
            role: 'assistant',
            reasoning_content: 'Đã đọc xong cả 3 bước, trả lời ngắn gọn.',
            content: 'Đã kiểm tra xong mã nguồn và quy tắc dự án.',
          },
          finish_reason: 'stop',
        },
      ],
      usage: { prompt_tokens: 240, completion_tokens: 40 },
    })
  } else if (last.role === 'user' && last.content === 'test-no-progress') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'np-1',
          type: 'function',
          function: { name: 'read_rules', arguments: '{}' },
        },
      ],
    }
  } else if (
    ((last.role === 'tool' && last.name === 'read_rules') ||
      (last.role === 'user' &&
        typeof last.content === 'string' &&
        last.content.includes('Harness no-progress notice'))) &&
    body.messages.some((m) => m.content === 'test-no-progress')
  ) {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'np-' + roundCounter,
          type: 'function',
          function: { name: 'read_rules', arguments: '{}' },
        },
      ],
    }
  } else if (last.role === 'user' && last.content === 'test-context-compact') {
    message = {
      role: 'assistant',
      content: null,
      tool_calls: [
        {
          id: 'cc-0',
          type: 'function',
          function: {
            name: 'read_file',
            arguments: JSON.stringify({ path: compactPaths[0], max_lines: 400 }),
          },
        },
      ],
    }
  } else if (
    last.role === 'tool' &&
    typeof last.tool_call_id === 'string' &&
    last.tool_call_id.startsWith('cc-')
  ) {
    const next = Number(last.tool_call_id.slice(3)) + 1
    message =
      next < compactPaths.length
        ? {
            role: 'assistant',
            content: null,
            tool_calls: [
              {
                id: 'cc-' + next,
                type: 'function',
                function: {
                  name: 'read_file',
                  arguments: JSON.stringify({ path: compactPaths[next], max_lines: 400 }),
                },
              },
            ],
          }
        : { role: 'assistant', content: 'Context compaction run finished.' }
  } else {
    message = { role: 'assistant', content: 'Hoàn tất kiểm thử harness v2.' }
  }
  return json({
    choices: [{ index: 0, message, finish_reason: message.tool_calls ? 'tool_calls' : 'stop' }],
    usage: { prompt_tokens: 120, completion_tokens: 45 },
  })
})
const mockPort = await listen(mock)

const picker = createServer()
const port = await listen(picker)
await new Promise((r) => picker.close(r))
const origin = `http://${host}:${port}`
const child = spawn(
  resolve(process.env.CODEY_BIN || 'target/release/codey.exe'),
  ['--web', '--port', String(port)],
  {
    windowsHide: true,
    env: { ...process.env, CODEY_HOME: join(home, 'data'), NO_PROXY: host, no_proxy: host },
  },
)
const closed = once(child, 'close')
let browser, closeSession

try {
  let doc
  for (let i = 0; i < 120; i++) {
    doc = await fetch(origin, { signal: AbortSignal.timeout(1000) }).catch(() => null)
    if (doc?.ok) break
    await delay(75)
  }
  assert.ok(doc?.ok, 'Server did not start')
  const token = (await doc.text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)?.[1]
  assert.ok(token)

  const rpc = async (op, payload = {}) => {
    const r = await fetch(origin + '/api', {
      method: 'POST',
      headers: { origin, 'content-type': 'application/json', 'x-codey': token },
      body: JSON.stringify({ op, ...payload }),
    })
    const j = await r.json()
    assert.equal(r.status, 200, op + ': ' + j?.error)
    return j
  }
  const runStream = async (req, approveFn) => {
    const r = await fetch(origin + '/api', {
      method: 'POST',
      headers: { origin, 'content-type': 'application/json', 'x-codey': token },
      body: JSON.stringify({ op: 'run', mode: 'agent', ...req }),
    })
    const events = []
    let buf = ''
    for await (const chunk of r.body.pipeThrough(new TextDecoderStream())) {
      const lines = (buf + chunk).split('\n')
      buf = lines.pop()
      for (const l of lines.filter(Boolean)) {
        const ev = JSON.parse(l)
        events.push(ev)
        if (ev.event === 'approval') {
          await rpc('approve', { id: ev.id, allow: approveFn ? await approveFn(ev) : true })
        }
      }
    }
    return events
  }

  const acc = await rpc('save', {
    kind: 'accounts',
    item: {
      name: 'Mock',
      provider: 'compatible',
      base: `http://${host}:${mockPort}/v1`,
      model: 'mock-harness',
    },
  })
  // Simulate an unavailable artifact store without changing OS permissions.
  const workRoot = join(home, 'worktree-source')
  await mkdir(workRoot)
  const git = (...args) => execFileSync('git', args, { cwd: workRoot, windowsHide: true })
  git('init', '-q')
  git(
    '-c',
    'user.name=Codey Test',
    '-c',
    'user.email=test@example.invalid',
    'commit',
    '--allow-empty',
    '-qm',
    'base',
  )
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root: workRoot, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })
  const store = join(home, 'data', 'artifacts')
  await writeFile(store, 'fixture', { flag: 'wx' })
  try {
    const events = await runStream({
      account: acc.id,
      root: workRoot,
      thread: '00000000-0000-0000-0000-000000000097',
      messages: [{ role: 'user', content: 'test-worktree' }],
    })
    const end = events.find((e) => e.event === 'subagent_end')
    assert.equal(end?.ok, false)
    assert.equal(end.status, 'error')
    assert.ok(end.worktree.error)
    assert.equal(end.worktree.path, join(home, 'data', 'worktrees', end.id))
    assert.equal(await readFile(join(end.worktree.path, 'result.txt'), 'utf8'), 'worker output')
    assert.ok(end.summary.includes(end.worktree.path))
    await assert.rejects(readFile(join(workRoot, 'result.txt')), { code: 'ENOENT' })
  } finally {
    await unlink(store)
  }
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })

  // 1. Workspace environment & rules
  const env = await rpc('workspace_env', { root })
  assert.equal(env.detected_stack, 'rust')
  const rules = await rpc('rules_read', { root })
  assert.ok(rules.sources.includes('AGENTS.md'))
  const nestedRules = await rpc('rules_read', { root, path: 'src/handler.rs' })
  assert.ok(
    nestedRules.sources.includes('src/AGENTS.md'),
    'nested AGENTS.md must load for subfolder paths',
  )
  assert.ok(nestedRules.combined.includes('apply_patch for multi-file'))
  const allRules = await rpc('rules_read', { root })
  assert.ok(allRules.sources.includes('src/AGENTS.md'))

  // 2. Graphify default index & query
  const gov = await rpc('graph_overview', { root })
  assert.ok(gov.totalNodes >= 4)
  const gq = await rpc('graph_query', { root, query: 'check_session' })
  assert.ok(gq.nodes.some((n) => n.label === 'check_session'))

  // 3. Persistent memory & scratchpad (including strict workspace scope check)
  const mem = await rpc('memory_save', {
    root,
    item: { key: 'verify', content: 'cargo test', scope: 'workspace', category: 'fact' },
  })
  assert.equal((await rpc('memory_list', { root, query: 'cargo' })).length, 1)
  await rpc('memory_delete', { id: mem.id })
  await rpc('scratchpad_write', {
    root,
    thread: 't-1',
    scope: 'thread',
    mode: 'replace',
    content: 'note 1',
  })
  assert.equal(
    (await rpc('scratchpad_read', { root, thread: 't-1', scope: 'thread' })).content,
    'note 1',
  )
  const wsPad = await rpc('scratchpad_write', {
    root,
    thread: 't-1',
    scope: 'workspace',
    mode: 'replace',
    content: 'ws note',
  })
  assert.ok(wsPad.id.startsWith('ws_'))
  assert.equal(wsPad.scope, 'workspace')
  const wsPadRead = await rpc('scratchpad_read', { root, thread: 't-1', scope: 'workspace' })
  assert.ok(wsPadRead.id.startsWith('ws_'))
  assert.equal(wsPadRead.scope, 'workspace')
  assert.equal(wsPadRead.content, 'ws note')

  // 3b. Verify workspace/graph/verify/read_image tools are ALWAYS registered (even with empty root)
  const requiredTools = [
    'read_file',
    'list_files',
    'search_files',
    'write_file',
    'edit_file',
    'run_command',
    'verify_changes',
    'read_image',
    'graph_query',
  ]
  const catWithRoot = await runStream({
    root,
    script: `return {
      all: codemode.search('').map(t => t.name),
      listDir: codemode.search('list_dir').map(t => t.name),
      grep: codemode.search('grep').map(t => t.name),
      shell: codemode.search('shell').map(t => t.name),
      graphSearch: codemode.search('graph_search').map(t => t.name),
    }`,
  })
  const catVal = catWithRoot.find((e) => e.event === 'result')?.value
  for (const name of requiredTools) {
    assert.ok(catVal.all.includes(name), `missing tool ${name}`)
  }
  assert.ok(catVal.listDir.includes('list_files'))
  assert.ok(catVal.grep.includes('search_files'))
  assert.ok(catVal.shell.includes('run_command'))
  assert.ok(catVal.graphSearch.includes('graph_query'))

  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root: '', active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })
  const noRootEvs = await runStream({
    root: '',
    script: `
      try { await codemode.read_file({ path: 'AGENTS.md' }); return { err: '' }; }
      catch (e) { return { err: String(e), hasDescribe: !!codemode.describe('read_file') }; }
    `,
  })
  const noRootVal = noRootEvs.find((e) => e.event === 'result')?.value
  assert.equal(noRootVal?.hasDescribe, true, 'read_file must stay registered even with empty root')
  assert.ok(noRootVal?.err.includes('No workspace folder selected'), noRootVal?.err)
  const emptyWsPad = await fetch(origin + '/api', {
    method: 'POST',
    headers: { origin, 'content-type': 'application/json', 'x-codey': token },
    body: JSON.stringify({ op: 'scratchpad_read', scope: 'workspace', thread: 't-1', root: '' }),
  })
  assert.equal(
    emptyWsPad.status,
    400,
    'workspace scratchpad with empty root must fail, not alias thread',
  )
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })

  // 4. Task primitives (add_task with dueTime/recurrence/order) — auto_review must NOT prompt
  const taskEvs = await runStream(
    {
      account: acc.id,
      root,
      messages: [{ role: 'user', content: 'test-tasks' }],
    },
    (ev) => {
      assert.fail('auto_review must auto-approve add_task, got approval for ' + ev.name)
    },
  )
  assert.ok(taskEvs.some((e) => e.event === 'task' && e.item.dueTime === '14:30'))
  assert.ok(taskEvs.some((e) => e.event === 'usage' && e.totalTokens > 0))

  // 4b. auto_review shell commands: safe command runs without prompt; risky command MUST prompt with reason
  const safeCmdEvs = await runStream(
    { root, script: `return await codemode.run_command({ command: 'echo auto-safe-ok' })` },
    (ev) => {
      assert.fail('auto_review must auto-approve safe command, got approval for ' + ev.name)
    },
  )
  const safeCmdRes = safeCmdEvs.find((e) => e.event === 'result')?.value
  assert.ok(
    String(safeCmdRes?.stdout || safeCmdRes?.output || JSON.stringify(safeCmdRes)).includes(
      'auto-safe-ok',
    ),
    JSON.stringify(safeCmdRes),
  )

  let riskyPrompted = false
  let riskyReason = ''
  const riskyCmdEvs = await runStream(
    {
      root,
      script: `try { await codemode.run_command({ command: 'git push --force' }); return { blocked: false }; } catch (e) { return { blocked: true, err: String(e) }; }`,
    },
    (ev) => {
      riskyPrompted = true
      riskyReason = ev.reason || ''
      return false
    },
  )
  assert.equal(riskyPrompted, true, 'auto_review must prompt on git push --force')
  assert.ok(riskyReason.length > 0, 'risky command approval must include a reason')
  assert.equal(riskyCmdEvs.find((e) => e.event === 'result')?.value?.blocked, true)

  // 5. Web fetch with untrusted nonce envelope + citation + auto_review sensitive prompt on localhost
  let promptedLocal = false
  const fetchEvs = await runStream(
    { account: acc.id, root, messages: [{ role: 'user', content: 'test-web-fetch' }] },
    (ev) => {
      promptedLocal = true
      assert.ok(ev.reason, 'auto_review must explain why localhost fetch needed approval')
      return true
    },
  )
  assert.equal(promptedLocal, true)
  assert.ok(fetchEvs.some((e) => e.event === 'citation' && e.item.id === 'C1'))
  const toolEv = fetchEvs.find((e) => e.event === 'tool' && e.name === 'web_fetch')
  const parsedTool = JSON.parse(toolEv.summary)
  assert.equal(parsedTool._untrusted, true)
  assert.ok(parsedTool.nonce.startsWith('codey_u_'))

  // 6. Graph query inside agent run + token savings telemetry
  const gEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-graph' }],
  })
  assert.ok(gEvs.some((e) => e.event === 'tool' && e.name === 'graph_query' && e.ok))

  // 6b. Task delete_task & list_tasks ready_only via Code Mode
  const cmEvs = await runStream({
    script: `
      const all = await codemode.list_tasks({});
      const target = all.find(t => t.title === 'Task Alpha');
      const blocked = await codemode.add_task({ title: 'Blocked Task', dependsOn: [target.id] });
      const ready = await codemode.list_tasks({ ready_only: true });
      const del = await codemode.delete_task({ id: blocked.id });
      return { hasAlpha: ready.some(t => t.id === target.id), blockedExcluded: !ready.some(t => t.id === blocked.id), deleted: del.deleted };
    `,
    root,
  })
  const cmResult = cmEvs.find((e) => e.event === 'result')?.value
  assert.equal(cmResult?.hasAlpha, true)
  assert.equal(cmResult?.blockedExcluded, true)
  assert.equal(cmResult?.deleted, true)

  const worker = await runStream(
    {
      account: acc.id,
      root,
      thread: '00000000-0000-0000-0000-000000000098',
      messages: [{ role: 'user', content: 'test-auto-worker' }],
    },
    () => false,
  )
  const reviews = worker.filter((e) => e.event === 'approval')
  assert.deepEqual(
    reviews.map((e) => e.args.path || e.args.command),
    ['package.json'],
    'Only the sensitive file should need review for an Auto worker',
  )
  assert.equal(reviews[0].subagent, worker.find((e) => e.event === 'subagent_start').id)
  assert.match(reviews[0].reason, /sensitive config/)
  const actions = worker.filter((e) => e.event === 'tool')
  assert.deepEqual(
    actions.map((e) => [e.name, e.approval, e.ok]),
    [
      ['write_file', 'auto', true],
      ['run_command', 'auto', true],
      ['verify_changes', 'auto', true],
      ['write_file', 'denied', false],
    ],
  )
  assert.match(actions[1].summary, /worker-auto-ok/)

  // 6c. Subagent run + persisted transcript audit
  const saEvs = await runStream({
    account: acc.id,
    root,
    thread: '00000000-0000-0000-0000-000000000099',
    messages: [{ role: 'user', content: 'test-subagent' }],
  })
  assert.equal(
    saEvs.find((e) => e.event === 'subagent_created')?.id,
    saEvs.find((e) => e.event === 'subagent_start')?.agent,
  )
  const saEnd = saEvs.find((e) => e.event === 'subagent_end')
  assert.ok(saEnd?.ok, 'subagent should complete ok')
  const saList = await rpc('subagent_list', { thread: '00000000-0000-0000-0000-000000000099' })
  assert.ok(saList.length >= 1)
  const saTr = await rpc('subagent_transcript', { id: saEnd.id })
  assert.ok(Array.isArray(saTr.transcript) && saTr.transcript.some((x) => x.tool === 'read_file'))

  const skills = await rpc('skills', { root })
  assert.ok(skills.some((s) => s.id === 'browser'))
  assert.ok(
    skills.some((s) => s.id === 'repo-tour' && s.name === 'Repo Tour'),
    'workspace SKILL.md must be discoverable',
  )
  const skillRun = await runStream({ root, script: "return await codemode.read_skill({id:'review'})" })
  assert.equal(skillRun.find((e) => e.event === 'result')?.value.id, 'review')
  const customSkillRun = await runStream({
    root,
    script: "return await codemode.read_skill({id:'repo-tour'})",
  })
  assert.match(
    customSkillRun.find((e) => e.event === 'result')?.value.steps || '',
    /trace the main entry point/,
  )
  // 6c2. .gitignore-aware search, multi-file apply_patch and LSP diagnostics
  const gitignoreRun = await runStream({
    root,
    script: `return {
      hidden: await codemode.search_files({query:'codey gitignore sentinel'}),
      shown: await codemode.search_files({query:'codey gitignore sentinel', include_ignored:true})
    }`,
  })
  const gitignoreVal = gitignoreRun.find((e) => e.event === 'result')?.value
  assert.equal(gitignoreVal?.hidden?.matches?.length ?? -1, 0, JSON.stringify(gitignoreVal))
  assert.ok(gitignoreVal?.shown?.matches?.length >= 1, JSON.stringify(gitignoreVal))
  const patchRun = await runStream({
    root,
    script: `return await codemode.apply_patch({patch:"*** Begin Patch\\n*** Add File: src/patched.txt\\n+patched line\\n*** Update File: AGENTS.md\\n@@\\n # Workspace Rules\\n+Always verify with apply_patch.\\n*** End Patch"})`,
  })
  const patchVal = patchRun.find((e) => e.event === 'result')?.value
  assert.equal(patchVal?.written, true, JSON.stringify(patchRun))
  assert.equal(await readFile(join(root, 'src/patched.txt'), 'utf8'), 'patched line\n')
  assert.match(await readFile(join(root, 'AGENTS.md'), 'utf8'), /verify with apply_patch/)
  await rpc('save', {
    kind: 'settings',
    item: {
      id: 'main',
      root,
      active: acc.id,
      approvalPolicy: 'auto_review',
      disabled: [],
      lspServers: [{ name: 'fake', extensions: ['.txt'], command: 'node', args: [fakeLsp] }],
      lspTimeoutMs: 3000,
    },
  })
  const lspEvs = await runStream({
    root,
    script: `return await codemode.write_file({path:'src/lsp-sample.txt', content:'bad token here'})`,
  })
  const lspVal = lspEvs.find((e) => e.event === 'result')?.value
  assert.equal(lspVal?.diagnostics?.errors, 1, JSON.stringify(lspVal))
  assert.equal(lspVal?.diagnostics?.items?.[0]?.message, 'Found bad token')
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })
  // 6d. Built-in browser (open -> click -> screenshot -> read_image -> close)
  const opened = await rpc('browser_action', { action: 'open', url: webUrl, allow_local: true })
  assert.ok(opened.title.includes('Codey Browser Demo'))
  if (opened.engine === 'cdp') {
    assert.ok(!JSON.stringify(opened.elements).includes('secret-fixture'))
    const preview = await rpc('browser_action', { action: 'frame' })
    assert.match(preview.screenshotDataUrl, /^data:image\/jpeg/)
    assert.equal((await rpc('browser_action', { action: 'frame', thread: 'other' })).closed, true)
    await rpc('browser_action', { action: 'control', manual: true })
    const blocked = await runStream({
      root,
      script:
        "try {await codemode.browser_snapshot({});return false} catch(e){return String(e).includes('taken control')}",
    })
    assert.equal(blocked.find((e) => e.event === 'result')?.value, true)
    await rpc('browser_action', { action: 'control', manual: false })
    const sized = await runStream({
      root,
      script: 'return await codemode.browser_resize({width:760,height:540})',
    })
    assert.equal(sized.find((e) => e.event === 'result')?.value.innerWidth, 760)
    const clicked = await rpc('browser_action', { action: 'click', target: '#btn' })
    assert.ok(clicked.text.includes('Clicked!'), 'CDP click must update DOM text')
    const shot = await rpc('browser_action', { action: 'screenshot' })
    assert.ok(shot.artifact_id, 'browser screenshot must create an artifact')
    const imgEvs = await runStream({
      root,
      script: `return await codemode.read_image({ artifact_id: ${JSON.stringify(shot.artifact_id)} })`,
    })
    const imgRes = imgEvs.find((e) => e.event === 'result')?.value
    assert.equal(imgRes?.attached, true, 'read_image(artifact_id) must attach screenshot')
    await rpc('browser_action', { action: 'close' })
  }
  console.log('Browser engine verified:', opened.engine)

  // 6e. Truncation auto-continuation & Subagent budget_reached -> resume_subagent & 70% soft budget warning
  const truncEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-truncation' }],
  })
  const truncText = truncEvs
    .filter((e) => e.event === 'text')
    .map((e) => e.text)
    .join('')
  assert.ok(truncText.includes('Item 23') && truncText.includes('Item 24 done.'), truncText)

  const resEvs = await runStream({
    account: acc.id,
    root,
    thread: '00000000-0000-0000-0000-000000000088',
    messages: [{ role: 'user', content: 'test-subagent-resume' }],
  })
  const subEnds = resEvs.filter((e) => e.event === 'subagent_end')
  assert.ok(subEnds.some((e) => e.status === 'budget_reached' && e.canResume === true))
  assert.ok(
    subEnds.some((e) => e.ok === true),
    'resumed subagent must complete ok',
  )

  // 6f. Tiered counts & subagent rollup + 70% soft warning + 95% extend_budget (allow + deny) + no-progress checkpoint
  const usageEv = saEvs.findLast((e) => e.event === 'usage' && !e.subagent)
  assert.ok(usageEv && usageEv.subagentCalls >= 1, 'parent usage must track subagentCalls')
  assert.ok(usageEv.readCalls >= 1, 'parent usage must track tiered readCalls')

  await rpc('save', {
    kind: 'settings',
    item: {
      id: 'main',
      root,
      active: acc.id,
      approvalPolicy: 'auto_review',
      disabled: [],
      sessionTokenBudget: 210,
    },
  })
  const bwEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-budget-warn' }],
  })
  assert.ok(
    bwEvs.some((e) => e.event === 'budget_warning' && e.stage === 'soft_70'),
    '70% soft_70 budget_warning must fire',
  )

  await rpc('save', {
    kind: 'settings',
    item: {
      id: 'main',
      root,
      active: acc.id,
      approvalPolicy: 'auto_review',
      disabled: [],
      sessionTokenBudget: 150,
    },
  })
  let sawExtAllow = false
  const extAllowEvs = await runStream(
    { account: acc.id, root, messages: [{ role: 'user', content: 'test-budget-extend' }] },
    (ev) => {
      if (ev.name === 'extend_budget') {
        sawExtAllow = true
        return true
      }
      return true
    },
  )
  assert.equal(sawExtAllow, true, '95% must prompt extend_budget approval')
  assert.ok(extAllowEvs.some((e) => e.event === 'budget_extended'))
  assert.ok(
    extAllowEvs
      .filter((e) => e.event === 'text')
      .map((e) => e.text)
      .join('')
      .includes('Extended and finished'),
  )

  let sawExtDeny = false
  const extDenyEvs = await runStream(
    { account: acc.id, root, messages: [{ role: 'user', content: 'test-budget-extend' }] },
    (ev) => {
      if (ev.name === 'extend_budget') {
        sawExtDeny = true
        return false
      }
      return true
    },
  )
  assert.equal(sawExtDeny, true)
  const cpBudget = extDenyEvs.find((e) => e.event === 'checkpoint')
  assert.ok(
    cpBudget?.item?.reason === 'budget' && cpBudget?.item?.artifactId,
    'deny must save checkpoint artifact',
  )

  await rpc('save', {
    kind: 'settings',
    item: {
      id: 'main',
      root,
      active: acc.id,
      approvalPolicy: 'auto_review',
      disabled: [],
      sessionTokenBudget: 0,
    },
  })
  const npEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-no-progress' }],
  })
  assert.ok(npEvs.some((e) => e.event === 'budget_warning' && e.kind === 'no_progress'))
  const cpNp = npEvs.find((e) => e.event === 'checkpoint')
  assert.ok(
    cpNp?.item?.reason === 'no_progress' && cpNp?.item?.artifactId,
    '4 stalled rounds must checkpoint',
  )

  // 6g. Auto context compaction: long multi-round turn compacts older turns and saves transcript artifact
  await rpc('save', {
    kind: 'settings',
    item: {
      id: 'main',
      root,
      active: acc.id,
      approvalPolicy: 'auto_review',
      disabled: [],
      contextWindow: 9000,
    },
  })
  const compactEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-context-compact' }],
  })
  const compacted = compactEvs.filter(
    (e) => e.event === 'context_compacted' && !e.subagent && e.droppedMessages >= 1,
  )
  assert.ok(compacted.length >= 1, 'long turn must drop older turns via context_compacted')
  assert.ok(compacted[0].beforeTokens > compacted[0].afterTokens, JSON.stringify(compacted[0]))
  assert.ok(compacted[0].artifactId, 'dropped transcript must be saved as an artifact')
  const compactText = compactEvs
    .filter((e) => e.event === 'text')
    .map((e) => e.text)
    .join('')
  assert.ok(
    compactText.includes('Context compaction run finished.'),
    'turn must continue after compaction',
  )
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })

  // 7. Background job & persistent schedule
  const sched = await rpc('schedule_save', {
    root,
    item: { name: 'Check', kind: 'command', target: 'echo harness-job-ok', interval_minutes: 60 },
  })
  assert.equal((await rpc('schedules_list')).length, 1)
  await rpc('schedule_run_now', { id: sched.id })
  const jobs = await rpc('jobs_list')
  assert.ok(jobs.length >= 1)
  let jlog
  for (let i = 0; i < 100; i++) {
    jlog = await rpc('job_read', { id: jobs[0].id, tail_lines: 40 })
    if (jlog.status !== 'running' && jlog.tail) break
    await delay(100)
  }
  assert.equal(jlog.status, 'done', jlog.tail)
  assert.match(jlog.tail, /harness-job-ok/)
  await rpc('schedule_delete', { id: sched.id })

  // 8. Usage Monitor stats
  const stats = await rpc('usage_stats', { range: 'day' })
  assert.ok(stats.totals.calls >= 3)
  assert.ok(stats.totals.toolCalls >= 3)
  assert.ok(stats.totals.tokensSaved > 0)

  const pausedChat = await rpc('save', {
    kind: 'threads',
    item: { title: 'Paused worker', root, account: acc.id, mode: 'agent', messages: [] },
  })
  const pause = await runStream({
    account: acc.id,
    root,
    thread: pausedChat.id,
    messages: [{ role: 'user', content: 'pause-for-panel' }],
  })
  const paused = pause.find((e) => e.event === 'subagent_end')
  assert.ok(paused?.canResume && paused.editsMade === 1, JSON.stringify(paused))
  const wrongChat = await runStream({
    account: acc.id,
    model: acc.model,
    root,
    thread: '00000000-0000-0000-0000-000000000099',
    resumeId: paused.id,
    messages: [{ role: 'user', content: 'Resume' }],
  })
  assert.ok(wrongChat.some((e) => e.event === 'error' && e.text.includes('original conversation')))
  await assert.rejects(
    rpc('subagent_rollback', { id: paused.id, root, thread: '00000000-0000-0000-0000-000000000099' }),
    /original conversation/,
  )

  // 9. UI verification: Monitor page, Tools Turbo 2nd confirmation modal, Panel tabs (zero overflow)
  browser = await chromium.launch({ channel: 'msedge', headless: true })
  const page = await browser.newPage({ viewport: { width: 1360, height: 860 } })
  const errs = []
  page.on('pageerror', (e) => errs.push(String(e)))
  await page.goto(origin)
  await page.locator('header [title="Settings"]').click()
  await page.locator('.settings-nav button').filter({ hasText: 'Monitor' }).click()
  await page.getByRole('heading', { name: 'Monitor & Usage' }).waitFor()
  await page.getByText('Saved by Graphify').waitFor()
  await page.locator('.monitor-tabs button').filter({ hasText: 'Tool Audit' }).click()
  await page.locator('.audit-item').first().waitFor()
  await page.locator('.monitor-tabs button').filter({ hasText: 'Jobs & Schedules' }).click()
  await page.getByText('Recurring Schedules (Scheduler)').waitFor()

  // Turbo 2nd confirmation modal
  await page.locator('.settings-nav button').filter({ hasText: 'Tools' }).click()
  await page.locator('.policy-option.turbo').click()
  await page.locator('dialog[open]').filter({ hasText: 'Confirm Turbo mode (2nd check)' }).waitFor()
  await page.getByRole('button', { name: 'I understand the risk · Enable Turbo' }).click()
  await page.locator('dialog').waitFor({ state: 'hidden' })
  assert.equal((await rpc('load')).settings.approvalPolicy, 'turbo')

  // Built-in panel tabs + composer policy quick switcher (Turbo requires 2nd confirmation)
  await rpc('save', {
    kind: 'settings',
    item: { id: 'main', root, active: acc.id, approvalPolicy: 'auto_review', disabled: [] },
  })
  // Default unlimited budget must NOT trigger budget_warning or extend_budget
  const defBudgetEvs = await runStream({
    account: acc.id,
    root,
    messages: [{ role: 'user', content: 'test-thinking-tools' }],
  })
  assert.equal(
    defBudgetEvs.some((e) => e.event === 'budget_warning'),
    false,
    'default unlimited budget must not warn',
  )
  assert.equal(
    defBudgetEvs.some((e) => e.event === 'approval' && e.name === 'extend_budget'),
    false,
    'default unlimited budget must not ask extend_budget',
  )
  assert.ok(defBudgetEvs.some((e) => e.event === 'thinking' && e.text.includes('Kiểm tra src/auth.rs')))

  await page.locator('aside nav button').filter({ hasText: 'New chat' }).click()
  await page.locator('header .folder').click()
  await page.locator('dialog input').first().fill(root)
  await page.locator('dialog button.primary').click()
  await page.locator('dialog[open]').waitFor({ state: 'hidden' })
  assert.equal(await page.locator('header .folder').getAttribute('title'), root)
  await page.locator('#message').fill('test-thinking-tools')
  await page.locator('#message').press('Enter')
  await page
    .locator('.prose')
    .filter({ hasText: 'Đã kiểm tra xong mã nguồn và quy tắc dự án.' })
    .waitFor()
  const thinkPill = page.locator('.thinking.done')
  await thinkPill.waitFor()
  assert.equal(await thinkPill.getAttribute('aria-expanded'), 'false', 'Thinked pill starts collapsed')
  assert.equal(await thinkPill.getAttribute('aria-label'), 'Thinked')
  assert.equal(await page.locator('.thinking-drawer').count(), 0)
  await thinkPill.click()
  assert.equal(await thinkPill.getAttribute('aria-expanded'), 'true')
  await page.locator('.thinking-drawer').filter({ hasText: 'Kiểm tra src/auth.rs' }).waitFor()
  const toolGroup = page.locator('details.tool-group')
  assert.equal(await toolGroup.count(), 1, '3 tool calls must group into 1 Level-1 tool-group')
  assert.equal(await toolGroup.getAttribute('open'), null, 'tool-group starts collapsed')
  await toolGroup.locator('> summary').click()
  assert.equal(
    await toolGroup.locator('details.tool-log').count(),
    3,
    'Level-2 tool-log rows inside group',
  )
  await delay(220)
  await page.screenshot({ path: 'qa-output/tool-group-thinking.png' })
  await toolGroup.locator('details.tool-log').first().locator('> summary').click()
  await toolGroup.locator('details.tool-log').first().locator('.tool-log-body pre').waitFor()
  await toolGroup.locator('> summary').click()
  assert.equal(await toolGroup.getAttribute('open'), null)
  await thinkPill.click()
  assert.equal(await thinkPill.getAttribute('aria-expanded'), 'false')
  assert.equal(await page.locator('.thinking-drawer').count(), 0)

  await page.locator('aside nav button').filter({ hasText: 'New chat' }).click()
  assert.equal(await page.locator('header .folder').getAttribute('title'), 'Select folder')
  await page.locator('header .folder').click()
  await page.locator('dialog input').first().fill(root)
  await page.locator('dialog button.primary').click()
  await page.locator('dialog[open]').waitFor({ state: 'hidden' })
  await page.locator('.composer .policy-btn').click()
  await page.locator('.pop.policy-pop button').filter({ hasText: 'Ask for Approve' }).click()
  assert.equal((await rpc('load')).settings.approvalPolicy, 'ask')
  await page.locator('.composer .policy-btn').click()
  await page.locator('.pop.policy-pop button').filter({ hasText: 'Turbo' }).click()
  await page
    .locator('dialog[open]:not(.approval-dock)')
    .filter({ hasText: 'Confirm Turbo mode (2nd check)' })
    .waitFor()
  await page.getByRole('button', { name: 'I understand the risk · Enable Turbo' }).click()
  await page.locator('dialog[open]:not(.approval-dock)').waitFor({ state: 'hidden' })
  assert.equal((await rpc('load')).settings.approvalPolicy, 'turbo')
  await page.locator('.composer .policy-btn').click()
  await page.locator('.pop.policy-pop button').filter({ hasText: 'Ask for Approve' }).click()
  assert.equal((await rpc('load')).settings.approvalPolicy, 'ask')

  // Inline approval dock must sit directly above .composer (not a centered modal)
  await page.locator('#message').fill('test-tasks')
  await page.locator('#message').press('Enter')
  const dock = page.locator('dialog.approval-dock[open]')
  await dock.waitFor()
  const dockGeometry = await page.evaluate(() => {
    const d = document.querySelector('dialog.approval-dock[open]')
    const c = document.querySelector('.composer')
    const dr = d.getBoundingClientRect()
    const cr = c.getBoundingClientRect()
    return {
      isModal: d.matches(':modal'),
      dockBottom: dr.bottom,
      composerTop: cr.top,
    }
  })
  assert.equal(dockGeometry.isModal, false, 'approval-dock must be inline non-modal')
  assert.ok(
    dockGeometry.dockBottom <= dockGeometry.composerTop + 2,
    `approval-dock (${dockGeometry.dockBottom}) must sit above composer (${dockGeometry.composerTop})`,
  )
  await dock.getByRole('button', { name: 'Allow once', exact: true }).click()
  await dock.waitFor({ state: 'hidden' })
  await page.locator('.prose').filter({ hasText: 'Hoàn tất kiểm thử harness v2.' }).waitFor()

  await page.locator('header [title="Open workspace panel"]').click()
  await page.locator('.panel-tabs button').filter({ hasText: 'Graph' }).click()
  await page.getByText('God nodes').waitFor()
  await page.locator('.panel-tabs button').filter({ hasText: 'Web' }).click()
  page.on('request', (req) => {
    if (req.url() === origin + '/api' && req.method() === 'POST') {
      const body = req.postDataJSON()
      if (body?.op === 'browser_action' && body.action === 'open')
        closeSession = () => rpc('browser_action', { thread: body.thread, action: 'close' })
    }
  })
  const address = page.locator('.browser-bar input')
  await address.fill(webUrl)
  await address.press('Enter')
  if (opened.engine === 'cdp') {
    const live = page.locator('.live-stage img')
    await live.waitFor()
    await page.getByRole('button', { name: 'Take control' }).click()
    await page.getByRole('button', { name: 'Hand back' }).waitFor()
    await page.locator('[title="Expand panel"]').click()
    await page.locator('.work-panel.expanded').waitFor()
    await page.locator('[title="Restore panel"]').click()
    await page.locator('[title="Phone"]').click()
    await page.waitForFunction(() => document.querySelector('.live-stage img')?.naturalWidth === 390)
    await page.locator('[title="Desktop"]').click()
    await page.waitForFunction(() => document.querySelector('.live-stage img')?.naturalWidth === 1280)
    await page.getByRole('button', { name: 'Hand back' }).click()
    await page.getByRole('button', { name: 'Take control' }).waitFor()
    const box = await live.boundingBox()
    await live.click({ position: { x: (box.width * 170) / 1280, y: (box.height * 220) / 800 } })
    await page.keyboard.type('Codey')
    await page.locator('.web-status').getByText('Codey', { exact: true }).waitFor({ timeout: 7000 })
    assert.ok((await page.locator('.browser-bar').boundingBox()).height < 56)
    await page.locator('[title="Fit to panel"]').click()
    await page.waitForFunction(
      () =>
        Math.abs(
          document.querySelector('.live-stage img').naturalWidth -
            document.querySelector('.live-stage').clientWidth,
        ) < 3,
    )
    await page.screenshot({ path: 'qa-output/browser-live.png' })
    const grip = page.locator('.dock-grip')
    await grip.press('ArrowRight')
    await page.waitForFunction(
      () =>
        Math.abs(
          document.querySelector('.live-stage img').naturalWidth -
            document.querySelector('.live-stage').clientWidth,
        ) < 3,
    )
    await page.setViewportSize({ width: 480, height: 780 })
    assert.ok((await page.locator('.work-panel').boundingBox()).width <= 480)
    await page.setViewportSize({ width: 1360, height: 860 })
    await page.locator('[title="Close panel"]').click()
    await page.locator('header [title="Open workspace panel"]').click()
    await live.waitFor()
    await page.locator('[title="Close browser session"]').click()
    await page.locator('.web-start').waitFor()
  }
  await page.locator('.panel-tabs [title="Skills"]').click()
  await page.locator('[title="Use skill · review"]').click()
  assert.ok((await page.locator('#message').inputValue()).startsWith('/skill review '))
  await page.locator('.panel-tabs button').filter({ hasText: 'Subagents' }).click()
  await page.locator('.subagents-panel').waitFor()
  await page.locator('.panel-tabs button').filter({ hasText: 'Memory' }).click()
  await page.locator('.memory-panel').waitFor()

  const overflow = await page.evaluate(() =>
    [...document.querySelectorAll('main,.page,.work-panel,body')]
      .filter((x) => x.scrollWidth > x.clientWidth + 1)
      .map((x) => x.className || x.tagName),
  )
  assert.deepEqual(overflow, [])
  await page.locator('aside [title="Paused worker"]').click()
  await page.locator('aside .recent.selected [title="Paused worker"]').waitFor()
  if (!(await page.locator('.panel-tabs').isVisible()))
    await page.locator('header [title="Open workspace panel"]').click()
  await page.locator('.panel-tabs button').filter({ hasText: 'Subagents' }).click()
  const panelWorker = page.locator('.sa-panel-card').filter({ hasText: 'Panel worker' })
  await page.locator('#message').fill('Unsent draft')
  const beforeResume = roundCounter
  await panelWorker.getByRole('button', { name: 'Resume', exact: true }).click()
  await page
    .locator('article.assistant:last-child .prose')
    .filter({ hasText: 'Item 24 done' })
    .waitFor({ timeout: 10000 })
  assert.equal(roundCounter, beforeResume + 1, 'resume should go directly to the saved agent')
  assert.equal(await page.locator('#message').inputValue(), 'Unsent draft')
  const finished = await rpc('subagent_transcript', { id: paused.id })
  assert.equal(finished.threadId, pausedChat.id)
  assert.ok(finished.ok && !finished.canResume && finished.editsMade === 1)
  const panelFile = join(root, 'src/panel.txt')
  assert.equal(await readFile(panelFile, 'utf8'), 'panel edit')
  await panelWorker.getByRole('button', { name: 'Undo', exact: true }).click()
  await page.getByText('Rolled back 1 file(s)', { exact: true }).waitFor({ timeout: 5000 })
  await assert.rejects(readFile(panelFile), { code: 'ENOENT' })
  assert.deepEqual(errs, [])
  console.log('Passed harness v2 E2E checks (rounds=' + roundCounter + ')')
} finally {
  await closeSession?.().catch(() => {})
  await browser?.close()
  if (child.exitCode === null && child.signalCode === null) child.kill()
  await closed
  mock.closeAllConnections()
  mock.close()
  webServer.closeAllConnections()
  webServer.close()
}
