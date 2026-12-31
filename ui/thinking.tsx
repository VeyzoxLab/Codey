import { useEffect, useRef } from 'react'
import { Check, ChevronDown } from 'lucide-react'
import { useApp } from './state'
import { tr } from './i18n'
import './thinking.css'

type Pattern = 'wave' | 'orbit'
const cells = Array.from({ length: 49 }, (_, i) => {
  const x = (i % 7) - 3,
    y = Math.floor(i / 7) - 3
  return { angle: Math.atan2(y, x), radius: Math.hypot(x, y), distance: Math.pow(x ** 4 + y ** 4, 0.25) }
})
const peak = (d: number, width: number) => Math.exp(-((d / width) ** 2))

// Build one loop per light once. The pulse repeats three times in four
// seconds. The arms turn through one third of a revolution per loop.
function sequence(pattern: Pattern) {
  return cells.map(({ angle, radius, distance }) => {
    const opacity = Array.from({ length: 81 }, (_, i) => {
      const phase = i / 80
      if (pattern === 'wave') {
        const d = phase * 5.15 - distance
        return peak(d, d > 0 ? 0.82 : 0.58) + peak(d - 5.15, 0.58)
      }
      const a = angle + 0.16 + radius * 0.22 - (phase * Math.PI * 2) / 3
      const offset = Math.atan2(Math.sin(3 * a), Math.cos(3 * a)) / 3
      const glow = peak(offset * radius, 0.53) * peak(Math.max(0, radius - 3), 0.68)
      return Math.min(1, glow * (0.84 + 0.16 * Math.cos(phase * Math.PI * 2 - radius * 1.6)))
    })
    return { opacity }
  })
}
const loops = { wave: sequence('wave'), orbit: sequence('orbit') }

export function Thinking({
  pattern = 'wave',
  label,
  preview = false,
  done = false,
  expanded,
  onToggle,
}: {
  pattern?: Pattern
  label?: string
  preview?: boolean
  done?: boolean
  expanded?: boolean
  onToggle?: () => void
}) {
  const effectiveLabel = label ?? tr('Thinking', 'Đang suy nghĩ')
  const ref = useRef<HTMLSpanElement>(null)
  const word = done ? 'Thinked' : 'Thinking'
  useEffect(() => {
    const el = ref.current!
    const reduced = matchMedia('(prefers-reduced-motion: reduce)')
    let visible = false
    let animations: Animation[] = []
    function sync() {
      const play = !done && visible && !document.hidden && !reduced.matches
      if (!play) {
        for (const a of animations) a.cancel()
        animations = []
        return
      }
      if (animations.length) return
      el.querySelectorAll('.thinking-grid i').forEach((dot, i) => {
        animations.push(
          dot.animate(loops[pattern][i], {
            duration: pattern === 'wave' ? 4000 / 3 : 2000,
            iterations: Infinity,
          }),
        )
      })
      el.querySelectorAll('.thinking-type i').forEach((letter, i) => {
        const opacity = Array.from({ length: 81 }, (_, f) => peak((f / 80) * 14 - 3 - i, 2.05))
        animations.push(
          letter.animate({ opacity }, { duration: 2000, iterations: Infinity, delay: -350 }),
        )
      })
    }
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting
      sync()
    })
    observer.observe(el)
    reduced.addEventListener('change', sync)
    document.addEventListener('visibilitychange', sync)
    return () => {
      observer.disconnect()
      reduced.removeEventListener('change', sync)
      document.removeEventListener('visibilitychange', sync)
      animations.forEach((a) => a.cancel())
    }
  }, [pattern, done])
  const interactive = !preview && !!onToggle
  return (
    <span
      className={'thinking' + (done ? ' done' : '')}
      ref={ref}
      data-pattern={pattern}
      aria-hidden={preview || undefined}
      role={preview ? undefined : interactive ? 'button' : 'status'}
      tabIndex={interactive ? 0 : undefined}
      aria-expanded={interactive ? !!expanded : undefined}
      aria-label={preview ? undefined : effectiveLabel}
      title={
        preview
          ? undefined
          : interactive
            ? expanded
              ? tr('Collapse thinking', 'Thu gọn suy nghĩ')
              : tr('Show thinking process', 'Xem quá trình suy nghĩ')
            : effectiveLabel
      }
      onClick={interactive ? onToggle : undefined}
      onKeyDown={
        interactive
          ? (e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault()
                onToggle()
              }
            }
          : undefined
      }
    >
      <span className="thinking-grid" aria-hidden>
        {cells.map(({ radius, distance, angle }, i) => (
          <span key={i}>
            <i
              className={
                (
                  pattern === 'wave'
                    ? Math.abs(distance - 2.3) < 0.61
                    : radius < 3.6 && Math.cos(3 * (angle + radius * 0.22)) > 0.4
                )
                  ? 'lit'
                  : ''
              }
            />
          </span>
        ))}
      </span>
      <span className="thinking-type" aria-hidden>
        {Array.from(word, (ch, i) => (
          <span key={i}>
            {ch}
            <i data-letter={ch} />
          </span>
        ))}
      </span>
      {interactive && <ChevronDown size={14} className="thinking-caret" aria-hidden />}
    </span>
  )
}

export function ThinkingSettings() {
  const { data, settings } = useApp()
  const active = data.settings.thinking || 'auto'
  return (
    <section className="thinking-settings">
      <div className="flex">
        <h3>{tr('Thinking animation', 'Hiệu ứng Thinking')}</h3>
        <button
          className="subtle"
          aria-pressed={active === 'auto'}
          onClick={() => settings({ thinking: 'auto' })}
        >
          {active === 'auto' && <Check />}
          {tr('Auto', 'Tự động')}
        </button>
      </div>

      <div className="thinking-options">
        {(['wave', 'orbit'] as const).map((pattern) => (
          <button
            key={pattern}
            type="button"
            aria-pressed={active === pattern}
            onClick={() => settings({ thinking: pattern })}
          >
            <Thinking pattern={pattern} preview />
            <span>
              {active === pattern && <Check />}
              {pattern === 'wave' ? tr('Wave', 'Lan tỏa') : tr('Orbit', 'Xoay')}
            </span>
          </button>
        ))}
      </div>
    </section>
  )
}
