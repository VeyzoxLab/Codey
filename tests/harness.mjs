import { createServer as http } from 'node:http'
import { readFile, writeFile } from 'node:fs/promises'
import { chromium } from 'playwright-core'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:net'
import { setTimeout as delay } from 'node:timers/promises'
import { mkdtemp, mkdir } from 'node:fs/promises'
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
let browser, page, release
const calls = [],
  sentModels = []
const mock = http(async (req, res) => {
  if (req.method === 'GET' && req.url === '/v1/models') {
    res.writeHead(200, { 'content-type': 'application/json' })
    return res.end(JSON.stringify({ data: [{ id: 'local-test' }, { id: 'queued-model' }] }))
  }
  let text = ''
  for await (const chunk of req) text += chunk
  const body = JSON.parse(text)
  const last = body.messages.at(-1)
  const prompt = last.content
  calls.push(last)
  sentModels.push(body.model)
  if (prompt === 'Mô phỏng lỗi mô hình') {
    res.writeHead(400, { 'content-type': 'application/json' })
    return res.end(JSON.stringify({ error: { message: 'Mô hình không khả dụng' } }))
  }
  res.writeHead(200, { 'content-type': 'text/event-stream' })
  const part = (delta, finish_reason = null) =>
    res.write('data: ' + JSON.stringify({ choices: [{ index: 0, delta, finish_reason }] }) + '\n\n')
  if (prompt === 'Tổng hợp công việc trong tuần' || last.role === 'tool') {
    await new Promise((ok) => {
      release = ok
      res.on('close', ok)
    })
  }
  if (prompt === 'Lập kế hoạch ra mắt' || prompt === 'Chờ để dừng' || prompt === 'Bản dài') {
    part({
      content: prompt === 'Bản dài' ? 'Một đoạn trả lời dài.\n\n'.repeat(42) : 'Đang đọc yêu cầu… ',
    })
    await new Promise((ok) => {
      release = ok
      res.on('close', ok)
    })
  }
  if (typeof prompt === 'string' && prompt.startsWith('Sửa tiêu đề') && last.role === 'user') {
    part(
      {
        tool_calls: [
          {
            id: 'edit-1',
            type: 'function',
            index: 0,
            function: {
              name: 'write_file',
              arguments: JSON.stringify({
                path: 'intro.md',
                content: '# Bắt đầu với Codey\n\nMở ứng dụng và chọn mô hình AI.\n',
              }),
            },
          },
        ],
      },
      'tool_calls',
    )
  } else
    part(
      {
        content:
          last.role === 'tool'
            ? 'Đã cập nhật tiêu đề và hướng dẫn trong **intro.md**.'
            : typeof prompt === 'string'
              ? 'Đã nhận ' + prompt
              : 'Đã nhận ảnh',
      },
      'stop',
    )
  res.end('data: [DONE]\n\n')
})
mock.listen(0, '127.0.0.1')
await once(mock, 'listening')

