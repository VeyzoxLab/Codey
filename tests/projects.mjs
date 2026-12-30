import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdir, mkdtemp } from 'node:fs/promises'
import { createServer } from 'node:net'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'

await mkdir('qa-output', { recursive: true })
const home = await mkdtemp(resolve('qa-output/projects-'))
const picker = createServer()
picker.listen(0, '127.0.0.1')
await once(picker, 'listening')
const { port } = picker.address()
await new Promise((done) => picker.close(done))
const child = spawn(
  resolve(process.env.CODEY_BIN || 'target/release/codey.exe'),
  ['--web', '--port', String(port)],
  { windowsHide: true, env: { ...process.env, CODEY_HOME: home } },
)

let browser
try {
  browser = await chromium.launch({ channel: 'msedge', headless: true })
  const page = await browser.newPage({
    viewport: { width: 1376, height: 880 },
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(8000)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  const dialog = page.locator('dialog[open]')
  const send = async (text) => {
    await page.locator('#message').fill(text)
    await page.locator('#message').press('Enter')
    await page.locator('article.assistant .prose').last().waitFor()
  }
  const aside = page.locator('aside')
  const root = resolve(home, 'demo')
  await mkdir(root)
  await page.goto('http://127.0.0.1:' + port)
  await aside.getByTitle('New project').click()
  await dialog.locator('input').first().fill('Demo')
  await dialog.locator('input').last().fill(root)
  await dialog.locator('button.primary').click()
  await page.getByRole('heading', { name: 'Demo' }).waitFor()
  await send('/todo ship build')
  await aside.getByText('New project chat').click()
  await page
    .locator('.today .task-title')
    .filter({ hasText: 'ship build' })
    .waitFor()
    .then(async () => {
      assert.equal(await page.locator('.today .task-title').first().textContent(), 'ship build')
    })
  await send('/today')
  assert.match(await page.locator('.prose').last().innerText(), /ship build/)
  assert.equal(await aside.locator('.project-children .recent').count(), 2)
  await aside.getByText('New project chat').click()
  await page.locator('#message').fill('draft in demo')
  await page.screenshot({ path: 'qa-output/projects.png' })
  await aside.locator('.new-chat').click()
  assert.equal(await page.locator('#message').inputValue(), '')
  assert.equal(await page.locator('header .folder').getAttribute('title'), 'Select folder')
  await send('/today')
  assert.doesNotMatch(await page.locator('.prose').last().innerText(), /ship build/)
  await page.getByTitle('Conversation options').click()
  await dialog.locator('select').selectOption({ label: 'Demo' })
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.locator('header .folder').getAttribute('title'), root)
  await page.reload()
  await aside.getByTitle('Demo', { exact: true }).click()
  assert.equal(await page.locator('#message').inputValue(), 'draft in demo')
  assert.equal(await page.locator('.project-chats .recent').count(), 3)
  await aside.getByText('To-do', { exact: true }).click()
  await page.locator('.task-title').filter({ hasText: 'ship build' }).waitFor()
  await aside.getByText('Tasks', { exact: true }).click()
  assert.equal(await page.locator('.task-title').count(), 0)
  assert.deepEqual(errors, [])
  console.log('Projects: navigation, scoped tasks, draft isolation, thread move and reload passed')
} finally {
  await browser?.close()
  child.kill()
}
