import { createContext, useContext, useEffect, useRef, type ReactNode } from 'react'
import { X } from 'lucide-react'
import type { Data, Row, Page, Kind, Mode, EventData } from './api'
import type { Attachment, Job, Routing } from './runs'
import { tr, type UiLang } from './i18n'
export type Popup = { type: string; item?: Row; extra?: string }
export type BloodEngine = {
  rank_task: (priority: number, days: number, done: number) => number
  score_match: (
    queryLen: number,
    textLen: number,
    exact: number,
    prefix: number,
    boundary: number,
    pos: number,
  ) => number
  context_health: (usedBytes: number, maxBytes: number, msgCount: number, maxMsgs: number) => number
  wasm: boolean
}
export type Workspace = {
  lang: UiLang
  blood: BloodEngine
  browserThread: string
  insertDraft: (value: string) => void
  current: string
  project?: Row
  root: string
  setRoot: (path: string) => Promise<void>
  job?: Job
  jobs: Map<string, Job>
  script: {
    source: string
    setSource: (v: string) => void
    output: string
    setOutput: (v: string) => void
  }
  attach: (items: Attachment[]) => void
  panel: (tab?: string) => void
  fork: (thread: Row, index: number, edit?: boolean) => void
  unread: Set<string>
  data: Data
  cloud?: Row | null
  syncing: boolean
  syncError: string
  setCloud: (item: Row | null) => Promise<void>
  syncCloud: (silent?: boolean) => Promise<void>
  account?: Row
  mode: Mode
  busy: boolean
  page: Page
  settingsSection: string
  setSettingsSection: (section: string) => void
  tag: string
  ordered: Row[]
  save: (kind: Kind, item: Row) => Promise<Row>
  put: (kind: Kind, item: Row) => void
  remove: (kind: Kind, item: Row) => Promise<void>
  nav: (page: Page, id?: string, projectId?: string) => void
  popup: (type?: string, item?: Row, extra?: string) => void
  toast: (text: string) => void
  select: (id: string, model?: string) => void
  routing?: Routing
  selectRoute: (route?: Routing) => void
  setMode: (mode: Mode) => void
  resumeSubagent: (saved: Row) => void
  compose: (text: string, mode?: Mode, fromWorkspace?: boolean) => void
  run: (params: EventData, receive: (e: EventData) => void) => Promise<void>
  stop: () => void
  settings: (values: EventData) => Promise<Row>
}
export const Context = createContext<Workspace>(null!)
export const useApp = () => useContext(Context)

export function Dialog({
  title,
  close,
  children,
  wide = false,
}: {
  title: string
  close: () => void
  children: ReactNode
  wide?: boolean
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const d = ref.current!
    d.showModal()
    return () => d.close()
  }, [])
  return (
    <dialog
      onClick={(e) => {
        if (e.target === e.currentTarget) close()
      }}
      aria-label={title}
      className={wide ? 'wide' : ''}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
    >
      <div className="dialog-inner">
        <div className="flex head">
          <h2>{title}</h2>
          <button className="icon" title={tr('Close', 'Đóng')} onClick={close}>
            <X />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  )
}
export function Switch({ on, toggle, title }: { on: boolean; toggle: () => void; title: string }) {
  return (
    <button
      role="switch"
      aria-checked={on}
      aria-label={title}
      className={'switch ' + (on ? 'on' : '')}
      onClick={toggle}
    >
      <i />
    </button>
  )
}
