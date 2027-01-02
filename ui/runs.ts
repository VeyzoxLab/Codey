import { useEffect, useReducer, useRef, useState } from 'react'
import {
  type EventData,
  type StreamEvent,
  type Row,
  type Mode,
  type Data,
  type Kind,
  labelOf,
  message,
  isLocalCommand,
  rpc,
  stream,
  uid,
} from './api'
import { tr } from './i18n'

export type Attachment = { name: string; text: string; data?: string }
export type Choice = { account: string; model: string; effort?: string }
export type Routing = {
  kind: 'delegate' | 'orchestrator'
  planner: Choice
  executor?: Choice
  name?: string
  canWrite?: boolean
}
export type Envelope = {
  id: string
  input: string
  files: Attachment[]
  account: string
  model?: string
  scope?: string
  mode: Mode
  root: string
  projectId?: string
  resumeId?: string
  routing?: Routing
}
export type Draft = {
  routing?: Routing | null
  id: string
  text: string
  files: Attachment[]
  queue: Envelope[]
  paused?: boolean
  mode?: Mode
  account?: string
  model?: string
}
export type Job = {
  browsing?: boolean
  phase: 'waiting' | 'reply' | 'tool' | 'review'
  activeAgents: number
  controller: AbortController
  since: number
  approvals: EventData[]
  inputs: EventData[]
  readonly approval?: EventData
  stage: string
  round: number
  usage?: EventData
}
const home = '00000000-0000-0000-0000-000000000000'
export const scriptJob = 'playground'
export function envelope(
  input: string,
  files: Attachment[],
  mode: Mode,
  root: string,
  account?: Row,
  scope = '',
  routing?: Routing,
): Envelope {
  return {
    id: uid(),
    input,
    files,
    account: account?.id || '',
    model: account?.model || undefined,
    scope,
    mode,
    root,
    routing,
  }
}
function empty(id: string): Draft {
  return { id, text: '', files: [], queue: [] }
}
function chatContext(messages: EventData[]) {
  const entries = messages
    .filter((m) => (!m.error || (m.role === 'assistant' && m.content)) && (m.content || m.files?.length))
    .slice(-40)
  while (entries[0]?.role === 'assistant') entries.shift()
  let imageBytes = 0,
    count = 0
  return entries
    .reverse()
    .map((m) => {
      const files: Attachment[] = m.files || []
      const images = files
        .filter((f) => f.data)
        .filter((f) => {
          if (imageBytes + f.data!.length > 16_000_000 || count >= 24) return false
          imageBytes += f.data!.length
          count++
          return true
        })
        .map(({ name, data }) => ({ name, data }))
      return {
        role: m.role,
        images,
        content:
          m.content +
          files
            .filter((f) => !f.data)
            .map((f) => '\n\n<file name="' + f.name + '">\n' + f.text + '\n</file>')
            .join('') +
          (images.length < files.filter((f) => f.data).length
            ? tr('\n[Older images omitted]', '\n[Ảnh cũ được lược bỏ]')
            : ''),
      }
    })
    .reverse()
}
// Keep one SQLite writer per row. Slow checkpoints can never replace a later final answer.
const writers = new Map<string, Promise<unknown>>()
export function serialized<T>(key: string, op: () => Promise<T>): Promise<T> {
  const task = (writers.get(key) || Promise.resolve()).catch(() => {}).then(op)
  writers.set(key, task)
  const cleanup = () => {
    if (writers.get(key) === task) writers.delete(key)
  }
  task.then(cleanup, cleanup)
  return task
}
export function useRuns(
  initial: Data,
  get: () => Data,
  put: (kind: Kind, item: Row) => void,
  toast: (s: string) => void,
  dropTask?: (id: string) => void,
  onApproval?: (key: string, ev: EventData) => void,
) {
  const [, draw] = useReducer((x: number) => x + 1, 0)
  const jobs = useRef(new Map<string, Job>()).current
  // A restart must never submit pending messages without explicit intent.
  const [drafts] = useState(
    () =>
      new Map<string, Draft>(
        (initial.drafts || []).map((v: Draft) => [v.id, { ...v, paused: !!v.queue.length }]),
      ),
  )
  const timers = useRef(new Map<string, number>()).current
  const draft = (id: string) => drafts.get(id || home) || empty(id || home)
  const saveDraft = (id: string) => {
    clearTimeout(timers.get(id))
    timers.delete(id)
    const item = drafts.get(id)
    return serialized('drafts' + id, () =>
      item &&
      (item.text || item.files.length || item.queue.length || item.mode || item.account !== undefined)
        ? rpc('save', { kind: 'drafts', item })
        : rpc('delete', { kind: 'drafts', id }),
    ).catch((e) => toast(message(e)))
  }
  function updateDraft(id: string, patch: Partial<Draft>, immediate = false) {
    id = id || home
    drafts.set(id, { ...draft(id), ...patch, id })
    if (patch.queue?.length === 0) drafts.get(id)!.paused = false
    clearTimeout(timers.get(id))
    if (immediate) void saveDraft(id)
    else
      timers.set(
        id,
        window.setTimeout(() => saveDraft(id), 220),
      )
    draw()
  }
  function forget(id: string) {
    clearTimeout(timers.get(id))
    timers.delete(id)
    drafts.delete(id)
    return saveDraft(id)
  }
  useEffect(() => {
    const flush = () => {
      if (document.hidden) for (const id of timers.keys()) void saveDraft(id)
    }
    document.addEventListener('visibilitychange', flush)
    return () => document.removeEventListener('visibilitychange', flush)
  }, [])
  async function run(
    key: string,
    params: EventData,
    receive: (e: StreamEvent) => void,
    prepare?: () => Promise<any>,
  ) {
    if (jobs.has(key)) throw new Error(tr('This chat is already running', 'Cuộc chat này đang chạy'))
    const job: Job = {
      phase: 'waiting',
      activeAgents: 0,
      controller: new AbortController(),
      approvals: [],
      inputs: [],
      get approval() {
        return this.approvals[0]
      },
      since: Date.now(),
      stage: tr('Connecting', 'Đang kết nối'),
      round: 0,
    }
    jobs.set(key, job)
    draw()
    try {
      await prepare?.()
      await stream(
        { scope: get().cloud?.scope || '', ...params, activity: true },
        job.controller.signal,
        (ev) => {
          if (ev.event === 'task' && (ev.scope || '') === (get().cloud?.scope || ''))
            put(ev.item.projectId ? 'projectTasks' : 'tasks', ev.item)
          if (ev.event === 'task_deleted' && (ev.scope || '') === (get().cloud?.scope || ''))
            dropTask?.(ev.id)
          if (ev.event === 'usage' && !ev.subagent) {
            job.usage = ev
          }
          if (ev.event === 'approval') {
            if (!job.approvals.some((a) => a.id === ev.id)) {
              job.approvals.push(ev)
              onApproval?.(key, ev)
            }
          }
          if (ev.event === 'approval_end') {
            job.approvals = job.approvals.filter((a) => a.id !== ev.id)
            if (!job.approval && !job.inputs.length) {
              job.phase = 'waiting'
              job.stage = tr('Processing', 'Đang xử lý')
            }
          }
          if (ev.event === 'input_request') {
            if (!job.inputs.some((a) => a.id === ev.id)) job.inputs.push(ev)
          }
          if (ev.event === 'input_end') {
            job.inputs = job.inputs.filter((a) => a.id !== ev.id)
            if (!job.approval && !job.inputs.length) {
              job.phase = 'waiting'
              job.stage = tr('Processing', 'Đang xử lý')
            }
          }
          if (ev.event === 'network_retry') {
            job.phase = 'waiting'
            job.stage = tr('Reconnecting', 'Đang kết nối lại') + ' · ' + ev.attempt + '/2'
          }
          if (ev.event === 'round') {
            job.phase = 'waiting'
            job.stage = tr('Processing', 'Đang xử lý')
            job.round = ev.round
          }
          if (ev.event === 'start') {
            job.phase = 'tool'
            if (ev.name?.startsWith('browser_') && ev.name !== 'browser_close') job.browsing = true
            job.stage = ev.name
          }
          if (ev.event === 'tool') {
            job.phase = 'waiting'
            job.stage = tr('Processing', 'Đang xử lý')
          }
          if (ev.event === 'subagent_start') {
            job.activeAgents++
            job.phase = 'tool'
            job.stage = 'Subagent · ' + ev.name
          }
          if (ev.event === 'subagent_step') {
            job.phase = 'tool'
            job.stage = 'Subagent · ' + ev.stage
          }
          if (ev.event === 'subagent_end') {
            job.activeAgents = Math.max(0, job.activeAgents - 1)
            job.phase = job.activeAgents ? 'tool' : 'waiting'
            job.stage = tr('Processing', 'Đang xử lý')
          }
          if (ev.event === 'thinking' && ev.text) {
            job.stage = tr('Thinking', 'Đang suy nghĩ')
          }
          if (ev.event === 'text' && ev.text) {
            job.stage = tr('Replying', 'Đang trả lời')
            job.phase = 'reply'
          }
          if (job.approval) {
            job.phase = 'review'
            job.stage = tr('Waiting for approval', 'Chờ bạn duyệt')
          }
          if (job.inputs.length) {
            job.phase = 'review'
            job.stage = tr('Waiting for your input', 'Chờ bạn nhập thông tin')
          }
          if (ev.event !== 'text' && ev.event !== 'thinking') draw()
          receive(ev)
        },
      )
    } finally {
      jobs.delete(key)
      draw()
    }
  }
  const saveSnapshot = (item: Row) =>
    serialized('threads' + item.id, () => rpc('save', { kind: 'threads', item }))
  async function dispatch(thread: Row, request: Envelope) {
    if (jobs.has(thread.id)) {
      const q = draft(thread.id).queue
      updateDraft(
        thread.id,
        {
          queue: [...q, request],
          text: '',
          files: [],
          ...(request.routing?.kind === 'delegate' ? { routing: null } : {}),
        },
        true,
      )
      return
    }
    if ((request.scope || '') !== (get().cloud?.scope || '')) {
      updateDraft(thread.id, { paused: true }, true)
      toast(
        tr(
          'Account changed. Review and resend pending messages.',
          'Tài khoản đã đổi. Kiểm tra và gửi lại tin đang chờ.',
        ),
      )
      return
    }
    const bound = thread.projectId
      ? get().projects.find((p) => p.id === thread.projectId)?.root
      : thread.root
    if (
      draft(thread.id).queue.includes(request) &&
      ((request.projectId || '') !== (thread.projectId || '') || (bound || '') !== request.root)
    ) {
      updateDraft(thread.id, { paused: true }, true)
      toast(
        tr(
          'Workspace changed. Remove and resend the queued message.',
          'Workspace đã đổi. Hãy xóa và gửi lại tin đang chờ.',
        ),
      )
      return
    }
    const base = get().accounts.find((v) => v.id === request.account)
    const account = base && request.model ? { ...base, model: request.model } : base
    if (request.account && !account) {
      if (draft(thread.id).queue.length) updateDraft(thread.id, { paused: true }, true)
      toast(
        tr(
          'Account was removed. Select another model before sending.',
          'Tài khoản đã bị gỡ. Chọn lại mô hình trước khi gửi.',
        ),
      )
      return
    }
    const t = request.resumeId
      ? { ...thread, archived: false }
      : {
          ...thread,
          routing: request.routing?.kind === 'orchestrator' ? request.routing : undefined,
          account: request.account,
          model: account?.model,
          mode: request.mode,
          root: thread.projectId ? '' : request.root,
          archived: false,
        }
    const user = { role: 'user', content: request.input, files: request.files, time: Date.now() }
    const messages = [...(thread.messages || []), user]
    const local = isLocalCommand(request.input)
    const selected = request.routing?.planner
    const displayAccount = selected ? get().accounts.find((v) => v.id === selected.account) : account
    const reply: EventData = {
      role: 'assistant',
      content: '',
      thinking: '',
      logs: [],
      subagents: [],
      changes: [],
      citations: [],
      verifications: [],
      warnings: [],
      model:
        displayAccount && !local
          ? labelOf(selected ? { ...displayAccount, model: selected.model } : displayAccount)
          : tr('Local command', 'Lệnh cục bộ'),
      modelId: local ? undefined : displayAccount?.id,
      time: Date.now(),
      pending: true,
    }
    const snapshot = () => ({
      ...t,
      updated: Date.now(),
      messages: [
        ...messages,
        {
          ...reply,
          logs: [...reply.logs],
          subagents: reply.subagents.map((s: EventData) => ({
            ...s,
            transcript: s.transcript ? [...s.transcript] : undefined,
          })),
          changes: [...reply.changes],
          citations: [...reply.citations],
          verifications: [...reply.verifications],
          warnings: [...reply.warnings],
        },
      ],
    })
    // Leave headroom for output and metadata below the local API body limit.
    const bytes = new Blob([JSON.stringify(snapshot())]).size
    if (bytes > 20 * 1024 * 1024) {
      toast(
        tr(
          'Chat exceeds 20 MB. Start a new chat or remove some images.',
          'Cuộc chat đã lớn hơn 20 MB. Hãy mở chat mới hoặc bỏ bớt ảnh.',
        ),
      )
      return
    }
    const waiting = draft(t.id)
    const resuming = waiting.queue[0]?.id === request.id
    if (resuming) updateDraft(t.id, { queue: waiting.queue.slice(1), paused: false }, true)
    put('threads', snapshot())
    let pending = 0,
      dirty = false,
      newThinkingRound = false
    const checkpoint = setInterval(() => {
      if (dirty) {
        dirty = false
        saveSnapshot(snapshot()).catch((e) => toast(message(e)))
      }
    }, 2000)
    try {
      await run(
        t.id,
        {
          thread: t.id,
          root: request.root,
          account: selected?.account || request.account,
          model: selected?.model || account?.model || undefined,
          scope: request.scope || '',
          mode: request.mode,
          resumeId: request.resumeId,
          routing: request.routing,
          messages: request.resumeId ? [user] : chatContext(messages),
        },
        (ev) => {
          if (ev.event === 'thinking' && ev.text) {
            if (newThinkingRound && reply.thinking && !reply.thinking.endsWith('\n\n')) {
              reply.thinking += '\n\n'
            }
            newThinkingRound = false
            reply.thinking = (reply.thinking || '') + ev.text
          }
          if (ev.event === 'text') reply.content += ev.text
          if (ev.event === 'start') reply.action = ev
          if (ev.event === 'tool' && !ev.subagent) {
            reply.logs.push({ ...ev, detail: ev.name === reply.action?.name ? reply.action.detail : '' })
            delete reply.action
          }
          if (ev.event === 'subagent_start') {
            const existing = reply.subagents.findIndex((s: EventData) => s.id === ev.id)
            const prior = reply.subagents[existing]
            const active = {
              id: ev.id,
              agent: ev.agent,
              name: ev.name,
              role: ev.role,
              model: ev.model,
              readOnly: ev.readOnly,
              isolation: ev.isolation,
              maxRounds: ev.maxRounds,
              maxTools: ev.maxTools,
              prompt: ev.prompt,
              stage: tr('Starting…', 'Đang khởi chạy…'),
              transcript: prior?.transcript || [],
              running: true,
            }
            if (prior) reply.subagents[existing] = active
            else reply.subagents.push(active)
          }
          if (ev.event === 'subagent_step') {
            const target = reply.subagents.find((s: EventData) => s.id === ev.id)
            if (target) target.stage = ev.stage
          }
          if (ev.event === 'subagent_log') {
            const target = reply.subagents.find((s: EventData) => s.id === ev.id)
            if (target) {
              target.transcript = [...(target.transcript || []), ev.entry].slice(-80)
            }
          }
          if (ev.event === 'subagent_end') {
            const target = reply.subagents.find((s: EventData) => s.id === ev.id)
            if (target) {
              target.running = false
              target.ok = ev.ok
              target.status = ev.status
              target.canResume = ev.canResume
              target.ms = ev.ms
              target.rounds = ev.rounds
              target.maxRounds = ev.maxRounds ?? target.maxRounds
              target.tools = ev.tools
              target.maxTools = ev.maxTools ?? target.maxTools
              target.usage = ev.usage
              target.artifactId = ev.artifactId
              target.editsMade = ev.editsMade
              target.summary = ev.summary
              delete target.stage
            }
          }
          if (ev.event === 'usage' && !ev.subagent) reply.usage = ev
          if (ev.event === 'citation' && ev.item && !ev.subagent) {
            if (!reply.citations.some((c: EventData) => c.id === ev.item.id)) {
              reply.citations.push(ev.item)
            }
          }
          if (ev.event === 'verify' && !ev.subagent) reply.verifications.push(ev)
          if (ev.event === 'budget_warning') reply.warnings.push(ev)
          if (ev.event === 'budget_extended')
            reply.warnings.push({ kind: 'extended', percent: 0, limits: ev.limits })
          if (ev.event === 'context_compacted' && !ev.subagent)
            reply.warnings.push({ ...ev, kind: 'context_compacted' })
          if (ev.event === 'checkpoint' && ev.item) reply.checkpoint = ev.item
          if (ev.event === 'orchestrator_start') {
            reply.orchestrator = {
              id: ev.id,
              name: ev.name,
              totalStages: ev.stages,
              stages: [],
              running: true,
            }
          }
          if (ev.event === 'orchestrator_stage' && reply.orchestrator) {
            const list = [...(reply.orchestrator.stages || [])]
            const existing = list.find((st: EventData) => st.index === ev.index)
            if (existing) existing.status = ev.status
            else list.push({ index: ev.index, name: ev.name, status: ev.status })
            reply.orchestrator = { ...reply.orchestrator, stages: list }
          }
          if (ev.event === 'orchestrator_end' && reply.orchestrator) {
            reply.orchestrator = { ...reply.orchestrator, running: false }
          }
          if (ev.event === 'change') reply.changes.push(ev.item)
          if (ev.event === 'round') {
            reply.round = ev.round
            newThinkingRound = true
          }
          dirty = true
          if (!pending)
            pending = window.setTimeout(() => {
              pending = 0
              put('threads', snapshot())
            }, 40)
        },
        () => saveSnapshot(snapshot()),
      )
    } catch (e) {
      if ((e as Error).name === 'AbortError') reply.stopped = true
      reply.error = reply.stopped ? tr('Stopped.', 'Đã dừng.') : message(e)
    } finally {
      clearInterval(checkpoint)
      clearTimeout(pending)
      delete reply.action
      delete reply.pending
      reply.duration = Date.now() - reply.time
      const final = snapshot()
      put('threads', final)
      saveSnapshot(final).catch((e) =>
        toast(tr('Could not save chat · ', 'Chưa lưu được chat · ') + message(e)),
      )
      const queued = draft(t.id)
      if (queued.queue.length && !queued.paused) {
        if (reply.error) updateDraft(t.id, { paused: true }, true)
        else void dispatch(final, queued.queue[0])
      }
    }
  }
  async function approve(key: string, allow: boolean) {
    const job = jobs.get(key),
      ev = job?.approval
    if (!ev || !job) return
    if (ev.answering) return
    ev.answering = true
    job.phase = allow ? 'tool' : 'waiting'
    job.stage = allow ? tr('Executing', 'Đang thực hiện') : tr('Denied', 'Đã từ chối')
    draw()
    try {
      await rpc('approve', { id: ev.id, allow })
      job.approvals = job.approvals.filter((a) => a.id !== ev.id)
    } catch (e) {
      ev.answering = false
      toast(message(e))
    } finally {
      if (job.approval) {
        job.phase = 'review'
        job.stage = tr('Waiting for approval', 'Chờ bạn duyệt')
      }
      draw()
    }
  }
  async function answerInput(key: string, id: string, value?: EventData) {
    const job = jobs.get(key)
    const ev = job?.inputs.find((item) => item.id === id)
    if (!job || !ev || ev.answering) return
    ev.answering = true
    draw()
    try {
      await rpc('input_response', value ? { id, value } : { id, cancel: true })
      job.inputs = job.inputs.filter((item) => item.id !== id)
    } catch (e) {
      ev.answering = false
      toast(message(e))
    } finally {
      if (!job.approval && !job.inputs.length) {
        job.phase = 'waiting'
        job.stage = tr('Processing', 'Đang xử lý')
      }
      draw()
    }
  }
  return {
    jobs,
    draft,
    updateDraft,
    forget,
    run,
    dispatch,
    approve,
    answerInput,
    stop: (key: string) => jobs.get(key)?.controller.abort(),
  }
}
