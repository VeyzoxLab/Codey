import { chromium } from 'playwright-core'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:net'
import { createServer as serveHttp } from 'node:http'
import { setTimeout as delay } from 'node:timers/promises'
import { mkdtemp, mkdir, readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

await mkdir('qa-output', { recursive: true })
const home = await mkdtemp(resolve('qa-output/test-'))
const portPicker = createServer()
portPicker.listen(0, '127.0.0.1')
await once(portPicker, 'listening')
const port = portPicker.address().port
portPicker.close()
const child = spawn(
  resolve(process.env.CODEY_BIN || 'target/release/codey.exe'),
  ['--web', '--port', String(port)],
  { windowsHide: true, env: { ...process.env, CODEY_HOME: home } },
)
const origin = 'http://127.0.0.1:' + port
const ollama = serveHttp((req, res) => {
  if (req.method !== 'GET' || req.url !== '/v1/models') return res.writeHead(404).end()
  res.writeHead(200, { 'content-type': 'application/json' })
  res.end(JSON.stringify({ data: [{ id: 'qwen3:8b' }] }))
})
ollama.listen(0, '127.0.0.1')
await once(ollama, 'listening')
let browser
try {
  browser = await chromium.launch({ channel: 'msedge', headless: true })
  const page = await browser.newPage({ viewport: { width: 1410, height: 900 }, deviceScaleFactor: 1 })
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e)
    console.log('pageerror', String(e))
  })
  page.on('console', (m) => {
    if (m.type() === 'error') console.log('console', m.text())
  })
  page.on('response', (r) => {
    if (!r.ok()) errors.push([r.status(), r.url()])
  })
  page.setDefaultTimeout(6000)
  const shot = async (name) => {
    await page.evaluate(() => document.fonts.ready)
    await delay(380)
    await page.screenshot({ path: 'qa-output/' + name + '.png' })
    const overflow = await page.evaluate(() =>
      [...document.querySelectorAll('.home,.page,.composer,main,.scroll,dialog,body')]
        .filter((x) => x.scrollWidth > x.clientWidth + 1)
        .map((x) => x.className || x.tagName),
    )
    assert.deepEqual(overflow, [])
  }
  const button = (name) => page.getByRole('button', { name, exact: true })
  const nav = (name) => page.locator('aside nav button').filter({ hasText: name }).first().click()
  const settingsNav = async (name) => {
    await page.locator('header [title="Settings"]').click()
    await page.locator('.settings-nav button').filter({ hasText: name }).first().click()
  }
  await page.goto(origin)
  await page.locator('#message').waitFor()
  const loaded = async () =>
    page.evaluate(async () => {
      const origin = location.origin
      return (
        await fetch('/api', {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            'x-codey': document.querySelector('meta[name=codey]').content,
            origin,
          },
          body: JSON.stringify({ op: 'load' }),
        })
      ).json()
    })
  const checkImages = async () => {
    const failures = await page.locator('img').evaluateAll(async (imgs) => {
      await Promise.allSettled(imgs.map((i) => i.decode()))
      return imgs.filter((i) => i.naturalWidth === 0).map((i) => i.src)
    })
    assert.deepEqual(failures, [])
  }
  assert.equal((await loaded()).tasks.length, 0)
  assert.equal(
    await (await fetch(origin + '/mark.svg')).text(),
    await readFile('public/mark.svg', 'utf8'),
  )
  await checkImages()
  await page.locator('.greeting .robot .eyes').waitFor()
  assert.equal(await page.locator('.brand .codey-logo path').count(), 2)
  assert.ok(Math.abs((await page.locator('.brand .codey-logo svg').boundingBox()).width - 32) < 0.01)
  await shot('home-empty')
  const quick = page.getByLabel("Quick add today's task")
  await quick.fill('Review changes before release')
  await quick.press('Enter')
  await page.locator('.today .task-title').waitFor()
  await page.locator('.today .checkbox').click()
  await page.locator('.today .complete').waitFor()
  for (const [title, tag] of [
    ['Prepare team demo', 'Codey'],
    ['Write install docs', 'Website'],
  ]) {
    await page.locator('.today [title="Add task"]').click()
    await page.getByPlaceholder('What needs to be done?').fill(title)
    await page.getByPlaceholder('Select or create tag').fill(tag)
    await page.locator('dialog button.primary').click()
    await page.locator('dialog').waitFor({ state: 'hidden' })
  }
  await page.mouse.move(0, 0)
  await shot('home')
  await page.setViewportSize({ width: 1152, height: 720 })
  await shot('laptop')
  await page.setViewportSize({ width: 390, height: 844 })
  await shot('phone')
  assert.ok(await page.locator('.model .ellipsis').evaluate((el) => el.scrollWidth <= el.clientWidth))
  await page.locator('.model').click()
  await shot('phone-select')
  await page.keyboard.press('Escape')
  await page.setViewportSize({ width: 1270, height: 810 })
  await page.locator('.suggestions button').first().click()
  await page.getByPlaceholder('What needs to be done?').fill('Write Codey docs')
  await shot('task')
  await page.locator('dialog button.primary').click()
  await nav('Tasks')
  await page.getByRole('checkbox', { name: 'Write Codey docs' }).click()
  await button('Done').click()
  await page.getByRole('checkbox', { checked: true }).first().waitFor()
  await nav('New chat')
  await page.locator('#message').fill('/todo Prepare meeting')
  await page.keyboard.press('Enter')
  await page.locator('.prose').filter({ hasText: 'Added' }).waitFor()
  await page.locator('#message').fill('/today')
  await page.keyboard.press('Enter')
  await page.locator('.prose').filter({ hasText: 'Tasks due' }).waitFor()
  await shot('thread')
  await settingsNav('Models')
  await shot('providers')
  await checkImages()
  const catalog = page.locator('.provider-list button')
  assert.equal(await catalog.count(), 41)
  assert.equal(await catalog.filter({ hasText: 'GitHub Models' }).count(), 0)
  for (const name of ['Login with ChatGPT', 'OpenRouter', 'Google']) {
    await button(name).click()
    await page.locator('.account-form').waitFor()
    await checkImages()
    if (name === 'Login with ChatGPT') {
      await page.getByRole('tab', { name: 'Device code' }).click()
      await page.locator('dialog button.primary').filter({ hasText: 'Get device code' }).waitFor()
      await page.getByRole('tab', { name: 'Browser' }).click()
      await shot('chatgpt-login')
    }
    await page.keyboard.press('Escape')
  }
  await page.locator('.provider-list button').filter({ hasText: 'Ollama' }).click()
  await page.locator('dialog input[type=url]').fill('http://127.0.0.1:' + ollama.address().port + '/v1')
  await page.locator('dialog button.primary').click()
  await page.locator('dialog').waitFor({ state: 'hidden' })
  await settingsNav('Connections')
  await button('MCP · HTTP Use a Streamable HTTP server.')
    .or(page.locator('.row.full').filter({ hasText: 'MCP · HTTP' }))
    .first()
    .click()
  await page.keyboard.press('Escape')
  await settingsNav('Tools')
  await button('Run code').click()
  await page.locator('.output').filter({ hasText: 'Prepare meeting' }).waitFor()
  await shot('tools')
  await page.locator('.editor textarea').fill('return await codemode.add_task({title:"Check approval"})')
  await button('Run code').click()
  await button('Allow once').click()
  await page.locator('.output').filter({ hasText: 'Check approval' }).waitFor()
  await page.reload()
  await nav('Tasks')
  await page.getByText('Check approval', { exact: true }).waitFor()
  await shot('tasks')
  await page.keyboard.press('Control+k')
  await page.getByRole('searchbox').fill('meeting')
  await page.locator('dialog').getByText('Prepare meeting', { exact: true }).waitFor()
  await page.keyboard.press('Escape')
  await nav('New chat')
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.locator('.mode').click()
  await page.getByText('Chat only, without tools').click()
  assert.equal(await page.locator('.mode').textContent(), 'Chat')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.locator('.model').click()
  await page.evaluate(() => document.getAnimations().forEach((a) => (a.playbackRate = 0.1)))
  await page.keyboard.press('Escape')
  await page.locator('.model').click()
  await page.locator('.model-pop button').filter({ hasText: 'Local command' }).click()
  await page.locator('.model').filter({ hasText: 'Local' }).waitFor()
  await page.setViewportSize({ width: 360, height: 640 })
  await shot('small')
  await page.setViewportSize({ width: 1280, height: 810 })
  await page.locator('header [title="Settings"]').click()
  await checkImages()
  await shot('sync-options')
  await page.locator('.settings-nav').getByText('Data').click()
  const before = await loaded()
  const fallbackAccount = before.accounts[0].id
  const fallbackModel = 'example/long-model-name-for-a-backup-2026'
  assert.equal(fallbackAccount.length, 36)
  await page.locator('#settings-data input[type=file]').setInputFiles({
    name: 'backup.json',
    mimeType: 'application/json',
    buffer: Buffer.from(
      JSON.stringify({
        projects: [{ id: '77bf687a-ab45-43f2-a894-c3627f008431', name: 'Restored', root: 'C:\\' }],
        projectTasks: [
          {
            id: 'c4471a93-de3d-41a3-ac4f-33f1bcda7fb3',
            projectId: '77bf687a-ab45-43f2-a894-c3627f008431',
            title: 'Test backup',
          },
        ],
        settings: {
          fallbackAccount,
          fallbackModel,
          approvalPolicy: 'auto_edit',
          loadProjectRules: false,
          rememberDrafts: false,
          disabled: ['list_tasks'],
          name: 'An',
        },
      }),
    ),
  })
  await page.locator('.toast').filter({ hasText: 'Imported' }).waitFor()
  const after = await loaded()
  assert.equal(after.projects.find((p) => p.name === 'Restored').root, '')
  assert.equal(
    after.projectTasks.find((t) => t.title === 'Test backup').projectId,
    '77bf687a-ab45-43f2-a894-c3627f008431',
  )
  assert.equal(after.settings.name, 'An')
  assert.equal(after.settings.fallbackAccount, fallbackAccount)
  assert.equal(after.settings.fallbackModel, fallbackModel)
  for (const key of ['approvalPolicy', 'loadProjectRules', 'rememberDrafts', 'disabled'])
    assert.deepEqual(after.settings[key], before.settings[key])
  assert.deepEqual(after.drafts, before.drafts)
  await page.locator('.settings-nav').getByText('General').click()
  // Live language switcher: English -> Tiếng Việt -> English
  await page.getByLabel('App language', { exact: true }).selectOption('vi')
  await page.locator('aside nav button').filter({ hasText: 'Chat mới' }).first().waitFor()
  await page.getByLabel('Ngôn ngữ ứng dụng', { exact: true }).selectOption('en')
  await page.locator('aside nav button').filter({ hasText: 'New chat' }).first().waitFor()
  await page.getByLabel('Theme', { exact: true }).selectOption('light')
  await page.locator('html[data-theme=light]').waitFor()
  await settingsNav('Models')
  await shot('providers-light')
  await nav('New chat')
  await shot('home-light')
  await page.setViewportSize({ width: 390, height: 750 })
  await page.keyboard.press('Control+,')
  await shot('sync-mobile')
  await page.locator('.settings-nav').getByText('Agent').click()
  await shot('agent-mobile')
  // Start with two persisted chats, including one never opened before backup.
  await page.setViewportSize({ width: 1410, height: 900 })
  await page.evaluate(async () => {
    for (const title of ['History test', 'Unopened chat']) {
      const messages = Array.from({ length: 65 }, (_, i) => ({
        role: 'user',
        content: title + ' · Điện ' + i,
        time: Date.now(),
      }))
      const res = await fetch('/api', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-codey': document.querySelector('meta[name=codey]').content,
        },
        body: JSON.stringify({ op: 'save', kind: 'threads', item: { title, messages } }),
      })
      if (!res.ok) throw new Error(await res.text())
    }
  })
  await page.reload()
  await page.locator('#message').waitFor()
  await page.keyboard.press('Control+k')
  await page.locator('dialog input').first().fill('điện 64')
  await page.locator('dialog').getByText('History test', { exact: true }).click()
  await page.getByText('History test · Điện 64', { exact: true }).waitFor()
  const oldest = page.getByText('History test · Điện 0', { exact: true })
  assert.equal(await oldest.count(), 0)
  await button('Show earlier messages').click()
  await oldest.waitFor()
  await settingsNav('Data')
  const download = page.waitForEvent('download')
  await button('Export data (JSON)').click()
  const backup = JSON.parse(await readFile(await (await download).path(), 'utf8'))
  for (const title of ['History test', 'Unopened chat']) {
    assert.equal(backup.threads.find((t) => t.title === title).messages.length, 65)
  }
  await settingsNav('Monitor')
  await page.getByText('Custom model pricing', { exact: true }).click()
  const rates = { provider: 'compatible', model: 'alias', input: '1', output: '2', cached: '0.25' }
  for (const [name, value] of Object.entries(rates))
    await page.locator('.monitor-page input[name="' + name + '"]').fill(value)
  await button('Save rate').click()
  await page.getByText('Pricing updated', { exact: true }).waitFor()
  assert.deepEqual((await loaded()).settings.modelPricing.compatible.alias, {
    input: 1,
    output: 2,
    cached: 0.25,
  })
  assert.deepEqual(errors, [])
  console.log('UI checks passed')
} finally {
  ollama.closeAllConnections()
  ollama.close()
  await browser?.close()
  child.kill()
}
