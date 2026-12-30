// One vector source for the desktop resource, WebView, favicon and PNG export.
import { readFile, writeFile, mkdir } from 'node:fs/promises'
import { chromium } from 'playwright-core'

const bolt = (await readFile('ui/bolt.svg', 'utf8')).trim()
const css = await readFile('ui/brand.css', 'utf8')
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 560 560" role="img" aria-label="Codey">
  <rect x="4" y="4" width="552" height="552" rx="130" fill="#fff" stroke="#e4e3e7" stroke-width="6"/>
  <g fill="#09090b" transform="translate(280 280) scale(.92) translate(-490 -490)">
    ${bolt.slice(bolt.indexOf('>') + 1, bolt.lastIndexOf('</svg>')).trim()}
  </g>
</svg>\n`
await writeFile('public/mark.svg', svg)
await mkdir('docs', { recursive: true })
await writeFile(
  'docs/logo.html',
  `<!doctype html>
<html lang="vi"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Codey</title>
<style>
${css}
body {margin:0;background:#fff;display:grid;place-items:center;height:100dvh}
button {background:none;border:none;cursor:pointer;padding:0}
button.codey-logo {width:56vmin;height:56vmin}
</style>
<button id="logo" aria-label="Phát lại" class="codey-logo" data-phase="idle">${bolt}</button>
<script>
const params=new URLSearchParams(location.search)
const logo=document.querySelector('#logo')
if (['idle','waiting','tool','review','reply','settled'].includes(params.get('phase'))) logo.dataset.phase=params.get('phase')
const timeline=()=>logo.getAnimations({subtree:true})
if(params.has('t')) for (const a of timeline()){a.pause();a.currentTime=Number(params.get('t'))*1000}
logo.onclick=()=>{for(const a of timeline()){a.currentTime=0;a.play()}}
window.__ready=true
</script></html>\n`,
)
const browser = await chromium.launch({ channel: process.env.CODEY_BROWSER || 'msedge', headless: true })
try {
  const page = await browser.newPage()
  const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
  const images = await page.evaluate(
    async ({ svg, sizes }) => {
      const img = new Image()
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg)
      await img.decode()
      const canvas = document.createElement('canvas')
      return sizes.map((size) => {
        // Rasterize at the requested resolution so even small system icons stay crisp.
        canvas.height = canvas.width = size
        canvas.getContext('2d').drawImage(img, 0, 0, size, size)
        return canvas.toDataURL().split(',')[1]
      })
    },
    { svg, sizes: [...sizes, 512] },
  )
  const directory = Buffer.alloc(6 + sizes.length * 16)
  directory.writeUInt16LE(1, 2)
  directory.writeUInt16LE(sizes.length, 4)
  let offset = directory.length
  const frames = sizes.map((size, i) => {
    const frame = Buffer.from(images[i], 'base64')
    const entry = 6 + 16 * i
    directory[entry] = directory[entry + 1] = size % 256
    directory.writeUInt16LE(1, entry + 4)
    directory.writeUInt16LE(32, entry + 6)
    directory.writeUInt32LE(frame.length, entry + 8)
    directory.writeUInt32LE(offset, entry + 12)
    offset += frame.length
    return frame
  })
  await mkdir('assets', { recursive: true })
  await writeFile('assets/codey.ico', Buffer.concat([directory, ...frames]))
  await writeFile('assets/codey-icon.png', Buffer.from(images.at(-1), 'base64'))
} finally {
  await browser.close()
}
