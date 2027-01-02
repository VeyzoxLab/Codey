// Exercise the release binary and its embedded UI. No provider credentials are required.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { mkdir, mkdtemp, writeFile } from 'node:fs/promises'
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
const home = await mkdtemp(resolve('qa-output/regression-'))
const repository = join(home, 'repo')
const root = join(repository, 'selected')
await mkdir(root, { recursive: true })
const git = (...args) => execFileSync('git', args, { cwd: repository, windowsHide: true })
git('init', '--quiet')
const files = [
  ['other.txt', 'outside'],
  ['selected/.env', 'blocked'],
  ['selected/demo.txt', 'inside'],
]
for (const [path, label] of files) await writeFile(join(repository, path), label + ' staged\n')
git('add', '-f', ...files.map(([path]) => path))
for (const [path, label] of files) await writeFile(join(repository, path), label + ' edited\n')
await writeFile(join(root, 'second.txt'), 'second input\n')

const sdk = join(home, 'sdk')
await mkdir(sdk)
for (const dir of [root, sdk])
  await writeFile(join(dir, 'package.json'), JSON.stringify({ private: true }))
await writeFile(join(sdk, 'factor.cjs'), 'module.exports=7')
const routingGoal = 'Build and verify a small Node program'
const plannerHelperPrompt = 'Khảo sát second.txt cho Orchestrator'
const models = [
  {
    id: 'nova-base',
    supported_reasoning_efforts: ['minimal', 'future', 'high'],
    default_reasoning_effort: 'minimal',
  },
  { id: 'nova-code', supported_reasoning_efforts: ['low', 'turbo'] },
  { id: 'nova-mini' },
  {
    id: 'nova-pro',
    reasoning: { supported_efforts: null, default_effort: 'flexible', mandatory: true },
  },
]
const prompt = 'Rà soát và lập kế hoạch song song'
const jobs = [
  { agent: 'reviewer', prompt: 'Rà soát demo.txt' },
  { agent: 'planner', prompt: 'Lập kế hoạch cho second.txt' },
]
const requests = []
const outputs = []
let plannerHelperOk = false
let startReads
const readsReady = new Promise((resolve) => {
  startReads = resolve
})
const mock = createServer(async (req, res) => {
  const json = (body) =>
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(body))
  if (req.url === '/b/v1/models')
    return json({ data: [{ id: 'worker', supported_reasoning_efforts: ['low', 'high'] }] })
  if (req.url === '/a/v1/models') return json({ data: models })
  if (!req.url.endsWith('/chat/completions')) return res.writeHead(404).end()
  let raw = ''
  for await (const chunk of req) raw += chunk
  const body = JSON.parse(raw)
  requests.push({ path: req.url, model: body.model, reasoning_effort: body.reasoning_effort })
  const last = body.messages.at(-1)
  const routing = body.messages.some((m) => m.role === 'user' && m.content === routingGoal)
  let call
  let content = 'Đã hoàn tất đối chiếu'
  if (last.role === 'user' && last.content === routingGoal) {
    call = { name: 'create_subagent', arguments: JSON.stringify({ name: 'Planner Scout' }) }
  } else if (last.role === 'tool' && last.name === 'create_subagent' && routing) {
    const ids = body.messages
      .filter((m) => m.role === 'tool' && m.name === 'create_subagent')
      .map((m) => JSON.parse(m.content).id)
    call = {
      name: 'parallel_subagents',
      arguments: JSON.stringify({
        tasks: [{ agent: ids.at(-1), prompt: plannerHelperPrompt }],
      }),
    }
  } else if (last.role === 'user' && last.content === plannerHelperPrompt) {
    call = { name: 'read_file', arguments: JSON.stringify({ path: 'second.txt' }) }
  } else if (
    last.role === 'tool' &&
    last.name === 'read_file' &&
    body.messages.some((m) => m.role === 'user' && m.content === plannerHelperPrompt)
  ) {
    content = 'Scout thấy second input'
  } else if (last.role === 'tool' && last.name === 'parallel_subagents' && routing) {
    const results = JSON.parse(last.content).results || []
    plannerHelperOk = results.some(
      (item) => item.status === 'ok' && item.output?.includes('Scout thấy second input'),
    )
    content = plannerHelperOk ? 'Use factor from the approved SDK.' : 'Planner helper failed'
  } else if (last.role === 'user' && last.content?.includes('Execute report')) {
    content = last.content.includes('Result 42') ? 'Verified result 42' : 'Missing evidence'
  } else if (last.role === 'user' && last.content?.includes('Use factor from the approved SDK.')) {
    call = {
      name: 'write_file',
      arguments: JSON.stringify({
        path: 'answer.cjs',
        content: "console.log(6 * require(process.env.CODEY_SDK + '/factor.cjs'))",
      }),
    }
  } else if (last.name === 'write_file') {
    call = {
      name: 'verify_changes',
      arguments: JSON.stringify({
        command: 'node answer.cjs',
        sdk_path: sdk,
        justification: 'Read the shared factor module to verify the program.',
      }),
    }
  } else if (last.name === 'verify_changes') {
    const result = JSON.parse(last.content)
    outputs.push(result)
    content = result.passed ? 'Result ' + result.stdout.trim() : 'Verification failed'
  } else if (last.role === 'user' && last.content === prompt) {
    call = jobs.map((job) => ({
      name: 'create_subagent',
      arguments: JSON.stringify({ name: job.agent }),
    }))
  } else if (last.name === 'create_subagent') {
    const ids = body.messages
      .filter((m) => m.role === 'tool' && m.name === 'create_subagent')
      .map((m) => JSON.parse(m.content).id)
    call = {
      name: 'parallel_subagents',
      arguments: JSON.stringify({ tasks: jobs.map((job, i) => ({ ...job, agent: ids[i] })) }),
    }
  } else if (last.role === 'user' && jobs.some((j) => j.prompt === last.content)) {
    await readsReady
    const path = last.content === jobs[0].prompt ? 'demo.txt' : 'second.txt'
    call = { name: 'read_file', arguments: JSON.stringify({ path }) }
  } else if (last.role === 'tool') {
    outputs.push(JSON.parse(last.content))
  }
  const message = call
    ? {
        role: 'assistant',
        content: null,
        tool_calls: [call].flat().map((fn) => ({ id: randomUUID(), type: 'function', function: fn })),
      }
    : { role: 'assistant', content }
  return json({ choices: [{ index: 0, message, finish_reason: call ? 'tool_calls' : 'stop' }] })
})

