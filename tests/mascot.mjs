import assert from 'node:assert/strict'
import { mkdir, readFile } from 'node:fs/promises'
import { chromium } from 'playwright-core'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

const labels = {
  idle: 'Chờ bạn',
  ready: 'Đang soạn',
  listening: 'Đang nghe',
  reading: 'Đọc tệp',
  waiting: 'Suy nghĩ',
  tool: 'Dùng công cụ',
  agent: 'Giao việc',
  review: 'Chờ duyệt',
  reply: 'Trả lời',
  success: 'Hoàn tất',
  stopped: 'Đã dừng',
  error: 'Gặp lỗi',
}
// Render the production component, including its real SVG geometry and CSS.
const vite = await createServer({
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
  esbuild: { jsx: 'automatic' },
})
let grid
try {
  const { Bot, jobMood } = await vite.ssrLoadModule('/ui/mascot.tsx')
  assert.equal(jobMood({ phase: 'tool', activeAgents: 1 }), 'agent')
  assert.equal(jobMood({ phase: 'tool', activeAgents: 1, approval: {} }), 'review')
  assert.equal(jobMood({ phase: 'tool', activeAgents: 0 }), 'tool')
  grid = Object.entries(labels)
    .map(
      ([state, label]) =>
        '<div>' + renderToStaticMarkup(createElement(Bot, { state })) + label + '</div>',
    )
    .join('')
} finally {
  await vite.close()
}

const css = await readFile('ui/mascot.css', 'utf8')
const out = 'qa-output/mascot'
await mkdir(out, { recursive: true })
const browser = await chromium.launch({ channel: process.env.CODEY_BROWSER || 'msedge', headless: true })
try {
  const page = await browser.newPage({
    viewport: { width: 800, height: 450 },
    reducedMotion: 'no-preference',
  })
  const errors = []
  page.on('pageerror', (e) => errors.push(String(e)))
  await page.setContent(`<!doctype html><html lang="vi"><meta charset="utf-8"><style>
    ${css}
    body { margin:0; height:100vh; background:#141417; display:grid; grid-template-columns:repeat(4,1fr); grid-template-rows:repeat(3,1fr); font:600 15px "Segoe UI", sans-serif; color:#dedbe9 }
    div { display:flex; flex-direction:column; align-items:center; justify-content:center; gap:13px }
    .bot { width:132px; height:auto }
  </style><body>${grid}</body></html>`)
  const states = await page.locator('.bot').evaluateAll((bots) => {
    window.motion = document.getAnimations()
    for (const a of window.motion) {
      a.pause()
      a.currentTime = 0
    }
    return bots.map((bot) => ({
      name: bot.dataset.state,
      eyes: bot.querySelector('.eyes').getAttribute('d'),
      durations: bot.getAnimations({ subtree: true }).map((a) => a.effect.getComputedTiming().endTime),
    }))
  })
  assert.equal(new Set(states.map((s) => s.eyes)).size, Object.keys(labels).length)
  for (const { name, durations } of states) {
    assert.ok(durations.length, name)
    if (['success', 'error', 'stopped'].includes(name))
      assert.ok(
        durations.every((n) => n <= 900),
        name,
      )
  }
  const seek = (ms) =>
    page.evaluate((t) => {
      for (const a of window.motion) a.currentTime = t
    }, ms)
  await seek(240)
  await page.screenshot({ path: out + '/expressions.png' })
  if (process.argv.includes('--frames')) {
    for (let i = 0; i < 96; i++) {
      await seek((i * 1000) / 30)
      await page.screenshot({ path: out + '/frame-' + String(i).padStart(3, '0') + '.png' })
    }
  }
  await page.emulateMedia({ reducedMotion: 'reduce' })
  assert.equal(await page.evaluate(() => document.getAnimations().length), 0)
  assert.deepEqual(
    await page.locator('.eyes').evaluateAll((els) => els.map((el) => el.getAttribute('d'))),
    states.map((s) => s.eyes),
  )
  await page.screenshot({ path: out + '/reduced.png' })
  await page.addStyleTag({ content: 'body{background:#fafafa;color:#231f35} .bot{width:48px}' })
  await page.screenshot({ path: out + '/small.png' })
  assert.deepEqual(errors, [])
  console.log('12 mascot expressions, active agents, one-shot reactions and reduced motion passed')
} finally {
  await browser.close()
}
