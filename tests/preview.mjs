// Optional. Render four seconds of the two real indicators for the README.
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
    if (!r.ok()) console.log(r.status(), r.url())
  })
  page.setDefaultTimeout(6000)

  await page.goto(origin)
  await page.locator('header [title="Cài đặt"]').click()
  await page.locator('.settings-nav').getByText('Cá nhân hóa').click()
  const view = page.locator('.thinking-options')
  await view.waitFor()
  await page.evaluate(() => document.fonts.ready)
  await page.addStyleTag({
    content: `
  body:has(.thinking-options) .thinking-options {
    display:flex;position:fixed;inset:0 auto auto 0;width:480px;height:320px;
    flex-direction:column;justify-content:center;align-items:center;
    gap:54px;z-index:2000;background:#19191b radial-gradient(#ffffff0b .9px,transparent 1px) 0 0/8px 8px;
  }
  .thinking-options button {border:0;background:none!important;gap:0;padding:0;pointer-events:none}
  .thinking-options button>span:last-child {display:none}
  .thinking-options .thinking {font-size:33px}
  `,
  })
  await page.waitForFunction(
    () => document.querySelector('.thinking-options').getAnimations({ subtree: true }).length >= 114,
  )
  await mkdir('qa-output/frames', { recursive: true })
  for (let i = 0; i < 120; i++) {
    await view.evaluate((el, frame) => {
      for (const a of el.getAnimations({ subtree: true })) {
        a.pause()
        a.currentTime = (frame * 1000) / 30
      }
    }, i)
    await page.screenshot({
      clip: { x: 0, y: 0, width: 480, height: 320 },
      path: 'qa-output/frames/' + String(i).padStart(3, '0') + '.png',
    })
  }
  assert.deepEqual(errors, [])
} finally {
  await browser?.close()
  child.kill()
}