const base = 'http://' + host + ':' + (await listen(mock))
const socket = createServer()
const port = await listen(socket)
await new Promise((ok) => socket.close(ok))
const origin = 'http://' + host + ':' + port
const child = spawn(
  resolve(process.env.CODEY_BIN || 'target/release/codey.exe'),
  ['--web', '--port', String(port)],
  {
    windowsHide: true,
    env: {
      ...process.env,
      CODEY_HOME: join(home, 'data'),
      CODEY_SUPABASE_URL: base,
      CODEY_SUPABASE_KEY: 'sb_publishable_fixture',
      NO_PROXY: host,
      no_proxy: host,
    },
  },
)
const closed = once(child, 'close')
let browser
try {
  browser = await chromium.launch({ channel: 'msedge', headless: true })
  const page = await browser.newPage({ viewport: { width: 1410, height: 900 } })
  page.setDefaultTimeout(8000)
  const errors = []
  const approvals = []
  page.on('pageerror', (err) => errors.push(String(err)))
  page.on('request', (request) => {
    if (request.url() !== origin + '/api') return
    const payload = request.postDataJSON()
    if (payload.op === 'approve') approvals.push(payload)
  })
  let document
  for (let i = 0; i < 100 && child.exitCode === null; i++) {
    document = await fetch(origin, { signal: AbortSignal.timeout(1000) }).catch(() => null)
    if (document) break
    await delay(75)
  }
  assert.ok(document?.ok, 'Timed out starting the local Codey server')
  const token = (await document.text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)?.[1]
  assert.ok(token, 'Build and embed the frontend before running UI checks')
  const rpc = async (op, payload = {}) => {
    const result = await fetch(origin + '/api', {
      method: 'POST',
      headers: { origin, 'content-type': 'application/json', 'x-codey': token },
      body: JSON.stringify({ op, ...payload }),
    })
    const response = await result.json()
    assert.equal(result.status, 200, response.error)
    return response
  }
  const save = (kind, item) => rpc('save', { kind, item })
  const saved = (kind, matches) =>
    page.waitForResponse((r) => {
      if (r.url() !== origin + '/api' || !r.ok()) return false
      const p = r.request().postDataJSON()
      return p.op === 'save' && p.kind === kind && matches(p.item)
    })
  const shot = async (name) => {
    await page.evaluate(() => document.fonts.ready)
    await delay(360)
    await page.screenshot({ path: 'qa-output/' + name + '.png' })
  }
  const a = await save('accounts', {
    name: 'Studio',
    provider: 'compatible',
    base: base + '/a/v1',
    model: 'nova-base',
  })
  const b = await save('accounts', {
    name: 'Personal',
    provider: 'ollama',
    base: base + '/b/v1',
    model: 'other',
  })
  await save('settings', {
    id: 'main',
    root: repository,
    active: b.id,
    approvalPolicy: 'strict',
    disabled: [],
  })
  const source = await save('threads', {
    title: 'Rà soát dự án',
    messages: [{ role: 'user', content: 'Kiểm tra thay đổi trong dự án.' }],
    account: a.id,
    root,
    mode: 'agent',
  })
  await page.goto(origin)
  await page.locator('header [title="Settings"]').click()
  await page.locator('.settings-nav button').filter({ hasText: 'Personalization' }).click()
  const instructions = page.locator('#settings-personal textarea').first()
  const unsaved = 'Reply in English with concise examples.'
  await instructions.fill(unsaved)
  await Promise.all([
    saved('settings', (item) => item.tone === 'concise'),
    page.locator('[aria-label="Response style"]').selectOption('concise'),
  ])
  await shot('settings')
  assert.equal(await instructions.inputValue(), unsaved)
  assert.equal((await rpc('load')).settings.instructions || '', '')

  const original = page.locator('aside [title="Rà soát dự án"]')
  const box = page.locator('#message')
  const model = page.locator('.model')
  const effortStrip = page.locator('.model-pop .effort-strip')
  const effort = (value) => effortStrip.locator(`button[data-effort="${value}"]`)
  const visibleEfforts = () =>
    effortStrip
      .locator('button[data-effort]')
      .evaluateAll((buttons) => buttons.map((button) => button.dataset.effort).filter(Boolean))
  const chooseEffort = async (id, value) => {
    await Promise.all([
      saved('accounts', (item) => item.id === a.id && item.effortByModel?.[id] === value),
      effort(value).click(),
    ])
    await effortStrip.locator(`button[data-effort="${value}"][aria-pressed="true"]`).waitFor()
  }
  const expectedEfforts = { 'nova-base': 'future', 'nova-code': 'turbo' }
  await original.click()
  assert.equal(await model.textContent(), 'nova-base')
  await model.click()
  await page.locator('.model-id[title="nova-code"]').waitFor()
  await effort('future').waitFor()
  assert.deepEqual(await visibleEfforts(), models[0].supported_reasoning_efforts)
  await chooseEffort('nova-base', 'future')
  await shot('model-picker')
  const search = page.locator('.model-search input')
  await search.fill('code')
  await Promise.all([
    saved('drafts', (item) => item.id === source.id && item.model === 'nova-code'),
    search.press('Enter'),
  ])
  assert.equal(await model.textContent(), 'nova-code')
  await model.click()
  await effort('turbo').waitFor()
  assert.deepEqual(await visibleEfforts(), models[1].supported_reasoning_efforts)
  await chooseEffort('nova-code', 'turbo')
  await page.keyboard.press('Escape')
  await effortStrip.waitFor({ state: 'detached' })
  assert.equal(await model.textContent(), 'nova-code')
  await page.reload()
  await original.click()
  assert.equal(await model.textContent(), 'nova-code')
  await model.click()
  await effortStrip.locator('button[data-effort="turbo"][aria-pressed="true"]').waitFor()
  assert.deepEqual(await visibleEfforts(), models[1].supported_reasoning_efforts)
  await page.keyboard.press('Escape')
  await effortStrip.waitFor({ state: 'detached' })
  const restored = (await rpc('load')).accounts.find((row) => row.id === a.id)
  assert.equal(restored.model, 'nova-base')
  assert.deepEqual(restored.effortByModel, expectedEfforts)
  await page.locator('header [title="Open workspace panel"]').click()
  await page.locator('.panel-tabs button').filter({ hasText: 'Git' }).click()
  const diff = page.locator('.git-diff-view')
  await diff.filter({ hasText: 'inside edited' }).waitFor()
  const excluded = /other\.txt|\.env|outside|blocked/
  assert.doesNotMatch(await page.locator('.git-files').innerText(), excluded)
  assert.doesNotMatch(await diff.innerText(), excluded)
  await page.getByRole('button', { name: 'Staged', exact: true }).click()
  await diff.filter({ hasText: '+inside staged' }).waitFor()
  assert.doesNotMatch(await diff.innerText(), excluded)
  const [reviewResponse] = await Promise.all([
    saved('threads', (item) => item.id !== source.id && item.mode === 'plan'),
    page.locator('.git-review-btn').click(),
  ])
  const review = await reviewResponse.json()
  assert.equal(review.root, root)
  assert.equal(review.account, a.id)
  assert.equal(review.model, 'nova-code')
  assert.equal(await model.textContent(), 'nova-code')
  assert.match(await box.inputValue(), /\+inside staged/)
  assert.doesNotMatch(await box.inputValue(), /inside edited/)
  assert.doesNotMatch(await box.inputValue(), excluded)
  assert.equal(requests.length, 0, 'Preparing a review must never submit the diff')

  await original.click()
  await box.fill(prompt)
  await box.press('Enter')
  await page.locator('article.assistant:last-child .bot[data-state="agent"] .helper').waitFor()
  startReads()
  const dialog = page.locator('dialog[open]')
  const allow = dialog.getByRole('button', { name: 'Allow once', exact: true })
  await dialog.filter({ hasText: '2 pending' }).waitFor()
  await dialog.locator('.bot[data-state="review"]').waitFor()
  await shot('approval')
  assert.equal(requests.length, 4, 'Both subagents should request their reads before approval')
  const first = (await dialog.innerText()).includes('demo.txt') ? 'demo.txt' : 'second.txt'
  const second = first === 'demo.txt' ? 'second.txt' : 'demo.txt'
  await dialog.filter({ hasText: first }).waitFor()
  await allow.click()
  await dialog.filter({ hasText: second }).waitFor()
  const [finished] = await Promise.all([
    saved(
      'threads',
      (item) =>
        item.id === source.id &&
        item.messages.at(-1)?.subagents?.length === 2 &&
        !item.messages.at(-1).pending,
    ),
    allow.click(),
  ])
  await page.locator('.prose').filter({ hasText: 'Đã hoàn tất đối chiếu' }).waitFor()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(approvals.length, 2)
  assert.notEqual(approvals[0].id, approvals[1].id)
  assert.ok(approvals.every((answer) => answer.allow))
  const reply = (await finished.json()).messages.at(-1)
  assert.ok(reply.subagents.every((task) => task.ok && task.tools === 1 && !task.running))
  assert.equal(requests.length, 7)
  for (const request of requests)
    assert.deepEqual(request, {
      path: '/a/v1/chat/completions',
      model: 'nova-code',
      reasoning_effort: 'turbo',
    })
  assert.ok(outputs.some((output) => output.content?.includes('inside edited')))
  assert.ok(outputs.some((output) => output.content?.includes('second input')))
  const persisted = await rpc('load')
  assert.equal(persisted.settings.active, b.id)
  assert.equal(persisted.accounts.find((row) => row.id === a.id).model, 'nova-base')
  assert.deepEqual(persisted.accounts.find((row) => row.id === a.id).effortByModel, expectedEfforts)
  assert.equal(persisted.threads.find((row) => row.id === source.id).model, 'nova-code')
  await page.locator('header [title="Settings"]').click()
  await page.locator('.settings-nav button').filter({ hasText: 'Models' }).click()
  await page
    .locator('.account-item')
    .filter({ hasText: 'Studio' })
    .locator('[title="Edit account"]')
    .click()
  const available = dialog.locator('select#model-id')
  const levels = dialog.getByLabel('Reasoning effort', { exact: true })
  await available.waitFor()
  assert.equal(await available.inputValue(), 'nova-base')
  assert.equal(await levels.inputValue(), 'future')
  await available.selectOption('nova-mini')
  assert.equal(await levels.count(), 0, 'No invented levels on ID-only models')
  await available.selectOption('nova-pro')
  const manual = dialog.getByLabel('Custom reasoning effort', { exact: true })
  assert.match(await manual.getAttribute('placeholder'), /flexible/)
  await manual.fill('scale2')
  await manual.fill('')
  await available.selectOption('nova-code')
  assert.equal(await levels.inputValue(), 'turbo')
  await levels.selectOption('')
  await available.selectOption('nova-base')
  assert.equal(await levels.inputValue(), 'future')
  await Promise.all([
    saved('accounts', (item) => item.id === a.id && item.effortByModel?.['nova-code'] === undefined),
    dialog.getByRole('button', { name: 'Save account', exact: true }).click(),
  ])
  assert.deepEqual((await rpc('load')).accounts.find((row) => row.id === a.id).effortByModel, {
    'nova-base': 'future',
  })
  assert.equal(requests.length, 7, 'Editing effort must not send a chat probe')
  await original.click()
  await model.click()
  await page.locator('.model-pop').getByText('Orchestrator', { exact: true }).click()
  const planner = dialog.locator('section').first()
  const executor = dialog.locator('section').last()
  await planner.locator('select').nth(1).selectOption('nova-base')
  await planner.getByLabel('Reasoning effort', { exact: true }).selectOption('high')
  await executor.locator('select').first().selectOption(b.id)
  await executor.locator('select').nth(1).selectOption('worker')
  await executor.getByLabel('Reasoning effort', { exact: true }).selectOption('low')
  await shot('orchestrator')
  await dialog.getByRole('button', { name: 'Use in this chat' }).click()
  assert.equal(requests.length, 7)
  await page.locator('.policy-btn').click()
  await Promise.all([
    saved('settings', (item) => item.approvalPolicy === 'auto_review'),
    page.locator('.policy-pop button').filter({ hasText: 'Auto Review' }).click(),
  ])
  const autoStart = approvals.length
  await box.fill(routingGoal)
  await box.press('Enter')
  await dialog.waitFor()
  assert.match(
    await dialog.innerText(),
    /verify_changes/,
    'Auto must approve the executor write before asking about SDK access',
  )
  await dialog.locator('.access-request').waitFor()
  await shot('sdk-request')
  await allow.click()
  await page.locator('.prose').filter({ hasText: 'Verified result 42' }).waitFor({ timeout: 20000 })
  assert.equal(plannerHelperOk, true, 'Planner helper should complete and return its report')
  assert.deepEqual(
    requests.slice(7).map((r) => [r.path, r.model, r.reasoning_effort]),
    [
      ['/a/v1/chat/completions', 'nova-base', 'high'],
      ['/a/v1/chat/completions', 'nova-base', 'high'],
      ['/a/v1/chat/completions', 'nova-base', 'high'],
      ['/a/v1/chat/completions', 'nova-base', 'high'],
      ['/a/v1/chat/completions', 'nova-base', 'high'],
      ...Array(3).fill(['/b/v1/chat/completions', 'worker', 'low']),
      ['/a/v1/chat/completions', 'nova-base', 'high'],
    ],
  )
  assert.equal(outputs.at(-1).stdout.trim(), '42')
  assert.equal(approvals.length - autoStart, 1, 'Only SDK access should require a decision under Auto')
  await model.click()
  await page.locator('.model-pop').getByText('Create subagent').click()
  await dialog.getByLabel('Name', { exact: true }).fill('Scout')
  const before = requests.length
  await dialog.getByRole('button', { name: 'Create subagent' }).click()
  await page.locator('.route-active').filter({ hasText: 'Scout' }).waitFor()
  assert.equal(requests.length, before)
  await box.fill('Inspect the answer')
  await box.press('Enter')
  await page.locator('.subagent-card').filter({ hasText: 'Scout' }).waitFor()
  await page
    .locator('article.assistant:last-child .prose')
    .filter({ hasText: 'Đã hoàn tất đối chiếu' })
    .waitFor()
  assert.equal(requests.length, before + 1)
  assert.equal(await page.locator('.route-active').count(), 0)
  assert.deepEqual(errors, [])
  console.log(
    'Passed model discovery, per-model effort, chat routing, scoped Git review, dirty settings and parallel approvals',
  )
} finally {
  startReads()
  await browser?.close()
  if (child.exitCode === null && child.signalCode === null) child.kill()
  await closed
  mock.closeAllConnections()
  mock.close()
}
