import { useEffect, useRef } from 'react'

// A field of small lights at the edge of the input. The upper envelope follows
// the microphone waveform. Idle frames are capped to minimize background work.
export function Signal({ phase, level }: { phase: string; level: React.RefObject<number> }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    const el = canvas.current!,
      ctx = el.getContext('2d')!
    const reduced = matchMedia('(prefers-reduced-motion: reduce)')
    let raf = 0,
      last = -200,
      width = 0,
      amplitude = 0,
      pointer = 0.5
    const move = (e: PointerEvent) => {
      pointer = Math.min(1, Math.max(0, (e.clientX - el.getBoundingClientRect().left) / width))
    }
    const resize = () => {
      const ratio = Math.min(2, devicePixelRatio)
      width = el.offsetWidth
      el.width = Math.round(width * ratio)
      el.height = Math.round(64 * ratio)
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0)
      draw(0)
    }
    const motion: Record<string, number> = {
      idle: 0,
      ready: 0.18,
      reading: 0.32,
      waiting: 0.45,
      review: 0.1,
      tool: 0.65,
      reply: 0.26,
    }
    const colors =
      phase === 'review'
        ? ['#b87339', '#ffd592', '#ffc26d', '#c87948']
        : phase === 'listening'
          ? ['#bb97ff', '#ffa4cf', '#ef9cb4', '#ff746b']
          : phase === 'reply'
            ? ['#9e8cff', '#7ff7df', '#70c9ff', '#b683ff']
            : phase === 'tool' || phase === 'waiting' || phase === 'reading'
              ? ['#7a50ed', '#bf94ff', '#9483ff', '#e5ceff', '#9671fe', '#b38fff']
              : [
                  '#ff793c',
                  '#ffc750',
                  '#ff9179',
                  '#ffa6ba',
                  '#76dfff',
                  '#6b96ff',
                  '#a3baff',
                  '#55eddb',
                  '#49cbfe',
                  '#ac9bff',
                  '#fe7bb8',
                  '#ff7670',
                ]
    function draw(ts: number) {
      if (width < 10) return
      const t = reduced.matches ? 0 : ts / 1000
      ctx.clearRect(0, 0, width, 64)
      amplitude += ((motion[phase] ?? level.current) - amplitude) * 0.27
      const dx = 4.35,
        n = Math.floor(width / dx),
        height = (x: number) => {
          const hump = (pos: number, s: number) => Math.exp(-(((x - pos) / s) ** 2))
          const base =
            1.3 +
            1.7 * hump(0.24 + 0.042 * Math.cos(t), 0.08) +
            4.2 * hump(0.43 + 0.04 * Math.sin(1.8 * t), 0.077) +
            3.9 * hump(0.59 - 0.06 * Math.cos(t * 1.3), 0.105) +
            1.75 * hump(0.78, 0.06)
          const edge = Math.min(1, Math.max(0, (x - 0.25) * 6), Math.max(0, (0.82 - x) * 6))
          return (
            base * (0.94 + 0.16 * Math.sin(x * 26 + t * 2)) +
            0.88 * Math.pow(Math.sin(x * 813 + t), 10) * edge +
            amplitude * (4 + 3 * Math.sin(t * 4 + x * 19)) * hump(pointer, 0.29) * edge
          )
        }
      const gradient = ctx.createLinearGradient(0, 0, width, 0)
      colors.forEach((c, i) => gradient.addColorStop(i / (colors.length - 1), c))
      ctx.fillStyle = gradient
      for (let i = 0; i < n; i++) {
        const x = i / n,
          max = height(x),
          edge = Math.min(1, x * 13, (1 - x) * 13)
        for (let j = 0; j < max + 1.6; j++) {
          const a = 0.88 + 0.12 * Math.sin(i * 47 + j * 36)
          const fade = Math.max(0, Math.min(1, (max - j + 0.18) * 0.7)) * edge
          ctx.globalAlpha = a * fade
          ctx.beginPath()
          ctx.arc(2 + i * dx + (j % 2) * dx * 0.5, 62.45 - j * 3.8, 1.32, 0, Math.PI * 2)
          ctx.fill()
        }
      }
      ctx.globalAlpha = 1
    }
    const tick = (ts: number) => {
      if (ts - last >= (phase === 'idle' || phase === 'review' ? 75 : 30)) {
        last = ts
        draw(ts)
      }
      if (!reduced.matches) raf = requestAnimationFrame(tick)
    }
    const ro = new ResizeObserver(resize)
    ro.observe(el)
    const parent = el.closest('.composer')!
    parent.addEventListener('pointermove', move as EventListener)
    resize()
    const restart = () => {
      cancelAnimationFrame(raf)
      draw(0)
      if (!document.hidden && !reduced.matches) raf = requestAnimationFrame(tick)
    }
    reduced.addEventListener('change', restart)
    document.addEventListener('visibilitychange', restart)
    restart()
    return () => {
      reduced.removeEventListener('change', restart)
      document.removeEventListener('visibilitychange', restart)
      cancelAnimationFrame(raf)
      ro.disconnect()
      parent.removeEventListener('pointermove', move as EventListener)
    }
  }, [phase, level])
  return (
    <div className="signal">
      <canvas ref={canvas} />
    </div>
  )
}
