/// <reference types="vite/client" />
import { useRef } from 'react'
import bolt from './bolt.svg?raw'
import { useApp } from './state'
import './brand.css'

const markup = { __html: bolt }

export function BrandMark() {
  const { job, jobs } = useApp()
  const active = [...jobs.values()]
  const phase = active.find((j) => j.approval)?.phase || job?.phase || active[0]?.phase
  const started = useRef(false)
  if (phase) started.current = true
  // Only the bundled two-path SVG is inlined. No account or chat data enters this markup.
  return (
    <span
      className="codey-logo"
      aria-hidden="true"
      data-phase={phase || (started.current ? 'settled' : 'idle')}
      dangerouslySetInnerHTML={markup}
    />
  )
}
