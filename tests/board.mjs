import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdir, mkdtemp } from 'node:fs/promises'
import { createServer } from 'node:net'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'

await mkdir('qa-output', { recursive: true })
const home = await mkdtemp(resolve('qa-output/board-'))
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
  const title = 'Chuẩn bị bản phát hành'
  const project = 'Ứng dụng di động'
  const note = 'Kiểm tra liên kết trên trang tải về.'
  const step1 = 'Chốt phiên bản'
  const step2 = 'Viết ghi chú'
  const dialog = page.locator('dialog[open]')
  const button = (name) => page.getByRole('button', { name, exact: true })
  const select = (name) => page.getByRole('combobox', { name, exact: true })
  const checkbox = (name) => page.getByRole('checkbox', { name, exact: true })
  const lane = (status) => page.locator('.task-lane[data-status="' + status + '"]')
  const card = (status) => lane(status).locator('.task-card').filter({ hasText: title })
  const navTasks = () =>
    page.locator('aside nav button').filter({ hasText: 'Tasks' }).first().click()
  const saveDialog = async () => {
    await dialog.locator('button.primary').click()
    await dialog.waitFor({ state: 'hidden' })
  }
  const checkLayout = async (file) => {
    await page.evaluate(() => document.fonts.ready)
    const overflow = await page.evaluate(() =>
      [...document.querySelectorAll('main,.scroll,.page,.task-board,.task-lane,.task-card,dialog,body')]
        .filter((el) => el.scrollWidth > el.clientWidth + 1)
        .map((el) => el.className || el.tagName),
    )
    assert.deepEqual(overflow, [], 'Unexpected horizontal overflow in ' + file)
    await page.screenshot({ path: 'qa-output/' + file + '.png' })
  }

  await page.goto('http://127.0.0.1:' + port)
  await page.locator('#message').waitFor()
  await page.keyboard.press('Control+j')
  await dialog.getByPlaceholder('What needs to be done?').fill(title)
  await dialog.getByPlaceholder('Select or create tag').fill(project)
  await dialog.locator('textarea').fill(note)
  const newStep = dialog.getByLabel('New subtask title', { exact: true })
  await newStep.fill(step1)
  await newStep.press('Enter')
  await checkbox(step1).click()
  await newStep.fill(step2)
  await dialog.getByTitle('Add subtask', { exact: true }).click()
  await newStep.fill('Temp item')
  await newStep.press('Enter')
  await button('Delete subtask 3').click()
  await checkLayout('board-dialog')
  await saveDialog()

  await navTasks()
  await checkbox(title).waitFor()
  await select('Filter by tag').selectOption(project)
  await page.getByRole('heading', { name: project, exact: true }).waitFor()
  assert.equal(await page.locator('.task-row').count(), 1)
  await page.locator('.tasks-head .primary').click()
  assert.equal(await dialog.getByPlaceholder('Select or create tag').inputValue(), project)
  await dialog.getByPlaceholder('What needs to be done?').fill('Bàn giao thiết kế')
  await saveDialog()
  await select('Sort by').selectOption('title')
  await page.locator('.tasks-organize span').filter({ hasText: 'Title A–Z' }).waitFor()
  assert.deepEqual(await page.locator('.task-row .task-title').allTextContents(), [
    'Bàn giao thiết kế',
    title,
  ])

  await button('Board').click()
  await card('todo').waitFor()
  await card('todo').dragTo(lane('doing'))
  await card('doing').waitFor()
  assert.equal(await card('todo').count(), 0)
  assert.equal(await card('doing').locator('.task-steps').innerText(), '1/2')
  await select('Filter by tag').selectOption({ value: '' })
  await page.getByRole('heading', { name: 'Tasks', exact: true }).waitFor()
  await card('doing').waitFor()
  await checkLayout('board')
  await page.setViewportSize({ width: 360, height: 760 })
  await checkLayout('board-mobile')
  await page.setViewportSize({ width: 1376, height: 880 })

  // Move through the native selector without drag or mouse input.
  const status = select('Status for ' + title)
  await status.focus()
  await page.keyboard.press('ArrowDown')
  await card('done').waitFor()
  assert.equal(await status.inputValue(), 'done')
  await page.reload()
  await navTasks()
  await card('done').waitFor()
  assert.equal(await select('Sort by').inputValue(), 'title')
  await button('List').click()
  await button('Done').click()
  assert.equal(await checkbox(title).isChecked(), true)
  await checkbox(title).click()
  await checkbox(title).waitFor({ state: 'hidden' })
  await button('Open').click()
  assert.equal(await status.inputValue(), 'todo')

  await page.keyboard.press('Control+i')
  await page.locator('#message').fill('Unsent draft text')
  await page.keyboard.press('Control+k')
  await dialog.getByRole('searchbox').fill('trang tải về')
  await dialog.getByText(title, { exact: true }).click()
  assert.equal(await dialog.getByRole('checkbox', { name: step1 }).isChecked(), true)
  assert.equal(await dialog.getByRole('checkbox', { name: step2 }).isChecked(), false)
  assert.equal(await dialog.getByRole('checkbox').count(), 2)
  await dialog.getByLabel('Subtask 2 title', { exact: true }).fill('Viết ghi chú cho Android')
  await button('Send to Agent').click()
  await dialog.waitFor({ state: 'hidden' })
  await page.locator('.chat-view').waitFor()
  const draft = page.locator('#message')
  await draft.waitFor()
  const text = await draft.inputValue()
  for (const value of [title, project, note, 'Viết ghi chú cho Android']) {
    assert.ok(text.includes(value), 'Missing task context in agent draft: ' + value)
  }
  assert.ok(!text.includes(step1), 'Completed steps should not be assigned again')
  assert.equal(await page.locator('.mode').textContent(), 'Agent')
  await page.keyboard.press('Control+i')
  assert.equal(await page.locator('#message').inputValue(), 'Unsent draft text')
  assert.deepEqual(errors, [])
  console.log('Board, project filtering, sorting, task editor, search and agent draft checks passed')
} finally {
  await browser?.close()
  child.kill()
}
