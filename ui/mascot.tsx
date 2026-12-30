import { memo } from 'react'
import type { Job } from './runs'
import './mascot.css'

// Pixel coordinates are shared by the full-size greeting and the chat avatar.
const eyes = {
  idle: 'M18 12h2v4h-2zm6 0h2v4h-2z',
  ready: 'M18 13h3v4h-3zm6 0h3v4h-3z',
  listening: 'M17 12h3v4h-3zm7 0h2v4h-2z',
  reading: 'M17 14h4v2h-4zm6 0h4v2h-4z',
  waiting: 'M18 12h2v3h-2zm6 0h2v3h-2z',
  tool: 'M17 12h2v1h2v3h-2v-2h-2zm10 0h-2v1h-2v3h2v-2h2z',
  agent: 'M19 12h2v4h-2zm5 1h4v2h-4z',
  review: 'M17 13h3v3h-3zm7-1h3v4h-3z',
  reply: 'M17 12h2v3h-2zm8 0h2v3h-2z',
  success: 'M16 13h1v-1h2v1h1v2h-1v-1h-2v1h-1zm8 0h1v-1h2v1h1v2h-1v-1h-2v1h-1z',
  stopped: 'M17 14h1v1h2v-1h1v2h-4zm6 0h1v1h2v-1h1v2h-4z',
  error:
    'M17 12h1v1h1v-1h1v1h-1v1h1v1h-1v-1h-1v1h-1v-1h1v-1h-1zm7 0h1v1h1v-1h1v1h-1v1h1v1h-1v-1h-1v1h-1v-1h1v-1h-1z',
}
export type Mood = keyof typeof eyes

export function jobMood(job: Job): Mood {
  if (job.approval) return 'review'
  return job.activeAgents ? 'agent' : job.phase
}

function Accent({ state }: { state: Mood }) {
  switch (state) {
    case 'idle':
    case 'ready':
    case 'success':
      return (
        <g className="sparks" fill={state === 'success' ? '#ffcf74' : '#cbbaff'}>
          <path d="M5 4h1v2h2v1H6v2H5V7H3V6h2zM38 13h1v2h2v1h-2v2h-1v-2h-2v-1h2z" />
          <path fill="#9280c8" d="M34 3h2v2h-2zM5 19h2v2H5z" />
        </g>
      )
    case 'listening':
      return (
        <g className="echo" fill="#ab8aff">
          <path d="M6 13h1v5H6zm31 0h1v5h-1z" />
          <path d="M3 11h1v9H3zm37 0h1v9h-1z" />
        </g>
      )
    case 'reading':
      return <path className="scan" fill="#a496ff" d="M34 5h8v1h-8zm0 3h7v1h-7zm0 3h5v1h-5z" />
    case 'waiting':
      return (
        <g className="dots" fill="#aa8cf7">
          <path d="M30 5h2v2h-2z" />
          <path d="M34 4h2v2h-2z" />
          <path d="M38 3h2v2h-2z" />
        </g>
      )
    case 'tool':
      return (
        <path
          className="cog"
          fill="#ac9aff"
          fillRule="evenodd"
          d="M36 2h3v2h2v2h2v3h-2v2h-2v2h-3v-2h-2V9h-2V6h2V4h2zm0 4v3h3V6z"
        />
      )
    case 'agent':
      return (
        <g className="helper">
          <path fill="#70d7c8" d="M36 2h3v3h3v2h1v4H32V7h1V5h3z" />
          <path fill="#211932" d="M34 7h7v3h-7z" />
          <path fill="white" d="M35 7h1v2h-1zm3 0h1v2h-1z" />
        </g>
      )
    case 'review':
      return (
        <path
          className="question"
          fill="#f4ad49"
          d="M35 2h6v1h1v4h-2v1h-1v1h-2V7h1V6h2V4h-4v2h-2V3h1zm2 9h2v2h-2z"
        />
      )
    case 'reply':
      return <path className="sound" fill="#b396fa" d="M35 9h1V7h2v2h-1v2h-2zm2 4h2v-1h2v2h-4z" />
    case 'stopped':
      return <path fill="#9687b7" d="M34 5h2v7h-2zm4 0h2v7h-2z" />
    case 'error':
      return <path className="alert" fill="#fa768e" d="M36 3h3v6h-3zm0 8h3v2h-3z" />
  }
}

export const Bot = memo(function Bot({
  state = 'idle',
  mini = false,
  animate = true,
}: {
  state?: Mood
  mini?: boolean
  animate?: boolean
}) {
  return (
    <svg
      viewBox="0 0 44 26"
      aria-hidden
      className={mini ? 'bot mini' : 'bot'}
      shapeRendering="crispEdges"
      data-state={state}
      data-motion={animate ? 'on' : 'off'}
    >
      <g className="robot">
        <g className="antenna">
          <path fill="#c1acff" d="M21 4h2v5h-2z" />
          <path className="lamp" fill="#c1acff" d="M20 2h4v3h-4z" />
          <path fill="#e0d6ff" d="M20 2h4v1h-4z" />
        </g>
        <path fill="#8565d1" d="M13 9h18v2h2v3h2v6h-3v2h-2v2h-4v-3h-8v3h-4v-2h-2v-2H9v-6h2v-3h2z" />
        <path fill="#c1acff" d="M14 8h16v2h2v3h2v5h-3v2h-2v2h-3v-2h-8v2h-3v-2h-2v-2h-3v-5h2v-3h2z" />
        <path fill="#e0d6ff" d="M14 8h16v1H14zm-2 2h2v2h-2z" />
        <path fill="#211932" d="M16 11h12v1h1v5h-1v1H16v-1h-1v-5h1z" />
        <path className="eyes" fill="#fbf9ff" d={eyes[state]} />
        {state === 'reply' && <path className="mouth" fill="#fbf9ff" d="M20 15h4v2h-4z" />}
        {state === 'success' && <path fill="#fbf9ff" d="M20 15h1v1h2v-1h1v1h-1v1h-2v-1h-1z" />}
        {state === 'error' && <path fill="#ffa5b3" d="M20 16h1v-1h2v1h1v1h-1v-1h-2v1h-1z" />}
        <path fill={state === 'success' ? '#ed7fa8' : '#946ff1'} d="M12 15h1v2h-1zm19 0h1v2h-1z" />
      </g>
      {(animate || !mini) && <Accent state={state} />}
    </svg>
  )
})
