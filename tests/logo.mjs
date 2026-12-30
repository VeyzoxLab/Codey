import { chromium } from 'playwright-core'
import { mkdir, readFile } from 'node:fs/promises'
import { pathToFileURL } from 'node:url'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const browser = await chromium.launch({ channel: process.env.CODEY_BROWSER || 'msedge', headless: true })
const frames = 'qa-output/logo'
await mkdir(frames, { recursive: true })
try {
  const page = await browser.newPage({ viewport: { width: 400, height: 320 } })
  const errors = []
  page.on('pageerror', (e) => errors.push(String(e)))
  const url = pathToFileURL(resolve('docs/logo.html')).href
  const show = async (t, phase = 'idle') => {
    await page.goto(url + '?t=' + t + '&phase=' + phase)
    await page.waitForFunction(() => window.__ready)
  }
  for (const [t, name] of [
    [0, 'start'],
    [0.38, 'mid'],
    [1.2, 'end'],
  ]) {
    await show(t)
    if (t < 1) assert.equal(await page.evaluate(() => document.getAnimations().length), 2)
    await page.screenshot({ path: frames + '/' + name + '.png' })
  }
  const geometry = () =>
    page.locator('#logo path').evaluateAll((paths) =>
      paths.map((path) => {
        const { x, y, width, height } = path.getBoundingClientRect()
        const { fill, opacity } = getComputedStyle(path)
        return { x, y, width, height, fill, opacity }
      }),
    )
  const end = await geometry()
  for (const phase of ['waiting', 'tool', 'review', 'reply', 'settled']) {
    await show(0.3, phase)
    assert.ok((await page.evaluate(() => document.getAnimations().length)) > 0)
  }
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await show(0)
  assert.equal(await page.evaluate(() => document.getAnimations().length), 0)
  await page.screenshot({ path: frames + '/reduced.png' })
  assert.deepEqual(await geometry(), end)
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  if (process.argv.includes('--frames')) {
    await show(0)
    for (let i = 0; i < 72; i++) {
      await page.evaluate(
        (t) => {
          for (const animation of document.getAnimations()) animation.currentTime = t
        },
        (i * 1000) / 30,
      )
      await page.screenshot({ path: frames + '/frame-' + String(i).padStart(3, '0') + '.png' })
    }
  }
  const ico = await readFile('assets/codey.ico')
  assert.equal(ico.readUInt16LE(4), 10)
  for (let i = 0; i < 10; i++) {
    const size = ico[6 + i * 16] || 256
    const data = ico.readUInt32LE(18 + i * 16)
    assert.equal(ico.readUInt32BE(data + 16), size)
    assert.equal(ico.readUInt32BE(data + 20), size)
  }
  assert.deepEqual(errors, [])
  console.log('Logo animation, static fallback and all 10 Windows icon sizes passed')
} finally {
  await browser.close()
}