try {
  browser = await chromium.launch({ channel: 'msedge', headless: true })
  page = await browser.newPage({
    viewport: { width: 1410, height: 900 },
    deviceScaleFactor: 1,
    reducedMotion: 'no-preference',
  })
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e)
    console.log('pageerror', String(e))
  })
  page.on('console', (m) => {
    if (m.type() === 'error') console.log('console', m.text())
  })
  page.on('response', (r) => {
    if (!r.ok()) console.log(r.status(), r.url())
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

  const root = resolve(home, 'workspace')
  await mkdir(root)
  const file = resolve(root, 'intro.md')
  const original = '# Giới thiệu\n\nChọn một tài khoản.\n'
  await writeFile(file, original)
  const token = (await (await fetch(origin)).text()).match(/<meta\s+name="codey"\s+content="([^"]+)"/)[1]
  const rpc = async (op, data = {}) => {
    const res = await fetch(origin + '/api', {
      method: 'POST',
      headers: { origin, 'content-type': 'application/json', 'x-codey': token },
      body: JSON.stringify({ op, ...data }),
    })
    const result = await res.json()
    assert.equal(res.status, 200, result.error)
    return result
  }
  const account = await rpc('save', {
    kind: 'accounts',
    item: {
      provider: 'compatible',
      name: 'Local test',
      model: 'local-test',
      base: 'http://127.0.0.1:' + mock.address().port + '/v1',
    },
  })
  await rpc('save', { kind: 'settings', item: { id: 'main', root, disabled: [], active: account.id } })
  const box = page.locator('#message')
  const send = async (text) => {
    await box.fill(text)
    await box.press('Enter')
  }
  const reply = async (text) => page.locator('.prose').filter({ hasText: text }).last().waitFor()
  const title = (s) => page.locator('[title="' + s + '"]')
  const byline = page.locator('article.assistant:last-child .byline')
  const mascot = (state) => byline.locator(`.bot[data-state="${state}"]`).waitFor()
  await page.goto(origin)
  await page.locator('.greeting .bot[data-state="idle"] .robot').waitFor()
  // Simulate speech events with microphone capture disabled. Hold the attachment read
  // until React has rendered the pending state even on a fast machine.
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'mediaDevices', { value: undefined, configurable: true })
    window.SpeechRecognition = class {
      start() {
        this.onstart()
      }
      stop() {
        this.onend()
      }
      abort() {}
    }
    File.prototype.text = function () {
      delete File.prototype.text
      return new Promise((resolve) => {
        window.finishRead = () => resolve('file contents')
      })
    }
  })
  await page.locator('.mic').click()
  await page.locator('.greeting .bot[data-state="listening"] .echo').waitFor()
  await page.locator('.mic').click()
  await page.locator('.greeting .bot[data-state="idle"]').waitFor()
  await page.locator('.composer input[type=file]').setInputFiles({
    name: 'test.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('file contents'),
  })
  await page.locator('.greeting .bot[data-state="reading"]').waitFor()
  await page.evaluate(() => window.finishRead())
  await page.locator('.greeting .bot[data-state="ready"]').waitFor()
  await page.locator('.attachment-list button').click()
  await page.locator('.greeting .bot[data-state="idle"]').waitFor()
  await box.fill('Lập kế hoạch ra mắt')
  await page.locator('.greeting .bot[data-state="ready"] .eyes').waitFor()
  await box.press('Enter')
  await reply('Đang đọc yêu cầu')
  await mascot('reply')
  await byline.locator('.service-logo').waitFor()
  await page.locator('.model').click()
  await title('queued-model').click()
  await send('Chia công việc theo tuần')
  await page.locator('.model').click()
  await title('local-test').filter({ hasText: 'Default' }).click()
  await page.locator('.message-queue').getByText('Chia công việc theo tuần').waitFor()
  await nav('New chat')
  await send('Viết thông báo')
  await reply('Đã nhận Viết thông báo')
  await mascot('success')
  await page.locator('.mic').click()
  await page.locator('.docked > .bot[data-state="listening"]').waitFor()
  await page.locator('.mic').click()
  await page.locator('.docked > .bot').waitFor({ state: 'detached' })
  await page.locator('.run-strip .bot[data-state="reply"]').waitFor()
  assert.equal(await page.locator('.thinking').count(), 0)
  assert.equal(calls.length, 2)
  await page.locator('.run-strip button').click()
  await page.locator('.message-queue').waitFor()
  await mascot('reply')
  release()
  await reply('Đã nhận Chia công việc theo tuần')
  assert.equal(calls.length, 3)
  assert.deepEqual(sentModels, ['local-test', 'local-test', 'queued-model'])
  assert.equal(await page.locator('.model').innerText(), 'local-test')
  await page.locator('.message-queue').waitFor({ state: 'hidden' })
  await box.fill('Bản nháp chưa gửi')
  await nav('Tasks')
  await delay(420)
  await page.reload()
  // Hold the transcript response so the previous composer cannot win the race.
  const gate = Promise.withResolvers()
  const holdThread = async (route) => {
    if (route.request().postDataJSON()?.op === 'thread_get') await gate.promise
    await route.continue()
  }
  await page.route('**/api', holdThread)
  try {
    await title('Lập kế hoạch ra mắt').click()
    await page.getByTestId('opening-chat').waitFor()
    assert.equal(await box.count(), 0)
    gate.resolve()
    assert.equal(await box.inputValue(), 'Bản nháp chưa gửi')
  } finally {
    gate.resolve()
    await page.unroute('**/api', holdThread)
  }
  await byline.locator('.bot[data-motion="off"]').waitFor()
  assert.equal(await byline.evaluate((el) => el.getAnimations({ subtree: true }).length), 0)
  await send('Chờ để dừng')
  await page.locator('.prose').last().filter({ hasText: 'Đang đọc yêu cầu' }).waitFor()
  await send('Xử lý sau')
  await title('Stop').click()
  await button('Resume queue').waitFor()
  await mascot('stopped')
  await delay(300)
  await page.reload()
  await title('Lập kế hoạch ra mắt').click()
  await send('Lượt khác')
  await reply('Đã nhận Lượt khác')
  await delay(300)
  assert.equal(calls.length, 5)
  await button('Resume queue').click()
  await reply('Đã nhận Xử lý sau')
  assert.equal(calls.length, 6)
  await send('Chờ để dừng')
  await page.locator('.prose').last().filter({ hasText: 'Đang đọc yêu cầu' }).waitFor()
  await title('Conversation options').click()
  release()
  await button('Pin chat').click()
  await page.locator('aside').getByText('Pinned').waitFor()
  await reply('Đã nhận Chờ để dừng')
  await title('Conversation options').click()
  await button('Archive').click()
  await title('Archived chats').click()
  await title('Restore chat').click()
  await reply('Đã nhận Xử lý sau')
  await page.locator('article.user').first().hover()
  await title('Edit in new branch').first().click()
  await page.locator('.branch-link').waitFor()
  assert.equal(await box.inputValue(), 'Lập kế hoạch ra mắt')
  await page.locator('.branch-link').click()
  await reply('Đã nhận Xử lý sau')
  await nav('New chat')
  await page.locator('.model').click()
  await page.locator('.model-pop button').filter({ hasText: 'Local command' }).click()
  await page
    .locator('.recent')
    .filter({ has: title('Viết thông báo') })
    .hover()
  await page
    .locator('.recent')
    .filter({ has: title('Viết thông báo') })
    .locator('[title="Chat options"]')
    .click()
  await button('Branch chat').click()
  await page.locator('.branch-link').waitFor()
  assert.equal(await page.locator('.model').textContent(), 'local-test')
  await nav('New chat')
  await page.locator('.model').click()
  await page.locator('.model-pop button').filter({ hasText: 'Local test' }).click()
  await page
    .locator('input[type="file"]')
    .first()
    .setInputFiles({
      name: 'Ảnh.png',
      mimeType: 'image/png',
      buffer: Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+yj+QAAAAASUVORK5CYII=',
        'base64',
      ),
    })
  await page.locator('.attachment-list img').waitFor()
  await send('Mô tả ảnh')
  await reply('Đã nhận ảnh')
  assert.match(
    calls.at(-1).content.find((v) => v.type === 'image_url').image_url.url,
    /^data:image\/png;base64,/,
  )
  await nav('New chat')
  await page.locator('header .folder').click()
  await page.locator('dialog input').first().fill(root)
  await button('Save folder').click()
  await button('Save folder').waitFor({ state: 'detached' })
  await box.pressSequentially('/fi')
  await page.locator('.command-menu').waitFor()
  await box.press('Enter')
  await page.locator('.file-entry').filter({ hasText: 'intro.md' }).click()
  await button('Attach').click()
  await page.locator('.attachment-list').getByText('intro.md').waitFor()
  await title('Close panel').click()
  await send('Sửa tiêu đề và bổ sung hướng dẫn chọn mô hình.')
  await page.locator('dialog .diff-row.add').first().waitFor()
  assert.match(calls.at(-1).content, /Chọn một tài khoản/)
  assert.equal(await readFile(file, 'utf8'), original)
  assert.equal(await page.locator('.thinking').count(), 0)
  await page.locator('.codey-logo[data-phase="review"]').waitFor()
  await mascot('review')
  await page.locator('dialog .bot[data-state="review"]').waitFor()
  await shot('file-approval')
  await button('Later').click()
  await nav('Tasks')
  assert.equal(await readFile(file, 'utf8'), original)
  await page.locator('.run-strip button').filter({ hasText: 'Needs approval' }).click()
  await page.locator('dialog .diff-row.add').first().waitFor()
  await button('Allow once').click()
  await page.locator('.thinking[data-pattern=orbit]').waitFor()
  await delay(250)
  await page.locator('.codey-logo:is([data-phase="tool"],[data-phase="waiting"])').waitFor()
  await byline.locator('.bot:is([data-state="tool"],[data-state="waiting"])').waitFor()
  release()
  await reply('Đã cập nhật tiêu đề')
  assert.match(await readFile(file, 'utf8'), /# Bắt đầu với Codey/)
  await page.locator('.change-pill').click()
  await page.locator('.change-row').first().click()
  await button('Undo').waitFor()
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await shot('changes-panel')
  await button('Undo').click()
  await button('Confirm undo').click()
  await page.locator('.work-panel').getByText('Undone').first().waitFor()
  assert.equal(await readFile(file, 'utf8'), original)
  await nav('New chat')
  await send('Tổng hợp công việc trong tuần')
  const wave = page.locator('.thinking[data-pattern=wave]')
  await wave.waitFor()
  await page.locator('.codey-logo[data-phase="waiting"]').waitFor()
  await mascot('waiting')
  await shot('thinking-chat')
  const animationCount = (locator) =>
    locator.evaluate((el) => el.getAnimations({ subtree: true }).length)
  const bot = byline.locator('.bot')
  assert.equal(await animationCount(wave), 57)
  assert.ok((await animationCount(bot)) > 0)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await delay(200)
  assert.equal(await animationCount(wave), 0)
  assert.equal(await animationCount(page.locator('.codey-logo')), 0)
  assert.equal(await animationCount(bot), 0)
  await bot.locator('.eyes').waitFor()
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await delay(200)
  assert.equal(await animationCount(wave), 57)
  assert.ok((await animationCount(bot)) > 0)
  await title('Stop').click()
  await wave.waitFor({ state: 'hidden' })
  await mascot('stopped')
  await page.locator('header [title="Settings"]').click()
  await button('Personalization').click()
  await button('Orbit').click()
  await page.locator('.thinking-options button[aria-pressed=true]').waitFor()
  await shot('thinking-settings')
  await page.reload()
  await send('Tổng hợp công việc trong tuần')
  await page.locator('.thinking[data-pattern=orbit]').waitFor()
  await delay(300)
  release()
  await reply('Đã nhận Tổng hợp công việc trong tuần')
  await page.locator('.codey-logo[data-phase="settled"]').waitFor()
  await mascot('success')
  assert.equal(await page.locator('.thinking').count(), 0)
  await send('Mô phỏng lỗi mô hình')
  await page.locator('article.assistant:last-child .error').waitFor()
  await mascot('error')
  await send('Bản dài')
  const tail = page.locator('.byline[data-tail] .bot')
  await tail.waitFor()
  await mascot('reply')
  const placement = () =>
    tail.evaluate((el) => {
      const rect = el.getBoundingClientRect()
      const text = el.closest('.assistant').querySelector('.prose').getBoundingClientRect()
      return (
        rect.top >= text.bottom &&
        rect.bottom <= document.querySelector('.composer').getBoundingClientRect().top
      )
    })
  assert.ok(await placement(), 'Mascot must fit between the long answer and the composer')
  await shot('mascot-long')
  const transcript = page.locator('.transcript')
  const height = () => page.locator('.conversation').evaluate((el) => el.getBoundingClientRect().height)
  const originalHeight = await height()
  await byline.scrollIntoViewIfNeeded()
  await tail.waitFor({ state: 'detached' })
  assert.equal(await height(), originalHeight, 'Scroll position must not reflow the answer')
  await page.setViewportSize({ width: 390, height: 760 })
  await transcript.evaluate((el) => {
    el.scrollTop = el.scrollHeight
  })
  await tail.waitFor()
  await shot('mascot-narrow')
  assert.ok(await placement())
  release()
  await mascot('success')
  assert.ok(await placement())
  await tail.waitFor({ state: 'detached' })
  assert.deepEqual(errors, [])
  console.log(
    'Parallel sessions, queue resume, drafts, archive, branches, images, files, approval, undo and mascot states passed',
  )
} catch (e) {
  console.log((await page?.locator('body').innerText())?.slice(-800))
  await page?.screenshot({ path: 'qa-output/harness-failure.png' })
  throw e
} finally {
  release?.()
  mock.closeAllConnections()
  mock.close()
  await browser?.close()
  child.kill()
}
