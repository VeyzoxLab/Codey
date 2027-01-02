import { useState, useEffect, useRef, useLayoutEffect, useMemo } from 'react'
import {
  Paperclip,
  Plus,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Mic,
  Square,
  Bot as AgentIcon,
  Check,
  X,
  MessageCircle,
  ListChecks,
  CodeXml,
  Copy,
  ClipboardCheck,
  TextQuote,
  FileText,
  FolderOpen,
  ListPlus,
  ArrowUpRight,
  RefreshCcw,
  Archive,
  GitFork,
  Pencil,
  ImagePlus,
  ArrowDown,
  ListEnd,
  GitCompareArrows,
  LoaderCircle,
  PanelRight,
  Shield,
  ShieldAlert,
} from 'lucide-react'
import { lazy, Suspense, useCallback } from 'react'
import { Signal } from './visuals'
import { Bot, jobMood } from './mascot'
import { Thinking } from './thinking'
import { Logo } from './logos'
import { ModelButton } from './models'
import { Today } from './tasks'
import { Dialog, useApp } from './state'
import type { Attachment } from './runs'
import {
  type Row,
  type Mode,
  type EventData,
  modes,
  modeLabel,
  newTask,
  isLocalCommand,
  rpc,
  dirName,
} from './api'
import { tr, uiLocale } from './i18n'

const Answer = lazy(() => import('./answer'))
const modeIcons = { agent: AgentIcon, chat: MessageCircle, plan: ListChecks, code: CodeXml }
const getModeHint = (m: Mode) => {
  switch (m) {
    case 'agent':
      return tr('Use tools and carry out tasks', 'Dùng công cụ và thực hiện công việc')
    case 'chat':
      return tr('Chat only, without tools', 'Chỉ trò chuyện, không dùng công cụ')
    case 'plan':
      return tr('Read context and propose a checklist', 'Đọc ngữ cảnh và đề xuất checklist')
    case 'code':
      return tr('Chain tools with JavaScript', 'Kết hợp công cụ qua JavaScript')
  }
}

async function readAttachment(file: File): Promise<Attachment> {
  const photo = ['image/png', 'image/jpeg', 'image/webp'].includes(file.type)
  if (!photo) {
    if (file.size > 150000 || file.type.startsWith('image/'))
      throw new Error(
        tr(
          'Choose a PNG, JPEG, WebP image or a text file under 150 KB.',
          'Chọn ảnh PNG, JPEG, WebP hoặc tệp văn bản dưới 150 KB.',
        ),
      )
    const text = await file.text()
    if (text.includes('\0') || text.includes('\ufffd'))
      throw new Error(tr('Could not read UTF-8 text file.', 'Không thể đọc tệp văn bản UTF-8.'))
    return { name: file.name, text }
  }
  if (file.size > 3 * 1024 * 1024)
    throw new Error(tr('Each image must be at most 3 MB.', 'Mỗi ảnh tối đa 3 MB.'))
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result))
    reader.onerror = () => reject(new Error(tr('Could not read image.', 'Không đọc được ảnh.')))
    reader.readAsDataURL(file)
  })
  return { name: file.name, text: '', data }
}
const getCommands = (): [string, string][] => [
  ['/today', tr("View today's tasks", 'Xem việc hôm nay')],
  ['/todo', tr('Add a local task', 'Thêm việc cục bộ')],
  ['/plan', tr('Create a plan', 'Lập kế hoạch')],
  ['/review', tr('Request a code review', 'Yêu cầu rà soát mã nguồn')],
  ['/code', tr('Use Code Mode', 'Dùng Code Mode')],
  ['/files', tr('Open folder and find files', 'Mở thư mục và tìm tệp')],
  ['/help', tr('Keyboard shortcuts', 'Phím tắt')],
  ['/tasks', tr('Open tasks', 'Mở việc cần làm')],
  ['/models', tr('Select model', 'Chọn model')],
  ['/settings', tr('Open settings', 'Mở cài đặt')],
  ['/new', tr('Start a new chat', 'Bắt đầu chat mới')],
  ['/subagent', tr('Create subagent', 'Tạo subagent')],
  ['/orchestrator', tr('Run a multi-stage Orchestrator', 'Chạy Orchestrator đa giai đoạn')],
  ['/skills', tr('Open built-in skills', 'Mở kỹ năng tích hợp')],
  ['/browse', tr('Open built-in browser', 'Mở trình duyệt nhẹ tích hợp')],
  ['/graph', tr('Open Graphify code graph', 'Mở đồ thị mã nguồn Graphify')],
  ['/memory', tr('Open memory & AGENTS.md', 'Mở bộ nhớ & AGENTS.md')],
  ['/vault', tr('Open local vault', 'Mở két bí mật cục bộ')],
  ['/verify', tr('Run Verification Loop', 'Chạy Verification Loop')],
  ['/monitor', tr('Open Monitor & Usage', 'Mở trang Giám sát mức sử dụng')],
]
const getPolicyMenuOptions = (): [string, string, string][] => [
  ['ask', 'Ask for Approve', tr('Always ask before actions', 'Luôn hỏi trước mọi thao tác')],
  [
    'auto_review',
    'Auto Review',
    tr('Auto-approve safe work; ask on risky actions', 'Tự duyệt việc an toàn; hỏi khi rủi ro'),
  ],
  ['turbo', 'Turbo', tr('Auto-approve within the sandbox', 'Tự duyệt trong sandbox')],
]
const getPolicyShortLabel = (p: string) =>
  p === 'turbo' ? 'Turbo' : p === 'auto_review' ? 'Auto' : tr('Ask', 'Hỏi')
function normalizeApprovalPolicy(val?: string): 'ask' | 'auto_review' | 'turbo' {
  if (val === 'turbo') return 'turbo'
  if (val === 'auto_review' || val === 'auto_read' || val === 'auto_edit') return 'auto_review'
  return 'ask'
}

export function Composer({
  text,
  setText,
  send,
  files,
  home,
}: {
  text: string
  setText: (s: string) => void
  send: (s: string, files: Attachment[]) => void
  files: Attachment[]
  home: boolean
}) {
  const {
    blood,
    project,
    current,
    root,
    job,
    account,
    data,
    mode,
    setMode,
    routing,
    selectRoute,
    nav,
    popup,
    busy,
    stop,
    toast,
    compose,
    attach: setFiles,
    panel,
    settings,
  } = useApp()
  const [menu, setMenu] = useState('')
  const menuRef = useRef('')
  menuRef.current = menu
  const alive = useRef(true)
  const latestText = useRef(text)
  latestText.current = text
  const latestSetText = useRef(setText)
  latestSetText.current = setText
  const [turboConfirm, setTurboConfirm] = useState(false)
  const activePolicy = normalizeApprovalPolicy(data.settings.approvalPolicy)
  const [reading, setReading] = useState(false)
  const [cursor, point] = useState(0)
  const [atFiles, setAtFiles] = useState<string[]>([])
  const atMatch = /(?:^|\s)@([^\s]*)$/.exec(text)
  const atQuery = atMatch ? atMatch[1] : null
  const commands = getCommands()
  const choices = commands.filter(([cmd]) => cmd.startsWith(text.toLowerCase()))
  const showCommands = menu === 'commands' && text.startsWith('/') && choices.length > 0
  const rankedAt = (() => {
    if (menu !== 'at' || atQuery === null) return []
    const q = atQuery.toLocaleLowerCase()
    return atFiles
      .map((path) => {
        const lower = path.toLocaleLowerCase()
        const base = dirName(path).toLocaleLowerCase()
        const pos = q ? lower.indexOf(q) : 0
        if (q && pos < 0) return null
        const exact = q && (base === q || lower === q) ? 1 : 0
        const prefix = q && (base.startsWith(q) || lower.startsWith(q)) ? 1 : 0
        const boundary = q && (pos === 0 || ['/', '\\', '_', '-', '.'].includes(lower[pos - 1])) ? 1 : 0
        const score = q
          ? blood.score_match(q.length, path.length, exact, prefix, boundary, pos)
          : 200 - Math.min(120, path.length)
        return { path, score }
      })
      .filter((x): x is { path: string; score: number } => !!x)
      .sort((a, b) => b.score - a.score || a.path.localeCompare(b.path))
      .slice(0, 8)
  })()
  const showAt = menu === 'at' && atQuery !== null
  useEffect(() => {
    if (!showAt || !root) return
    let active = true
    rpc('workspace', { root, thread: current, tool: 'list_files', args: { path: '.' } })
      .then((res) => {
        if (!active) return
        const names = (res?.entries || [])
          .filter((e: EventData) => e.type === 'file')
          .map((e: EventData) => String(e.path).replaceAll('\\', '/'))
        setAtFiles(names)
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [showAt, root, current])
  async function pickAtFile(path: string) {
    setMenu('')
    if (files.length >= 6) {
      toast(tr('You can attach up to 6 files per turn.', 'Chỉ đính kèm tối đa 6 tệp mỗi lượt.'))
      return
    }
    try {
      const file = await rpc('workspace', {
        root,
        thread: current,
        tool: 'read_file',
        args: { path, max_lines: 1000, start_line: 1 },
      })
      setFiles([...files.filter((f) => f.name !== file.path), { name: file.path, text: file.content }])
      setText(text.replace(/(?:^|\s)@[^\s]*$/, (m) => (m.startsWith(' ') ? ' ' : '')))
      toast(tr('Attached ', 'Đã đính kèm ') + file.path)
      area.current?.focus()
    } catch (e) {
      toast((e as Error).message)
    }
  }
  const activeThread = current ? data.threads.find((t) => t.id === current) : undefined
  const contextPct = useMemo(
    () =>
      activeThread && activeThread.messages.length
        ? blood.context_health(
            JSON.stringify(activeThread.messages).length,
            20_000_000,
            activeThread.messages.length,
            40,
          )
        : 0,
    [activeThread?.messages, blood],
  )
  function command(cmd: string) {
    setMenu('')
    if (cmd === '/today' || cmd === '/todo') {
      setMode('agent')
      setText(cmd + (cmd === '/todo' ? ' ' : ''))
    }
    if (cmd === '/plan') {
      setMode('plan')
      setText(tr('Plan out ', 'Lập kế hoạch cho '))
    }
    if (cmd === '/review') {
      setMode('plan')
      setText(
        tr(
          'Review the code, find bugs, and suggest tests for ',
          'Rà soát mã nguồn, tìm lỗi và đề xuất cách kiểm thử cho ',
        ),
      )
    }
    if (cmd === '/code') {
      setMode('code')
      setText('')
    }
    if (cmd === '/files') {
      setText('')
      panel('files')
    }
    if (cmd === '/help') {
      setText('')
      popup('keys')
    }
    if (cmd === '/tasks') {
      setText('')
      nav('tasks')
    }
    if (cmd === '/models') {
      setText('')
      setMenu('model')
    }
    if (cmd === '/settings') {
      setText('')
      nav('settings')
    }
    if (cmd === '/new') {
      setText('')
      nav('chat')
    }
    if (cmd === '/subagent' || cmd === '/orchestrator') {
      setText('')
      popup(cmd === '/subagent' ? 'delegate' : 'orchestrator')
    }
    if (cmd === '/skills') {
      setText('')
      panel('skills')
    }
    if (cmd === '/browse') {
      setText('')
      panel('browser')
    }
    if (cmd === '/graph') {
      setText('')
      panel('graph')
    }
    if (cmd === '/memory') {
      setText('')
      panel('memory')
    }
    if (cmd === '/vault') {
      setText('')
      panel('vault')
    }
    if (cmd === '/verify') {
      setMode('agent')
      setText(
        tr(
          'Run verify_changes to verify the current changes.',
          'Chạy verify_changes để kiểm chứng thay đổi hiện tại.',
        ),
      )
    }
    if (cmd === '/monitor') {
      setText('')
      nav('monitor')
    }
    if (
      ![
        '/files',
        '/help',
        '/tasks',
        '/models',
        '/settings',
        '/new',
        '/skills',
        '/browse',
        '/graph',
        '/memory',
        '/vault',
        '/monitor',
      ].includes(cmd)
    )
      area.current?.focus()
  }
  const [listening, setListening] = useState(false),
    [transcript, setTranscript] = useState('')
  const area = useRef<HTMLTextAreaElement>(null),
    input = useRef<HTMLInputElement>(null),
    container = useRef<HTMLDivElement>(null)
  const mic = useRef<any>(null),
    level = useRef(0)
  const toggle = (name: string) => setMenu(menu === name ? '' : name)
  useLayoutEffect(() => {
    const el = area.current!
    el.style.height = '0px'
    el.style.height = Math.min(200, Math.max(el.scrollHeight, home ? 52 : 38)) + 'px'
  }, [text, home, transcript])
  useEffect(() => {
    if (!listening || !navigator.mediaDevices?.getUserMedia) return
    let disposed = false,
      frame = 0,
      source: MediaStream | undefined,
      audio: AudioContext | undefined
    const release = () => {
      disposed = true
      cancelAnimationFrame(frame)
      source?.getTracks().forEach((track) => track.stop())
      void audio?.close()
      level.current = 0
    }
    navigator.mediaDevices
      .getUserMedia({ audio: true })
      .then((stream) => {
        if (disposed) {
          stream.getTracks().forEach((track) => track.stop())
          return
        }
        source = stream
        audio = new AudioContext()
        const analyser = audio.createAnalyser()
        analyser.fftSize = 512
        audio.createMediaStreamSource(stream).connect(analyser)
        const samples = new Float32Array(analyser.fftSize)
        function measure() {
          analyser.getFloatTimeDomainData(samples)
          const power = samples.reduce((sum, x) => sum + x * x, 0) / samples.length
          level.current = Math.min(1, Math.sqrt(power) * 9 + 0.06)
          frame = requestAnimationFrame(measure)
        }
        measure()
      })
      .catch(release)
    return release
  }, [listening])
  useEffect(() => {
    function close(e: PointerEvent) {
      if (
        !container.current?.contains(e.target as Node) ||
        !(e.target as HTMLElement).closest('.trigger,.pop')
      )
        setMenu('')
    }
    function esc(e: KeyboardEvent) {
      if (e.key === 'Escape' && menuRef.current) {
        e.preventDefault()
        setMenu('')
      }
    }
    window.addEventListener('pointerdown', close)
    window.addEventListener('keydown', esc)
    return () => {
      window.removeEventListener('pointerdown', close)
      window.removeEventListener('keydown', esc)
      alive.current = false
      mic.current?.abort()
    }
  }, [])
  async function attach(list: FileList | null) {
    if (!list?.length || reading) return
    if (files.length + list.length > 6) {
      toast(tr('You can attach up to 6 files per turn.', 'Mỗi lượt có thể đính kèm tối đa 6 tệp.'))
      return
    }
    setReading(true)
    try {
      const next = [...files, ...(await Promise.all(Array.from(list).map(readAttachment)))]
      if (next.reduce((n, f) => n + (f.data?.length || 0), 0) > 12000000)
        throw new Error(
          tr('Total image size cannot exceed ~9 MB.', 'Tổng dung lượng ảnh tối đa khoảng 9 MB.'),
        )
      setFiles(next)
      area.current?.focus()
    } catch (e) {
      toast((e as Error).message)
    } finally {
      setReading(false)
    }
  }
  function listen() {
    if (listening) {
      mic.current?.stop()
      return
    }
    const Recognition = (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition
    if (!Recognition) {
      area.current?.focus()
      toast(
        tr(
          'WebView does not support speech recognition. Press Windows + H for dictation.',
          'WebView không hỗ trợ nhận giọng nói. Nhấn Windows + H để đọc chính tả.',
        ),
      )
      return
    }
    const r = new Recognition()
    mic.current = r
    r.lang = uiLocale()
    r.interimResults = true
    r.continuous = false
    let last = ''
    r.onstart = () => {
      setListening(true)
      level.current = 0.3
    }
    r.onsoundstart = () => (level.current = 0.8)
    r.onresult = (ev: any) => {
      last = Array.from(ev.results)
        .map((i: any) => i[0].transcript)
        .join('')
      setTranscript(last)
    }
    r.onerror = () => {
      toast(
        tr(
          'Could not capture voice. Check mic permissions or use Windows + H.',
          'Không nhận được giọng nói. Kiểm tra quyền mic hoặc dùng Windows + H.',
        ),
      )
    }
    r.onend = () => {
      mic.current = null
      if (!alive.current) return
      setListening(false)
      level.current = 0
      setTranscript('')
      if (last) latestSetText.current((latestText.current + ' ' + last).trim())
      area.current?.focus()
    }
    try {
      r.start()
    } catch {
      toast(tr('Could not start microphone. Use Windows + H.', 'Không thể bật micro. Dùng Windows + H.'))
    }
  }
  function submit() {
    if (reading || listening) return
    if (!text.trim() && !files.length) {
      area.current?.focus()
      return
    }
    if (!account && !isLocalCommand(text)) {
      setMenu('model')
      return
    }
    send(text.trim() || tr('Summarize the attached files', 'Tóm tắt tệp đính kèm'), files)
    setMenu('')
  }
  const name = data.cloud?.displayName || data.settings.name
  const phase = listening
    ? 'listening'
    : reading
      ? 'reading'
      : job?.phase || (text.trim() || files.length ? 'ready' : 'idle')
  return (
    <>
      {home && project && (
        <div className="greeting project-title">
          <h1>{project.name}</h1>
          <button onClick={() => popup('project', project)}>
            {tr('Project settings', 'Cài đặt dự án')}
          </button>
        </div>
      )}
      {home && !project && (
        <div className="greeting">
          <Bot state={phase} />
          <h1>
            {name
              ? tr(`Hi ${name}!`, 'Chào ' + name + '!')
              : tr('Where should we start?', 'Mình bắt đầu từ đâu?')}
          </h1>
        </div>
      )}
      <div
        className={'composer ' + (listening ? 'listening ' : '') + (home ? '' : 'docked')}
        data-state={phase}
        ref={container}
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault()
          attach(e.dataTransfer.files)
        }}
      >
        <Signal phase={phase} level={level} />
        {!home && !busy && (listening || reading) && <Bot mini state={phase} />}
        {!!files.length && (
          <div className="attachment-list">
            {files.map((f, i) => (
              <button key={i} onClick={() => setFiles(files.filter((_, j) => j !== i))}>
                {f.data ? <img alt="" src={f.data} /> : <FileText />}
                <span className="ellipsis">{f.name}</span>
                <X />
              </button>
            ))}
          </div>
        )}
        {showCommands && (
          <div className="pop command-menu">
            {choices.map(([cmd, title], i) => (
              <button className={i === cursor ? 'focused' : ''} key={cmd} onClick={() => command(cmd)}>
                <code>{cmd}</code>
                {title}
              </button>
            ))}
          </div>
        )}
        {showAt && (
          <div className="pop command-menu">
            {!root ? (
              <button
                type="button"
                className="focused"
                onClick={() => {
                  setMenu('')
                  popup('folder')
                }}
              >
                <FolderOpen size={15} />
                {tr('Select a folder to attach files…', 'Chọn thư mục để đính kèm tệp…')}
              </button>
            ) : rankedAt.length ? (
              rankedAt.map((item, i) => (
                <button
                  type="button"
                  key={item.path}
                  className={i === cursor ? 'focused' : ''}
                  onClick={() => void pickAtFile(item.path)}
                >
                  <FileText size={15} />
                  <span className="ellipsis grow">{item.path}</span>
                </button>
              ))
            ) : (
              <button
                type="button"
                onClick={() => {
                  setMenu('')
                  panel('files')
                }}
              >
                <FolderOpen size={15} />
                {tr('Open files panel to search deeper…', 'Mở bảng tệp để tìm sâu hơn…')}
              </button>
            )}
          </div>
        )}
        {routing && (
          <div className="route-active">
            <button type="button" className="subtle ellipsis" onClick={() => popup(routing.kind)}>
              {routing.kind === 'delegate'
                ? routing.name +
                  ' · ' +
                  (routing.canWrite && mode === 'agent'
                    ? tr('Can edit', 'Có thể sửa')
                    : tr('Read only', 'Chỉ đọc'))
                : 'Orchestrator · ' + routing.planner.model + ' → ' + routing.executor?.model}
            </button>
            <button
              type="button"
              className="icon"
              title={tr('Use single model', 'Dùng một model')}
              onClick={() => selectRoute()}
            >
              <X size={14} />
            </button>
          </div>
        )}
        <textarea
          ref={area}
          id="message"
          value={listening ? transcript : text}
          readOnly={listening}
          rows={1}
          aria-label={tr('Message', 'Tin nhắn')}
          onPaste={(e) => {
            if (e.clipboardData.files.length) {
              e.preventDefault()
              attach(e.clipboardData.files)
            }
          }}
          onChange={(e) => {
            const v = e.target.value
            point(0)
            if (/^\/[a-z]*$/i.test(v)) setMenu('commands')
            else if (/(?:^|\s)@[^\s]*$/.test(v)) setMenu('at')
            else setMenu('')
            setText(v)
          }}
          placeholder={
            listening
              ? tr('Listening…', 'Đang nghe…')
              : routing?.kind === 'delegate'
                ? tr('Assign a task to ', 'Giao việc cho ') + routing.name + '…'
                : mode === 'plan'
                  ? tr('What would you like to plan?', 'Bạn muốn lập kế hoạch gì?')
                  : mode === 'code'
                    ? tr('Describe the automation task…', 'Mô tả tác vụ cần tự động hóa…')
                    : tr(
                        'Ask anything, @ to mention, / for actions',
                        'Hỏi bất cứ điều gì, @ để chọn tệp, / để gọi lệnh',
                      )
          }
          onKeyDown={(e) => {
            if (showAt && root && rankedAt.length && !e.nativeEvent.isComposing) {
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault()
                point((cursor + (e.key === 'ArrowDown' ? 1 : -1) + rankedAt.length) % rankedAt.length)
                return
              }
              if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey)) {
                e.preventDefault()
                void pickAtFile(rankedAt[cursor]?.path || rankedAt[0].path)
                return
              }
            }
            if (showCommands && !e.nativeEvent.isComposing) {
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault()
                point((cursor + (e.key === 'ArrowDown' ? 1 : -1) + choices.length) % choices.length)
                return
              }
              if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey && text !== '/today')) {
                e.preventDefault()
                command(choices[cursor][0])
                return
              }
            }
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
              const ctrlSend = data.settings.sendKey === 'ctrlEnter'
              if (ctrlSend ? e.ctrlKey || e.metaKey : !e.shiftKey) {
                e.preventDefault()
                submit()
              }
            }
          }}
        />
        <input
          ref={input}
          hidden
          type="file"
          multiple
          disabled={reading}
          onChange={(e) => {
            attach(e.target.files)
            e.target.value = ''
          }}
        />
        <div className="bar">
          <div className="anchor">
            <button
              title={tr('Add context', 'Thêm ngữ cảnh')}
              className="round plus-btn trigger"
              onClick={() => toggle('plus')}
            >
              <Plus size={18} />
            </button>
            {menu === 'plus' && (
              <div className="pop">
                <button
                  onClick={() => {
                    input.current?.click()
                    setMenu('')
                  }}
                >
                  <ImagePlus />
                  {tr('Text file or image', 'Tệp văn bản hoặc ảnh')}
                </button>
                <button
                  onClick={() => {
                    panel('files')
                    setMenu('')
                  }}
                >
                  <PanelRight />
                  {tr('Find files in project', 'Tìm tệp trong dự án')}
                </button>
                <button
                  onClick={() => {
                    popup('folder')
                    setMenu('')
                  }}
                >
                  <FolderOpen />
                  {tr('Workspace folder', 'Thư mục làm việc')}
                </button>
                <button
                  onClick={() => {
                    popup('context')
                    setMenu('')
                  }}
                >
                  <ClipboardCheck />
                  {tr('Attach task', 'Đính kèm công việc')}
                </button>
                <button onClick={() => nav('apps')}>
                  <Archive />
                  {tr('Connect apps', 'Kết nối ứng dụng')}
                </button>
              </div>
            )}
          </div>
          <div className="anchor">
            <button
              className="mode trigger"
              title={tr('Mode', 'Chế độ')}
              aria-expanded={menu === 'mode'}
              onClick={() => toggle('mode')}
            >
              <span className="ellipsis">{modeLabel(mode)}</span>
            </button>
            {menu === 'mode' && (
              <div className="pop mode-pop">
                {(Object.keys(modes) as Mode[]).map((m) => {
                  const I = modeIcons[m]
                  return (
                    <button
                      key={m}
                      onClick={() => {
                        setMode(m)
                        setMenu('')
                        area.current?.focus()
                      }}
                    >
                      <I />
                      <span className="stack grow">
                        {modeLabel(m)}
                        <small>{getModeHint(m)}</small>
                      </span>
                      {m === mode && <Check />}
                    </button>
                  )
                })}
              </div>
            )}
          </div>
          <ModelButton
            open={menu === 'model'}
            toggle={() => toggle('model')}
            close={() => {
              setMenu('')
              area.current?.focus()
            }}
          />
          <div className="grow" />
          {contextPct > 0 && activeThread && (
            <span
              className={'context-meter ' + (contextPct >= 75 ? 'high' : '')}
              title={tr(
                `Context usage (${blood.wasm ? 'Blood WASM' : 'JS'}): ${contextPct}% · ${activeThread.messages.length}/40 msgs`,
                `Mức ngữ cảnh (${blood.wasm ? 'Blood WASM' : 'JS'}): ${contextPct}% · ${activeThread.messages.length}/40 tin`,
              )}
            >
              {contextPct}%
            </span>
          )}
          <div className="anchor policy-anchor">
            <button
              type="button"
              className={'policy-btn trigger ' + (activePolicy === 'turbo' ? 'turbo' : '')}
              title={tr('Rattle approval policy', 'Chính sách duyệt Rattle')}
              aria-expanded={menu === 'policy'}
              onClick={() => toggle('policy')}
            >
              {activePolicy === 'turbo' ? <ShieldAlert size={14} /> : <Shield size={14} />}
              <span className="policy-label">{getPolicyShortLabel(activePolicy)}</span>
              <ChevronDown size={12} />
            </button>
            {menu === 'policy' && (
              <div className="pop policy-pop">
                {getPolicyMenuOptions().map(([val, title, desc]) => (
                  <button
                    key={val}
                    type="button"
                    onClick={() => {
                      setMenu('')
                      if (val === 'turbo' && activePolicy !== 'turbo') {
                        setTurboConfirm(true)
                      } else {
                        void settings({ approvalPolicy: val })
                      }
                      area.current?.focus()
                    }}
                  >
                    {val === 'turbo' ? <ShieldAlert size={15} /> : <Shield size={15} />}
                    <span className="stack grow">
                      {title}
                      <small>{desc}</small>
                    </span>
                    {val === activePolicy && <Check size={15} />}
                  </button>
                ))}
              </div>
            )}
          </div>
          <button
            className={'round mic ' + (listening ? 'live' : '')}
            title={
              listening
                ? tr('Stop listening', 'Dừng nghe')
                : tr('Voice input · browser service', 'Nhập bằng giọng nói · dịch vụ của trình duyệt')
            }
            onClick={listen}
          >
            {listening ? <Square size={13} fill="currentColor" /> : <Mic size={16} />}
          </button>
          {busy && (text.trim() || files.length > 0) && (
            <button
              disabled={reading}
              className="round"
              title={tr('Queue message', 'Xếp hàng tin nhắn')}
              onClick={submit}
            >
              <ListEnd />
            </button>
          )}
          <button
            className="round send"
            title={busy ? tr('Stop', 'Dừng') : tr('Send message', 'Gửi tin nhắn')}
            onClick={busy ? stop : submit}
            disabled={listening || (!busy && (reading || (!text.trim() && !files.length)))}
          >
            {reading && !busy ? (
              <LoaderCircle className="spin" />
            ) : busy ? (
              <Square size={12} fill="currentColor" />
            ) : (
              <ArrowUp size={17} strokeWidth={2.4} />
            )}
          </button>
        </div>
      </div>
      {turboConfirm && (
        <Dialog
          title={tr('Confirm Turbo mode (2nd check)', 'Xác nhận bật chế độ Turbo (Lần 2)')}
          close={() => setTurboConfirm(false)}
        >
          <p className="warning">
            {tr(
              'Turbo approves enabled tools automatically, including shell and MCP. Commands still need your permission for Internet or external SDK access.',
              'Turbo tự duyệt các công cụ đang bật, gồm shell và MCP. Lệnh cần Internet hoặc SDK bên ngoài vẫn phải xin phép bạn.',
            )}
          </p>
          <p>
            {tr(
              'Only enable this when you fully trust the prompt and current workspace.',
              'Chỉ bật chế độ này khi bạn hoàn toàn tin tưởng prompt và thư mục làm việc hiện tại.',
            )}
          </p>
          <div className="end">
            <button type="button" className="secondary" onClick={() => setTurboConfirm(false)}>
              {tr('Keep safe mode', 'Giữ chế độ an toàn')}
            </button>
            <button
              type="button"
              className="primary delete"
              onClick={() => {
                setTurboConfirm(false)
                void settings({ approvalPolicy: 'turbo' })
                toast(tr('Turbo mode enabled', 'Đã bật chế độ Turbo'))
              }}
            >
              {tr('I understand the risk · Enable Turbo', 'Tôi hiểu rủi ro · Bật Turbo')}
            </button>
          </div>
        </Dialog>
      )}
      {home && (
        <div className="suggestions">
          <button onClick={() => popup('task', newTask())}>
            <ListPlus />
            {tr('Add task', 'Thêm việc')}
          </button>
          <button onClick={() => compose(tr('Create a plan for ', 'Lập kế hoạch cho '), 'plan')}>
            <ListChecks />
            {tr('Plan', 'Lập kế hoạch')}
          </button>
          <button
            onClick={() => {
              compose(
                tr(
                  'Summarize the following and list the key points.\n',
                  'Tóm tắt nội dung sau và nêu các ý chính.\n',
                ),
                'chat',
              )
              input.current?.click()
            }}
          >
            <TextQuote />
            {tr('Summarize', 'Tóm tắt')}
          </button>
          <button onClick={() => compose(tr('Write code to ', 'Viết mã để '), 'agent')}>
            <CodeXml />
            {tr('Write code', 'Viết mã')}
          </button>
        </div>
      )}
    </>
  )
}
function toolBucket(name: string): string {
  if (
    name === 'read_file' ||
    name === 'list_files' ||
    name === 'read_image' ||
    name === 'read_rules' ||
    name === 'read_artifact' ||
    name === 'list_artifacts' ||
    name === 'scratchpad_read' ||
    name === 'git_status' ||
    name === 'git_diff' ||
    name === 'list_tasks'
  )
    return 'read'
  if (name === 'search_files' || name === 'memory_search') return 'search'
  if (
    name === 'write_file' ||
    name === 'edit_file' ||
    name === 'add_task' ||
    name === 'update_task' ||
    name === 'delete_task' ||
    name === 'memory_save' ||
    name === 'memory_delete' ||
    name === 'scratchpad_write' ||
    name === 'save_artifact'
  )
    return 'edit'
  if (
    name === 'run_command' ||
    name === 'verify_changes' ||
    name.includes('job') ||
    name.includes('schedule')
  )
    return 'cmd'
  if (name.startsWith('web_') || name.startsWith('browser_')) return 'web'
  if (name.startsWith('graph_')) return 'graph'
  return 'other'
}

const bucketLabel = (k: string) => {
  switch (k) {
    case 'read':
      return tr('read', 'đọc')
    case 'search':
      return tr('search', 'tìm')
    case 'edit':
      return tr('edit', 'sửa')
    case 'cmd':
      return tr('cmd', 'lệnh')
    case 'web':
      return 'web'
    case 'graph':
      return tr('graph', 'đồ thị')
    default:
      return tr('other', 'khác')
  }
}

function ToolActivityGroup({
  logs,
  action,
  streaming,
  defaultOpen,
}: {
  logs: EventData[]
  action?: EventData
  streaming: boolean
  defaultOpen: boolean
}) {
  const counts = new Map<string, number>()
  let totalMs = 0
  let failed = 0
  for (const log of logs) {
    const b = toolBucket(String(log.name || ''))
    counts.set(b, (counts.get(b) || 0) + 1)
    if (typeof log.ms === 'number') totalMs += log.ms
    if (!log.ok) failed++
  }
  const order = ['read', 'search', 'edit', 'cmd', 'web', 'graph', 'other']
  const breakdown = order
    .filter((k) => counts.has(k))
    .map((k) => `${counts.get(k)} ${bucketLabel(k)}`)
    .join(', ')
  const live = streaming && !!action
  return (
    <details className="tool-group" open={defaultOpen || undefined}>
      <summary>
        <ChevronRight size={14} className="tool-chevron" />
        {live ? (
          <LoaderCircle size={13} className="spin accent" />
        ) : failed > 0 ? (
          <X size={13} className="err-text" />
        ) : (
          <Check size={13} className="ok-text" />
        )}
        <span className="tool-group-title">
          {live
            ? tr(`Running · ${logs.length} steps`, `Đang chạy · ${logs.length} bước`)
            : tr(
                `Ran ${logs.length} ${logs.length === 1 ? 'step' : 'steps'}`,
                `Đã chạy ${logs.length} bước`,
              )}
        </span>
        {breakdown && <small className="tool-group-meta">· {breakdown}</small>}
        {failed > 0 && (
          <small className="err-text">
            · {failed} {tr('failed', 'lỗi')}
          </small>
        )}
        {totalMs > 0 && <small className="tool-group-meta">· {(totalMs / 1000).toFixed(1)}s</small>}
        {live && (
          <span className="tool-group-live ellipsis">
            {action.name}
            {action.detail ? ' ' + action.detail : ''}
          </span>
        )}
      </summary>
      <div className="tool-group-list">
        {logs.map((log: EventData, j: number) => (
          <details className="tool-log" key={j}>
            <summary>
              <ChevronRight size={13} className="tool-chevron" />
              {log.ok ? <Check size={13} className="ok-text" /> : <X size={13} className="err-text" />}
              <strong className="tool-name">{log.name}</strong>
              {log.detail && <span className="tool-detail ellipsis">{log.detail}</span>}
              {log.ms != null && <small className="tool-ms">{(log.ms / 1000).toFixed(1)}s</small>}
            </summary>
            <div className="tool-log-body">
              {log.detail && <code className="tool-full-detail">{log.detail}</code>}
              <pre>{log.summary}</pre>
            </div>
          </details>
        ))}
      </div>
    </details>
  )
}

function ThinkingBlock({
  thinking,
  active,
  pattern,
  label,
  stage,
  round,
}: {
  thinking: string
  active: boolean
  pattern: 'wave' | 'orbit'
  label: string
  stage?: string
  round?: number
}) {
  const [open, setOpen] = useState(false)
  if (!active && !thinking) return null
  return (
    <div className="thinking-block">
      <div className="thinking-line">
        <Thinking
          pattern={pattern}
          label={active ? label : 'Thinked'}
          done={!active}
          expanded={open}
          onToggle={() => setOpen((v) => !v)}
        />
        {active && stage && (
          <small>
            {stage} {round ? ` · ${tr('Round', 'Lượt')} ` + round : ''}
          </small>
        )}
      </div>
      {open && (
        <div className="thinking-drawer">
          {thinking || (active ? tr('Thinking…', 'Đang suy nghĩ…') : '')}
        </div>
      )}
    </div>
  )
}

export function Thread({ thread, again }: { thread: Row; again: (idx: number) => void }) {
  const { busy, popup, toast, save, data, fork, job, panel, insertDraft } = useApp()
  // Keep historical expressions still when opening a conversation.
  const [openedAt] = useState(Date.now)
  const [down, setDown] = useState(false)
  const [atEnd, setAtEnd] = useState(false)
  const byline = useRef<HTMLDivElement>(null)
  const ref = useRef<HTMLDivElement>(null),
    follow = useRef(true)
  // Follow a long response with the same SVG. Reserve its place in the byline
  // so moving it never shifts the transcript or restarts an animation.
  useEffect(() => {
    if (!job || !byline.current) return
    setAtEnd(false)
    const observer = new IntersectionObserver(
      ([entry]) =>
        setAtEnd(
          !entry.isIntersecting && entry.boundingClientRect.bottom <= (entry.rootBounds?.top ?? 0),
        ),
      { root: ref.current },
    )
    observer.observe(byline.current)
    return () => observer.disconnect()
  }, [job])
  useEffect(() => {
    if (job || !atEnd) return
    const timer = window.setTimeout(() => setAtEnd(false), 1250)
    return () => clearTimeout(timer)
  }, [job, atEnd])
  useLayoutEffect(() => {
    const d = ref.current!
    if (follow.current) d.scrollTop = d.scrollHeight
  }, [thread])
  const all: EventData[] = thread.messages
  const [pageSize, setPageSize] = useState(60)
  const start = Math.max(0, all.length - pageSize)
  const previousHeight = useRef(0)
  useLayoutEffect(() => {
    const el = ref.current
    if (el && previousHeight.current) el.scrollTop += el.scrollHeight - previousHeight.current
    previousHeight.current = 0
  }, [pageSize])
  const copy = useCallback(
    async (text: string) => {
      await navigator.clipboard.writeText(text)
      toast(tr('Copied', 'Đã sao chép'))
    },
    [toast],
  )
  return (
    <div
      className="transcript"
      ref={ref}
      onScroll={(e) => {
        const d = e.currentTarget
        follow.current = d.scrollHeight - d.scrollTop - d.clientHeight < 95
        setDown(!follow.current)
      }}
    >
      <div className="conversation">
        {start > 0 && (
          <button
            className="secondary"
            onClick={() => {
              follow.current = false
              previousHeight.current = ref.current?.scrollHeight || 0
              setPageSize((n) => n + 60)
            }}
          >
            {tr('Show earlier messages', 'Xem tin nhắn trước')}
          </button>
        )}
        {all.slice(start).map((m, offset) => {
          const i = start + offset
          const user = m.role === 'user'
          const plan = Array.from(
            (m.content as string).matchAll(/^\s*[-*]\s+\[ \]\s+(.+)/gm),
            (match) => match[1],
          ).slice(0, 30)
          const last = i === all.length - 1
          const streaming = last && busy
          const acc = m.modelId ? data.accounts.find((a) => a.id === m.modelId) : undefined
          const outcome =
            m.stopped || m.error === 'Stopped.' || m.error === 'Đã dừng.'
              ? 'stopped'
              : m.error
                ? 'error'
                : 'success'
          return (
            <article key={i} className={user ? 'user' : 'assistant'}>
              {!user && (
                <div
                  className="byline"
                  ref={last ? byline : undefined}
                  data-tail={(last && atEnd && !down) || undefined}
                >
                  <Bot
                    mini
                    state={streaming && job ? jobMood(job) : outcome}
                    animate={streaming || (last && m.time + m.duration >= openedAt)}
                  />
                  <span style={{ flexShrink: 0 }}>Codey</span>
                  <small
                    title={
                      m.usage
                        ? tr(
                            `Read: ${m.usage.readCalls || 0} · Write/net: ${m.usage.mutateCalls || 0} · Subagents: ${m.usage.subagentCalls || 0} · ${m.usage.elapsedSecs || 0}s`,
                            `Đọc: ${m.usage.readCalls || 0} · Ghi/mạng: ${m.usage.mutateCalls || 0} · Subagent: ${m.usage.subagentCalls || 0} · ${m.usage.elapsedSecs || 0}s`,
                          )
                        : undefined
                    }
                  >
                    {acc && <Logo provider={acc.provider} size={14} />}
                    {m.model}
                    {!streaming && m.duration != null && m.duration > 0
                      ? ' · ' + (m.duration / 1000).toFixed(1) + 's'
                      : ''}
                    {!streaming && m.round > 1 ? ` · ${m.round} ${tr('rounds', 'vòng')}` : ''}
                    {m.usage?.totalTokens ? ` · ${m.usage.totalTokens} tok` : ''}
                    {m.usage?.estCostUsd > 0 ? ` · $${m.usage.estCostUsd.toFixed(4)}` : ''}
                  </small>
                </div>
              )}
              {m.files?.map((f: Attachment, j: number) =>
                f.data ? (
                  <a key={j} className="attached-photo" href={f.data} download={f.name}>
                    <img alt={f.name} src={f.data} />
                  </a>
                ) : (
                  <details key={j}>
                    <summary>
                      <Paperclip />
                      {f.name}
                    </summary>
                    <pre>{f.text}</pre>
                  </details>
                ),
              )}
              {m.orchestrator && (
                <div className="verify-strip">
                  <strong>{m.orchestrator.name}</strong>
                  {(m.orchestrator.stages || []).map((st: EventData) => (
                    <span
                      key={st.index}
                      className={
                        'status-pill ' +
                        (st.status === 'done' ? 'ok' : st.status === 'running' ? 'running' : 'err')
                      }
                    >
                      {st.name}
                    </span>
                  ))}
                </div>
              )}
              {m.subagents?.map((sa: EventData) => (
                <details
                  className={'subagent-card ' + (sa.running ? 'running' : sa.ok ? 'ok' : 'err')}
                  key={sa.id}
                >
                  <summary>
                    {sa.running ? (
                      <LoaderCircle size={15} className="spin accent" />
                    ) : sa.ok ? (
                      <Check size={15} />
                    ) : (
                      <X size={15} />
                    )}
                    <strong>{sa.name}</strong>
                    <span className="subagent-role">{sa.role}</span>
                    <span className="role-pill">
                      {sa.readOnly ? tr('Read-only', 'Chỉ đọc') : tr('Write', 'Ghi tệp')}
                    </span>
                    <small className="ellipsis">
                      {sa.model}
                      {sa.running
                        ? sa.stage
                          ? ' · ' + sa.stage
                          : ''
                        : sa.ms != null
                          ? ` · ${(sa.ms / 1000).toFixed(1)}s · ${sa.rounds || 0} ${tr('rounds', 'vòng')}`
                          : ''}
                    </small>
                  </summary>
                  <div className="subagent-body">
                    {sa.prompt && (
                      <>
                        <small>{tr('Task', 'Nhiệm vụ')}</small>
                        <pre>{sa.prompt}</pre>
                      </>
                    )}
                    {sa.summary && (
                      <>
                        <small>{tr('Result', 'Kết quả')}</small>
                        <pre>{sa.summary}</pre>
                      </>
                    )}
                  </div>
                </details>
              ))}
              {!user && (
                <ThinkingBlock
                  thinking={m.thinking || ''}
                  active={Boolean(streaming && job && (job.phase === 'waiting' || job.phase === 'tool'))}
                  pattern={
                    data.settings.thinking === 'orbit' ||
                    (data.settings.thinking !== 'wave' &&
                      Boolean(job && (job.phase === 'tool' || job.round > 1)))
                      ? 'orbit'
                      : 'wave'
                  }
                  label={
                    job
                      ? job.stage + (job.round ? ` · ${tr('Round', 'Lượt')} ` + job.round : '')
                      : tr('Thinking', 'Đang suy nghĩ')
                  }
                  stage={job && (job.phase === 'tool' || job.round > 1) ? job.stage : undefined}
                  round={job ? job.round : undefined}
                />
              )}
              {(!!m.logs?.length || (streaming && !!m.action)) && (
                <ToolActivityGroup
                  logs={m.logs || []}
                  action={m.action}
                  streaming={streaming}
                  defaultOpen={!!data.settings.expandToolLogs}
                />
              )}
              {user ? (
                <div className="bubble">{m.content}</div>
              ) : (
                <div className="prose">
                  {m.content && (
                    <Suspense fallback={<span style={{ whiteSpace: 'pre-wrap' }}>{m.content}</span>}>
                      <Answer content={m.content} copy={copy} />
                    </Suspense>
                  )}
                </div>
              )}
              {m.warnings?.some((w: EventData) => w.kind === 'no_progress') && (
                <div className="verify-strip">
                  <span className="status-pill warn">
                    ⚠ {tr('No progress detected', 'Không có tiến triển (no-progress)')}
                  </span>
                </div>
              )}
              {m.warnings?.some((w: EventData) => w.kind === 'context_compacted') && (
                <div className="verify-strip">
                  <span className="status-pill">{tr('Context compacted', 'Đã nén ngữ cảnh')}</span>
                </div>
              )}
              {m.checkpoint && (
                <div className="verify-strip">
                  <span className="status-pill warn">
                    Checkpoint (
                    {m.checkpoint.reason === 'no_progress'
                      ? tr('no progress', 'không tiến triển')
                      : tr('budget reached', 'hết ngân sách')}
                    )
                  </span>
                  <button
                    type="button"
                    className="secondary"
                    onClick={() =>
                      insertDraft(
                        m.checkpoint.artifactId
                          ? tr(
                              `Resume from checkpoint artifact \`${m.checkpoint.artifactId}\` (call read_artifact to review state and continue).`,
                              `Tiếp tục từ Checkpoint artifact \`${m.checkpoint.artifactId}\` (gọi read_artifact để xem trạng thái rồi làm tiếp phần còn lại).`,
                            )
                          : tr(
                              'Read the thread scratchpad and finish the remaining work.',
                              'Đọc scratchpad thread và tiếp tục hoàn thành phần việc còn lại.',
                            ),
                      )
                    }
                  >
                    {tr('Resume from checkpoint', 'Tiếp tục từ Checkpoint')}
                  </button>
                </div>
              )}
              {!!m.verifications?.length && (
                <div className="verify-strip">
                  {m.verifications.map((v: EventData, vi: number) => (
                    <span key={vi} className={'status-pill ' + (v.passed ? 'ok' : 'err')}>
                      {v.passed ? '✓' : '✗'} {v.command}
                    </span>
                  ))}
                </div>
              )}
              {!!m.citations?.length && (
                <details className="tool-log citations-strip">
                  <summary>
                    {tr('Sources', 'Nguồn tham chiếu')} ({m.citations.length})
                  </summary>
                  <div className="citation-list">
                    {m.citations.map((c: EventData) => (
                      <div key={c.id} className="citation-row">
                        <code>[{c.id}]</code>
                        <span className="ellipsis grow" title={c.uri}>
                          {c.label}
                        </span>
                        <small>{c.kind}</small>
                      </div>
                    ))}
                  </div>
                </details>
              )}
              {!!m.changes?.length && (
                <button className="change-pill" onClick={() => panel('changes')}>
                  <GitCompareArrows />
                  {m.changes.length}{' '}
                  {tr(m.changes.length === 1 ? 'file write' : 'file writes', 'lần ghi tệp')}{' '}
                  <span className="added">
                    +{m.changes.reduce((sum: number, c: Row) => sum + c.added, 0)}
                  </span>
                  <span className="removed">
                    −{m.changes.reduce((sum: number, c: Row) => sum + c.removed, 0)}
                  </span>
                  <ArrowUpRight />
                </button>
              )}
              {m.error && <div className="error">{m.error}</div>}
              {!streaming && (
                <div className="msg-actions">
                  <button
                    title={tr('Copy', 'Sao chép')}
                    className="icon"
                    onClick={() => copy(m.content)}
                  >
                    <Copy />
                  </button>
                  {m.content && (
                    <button
                      title={tr('Create task from message', 'Tạo việc từ tin nhắn')}
                      className="icon"
                      onClick={() =>
                        popup('task', {
                          ...newTask(m.content.split('\n')[0].slice(0, 120)),
                          note: m.content,
                        })
                      }
                    >
                      <ListPlus />
                    </button>
                  )}
                  {user ? (
                    <button
                      className="icon"
                      title={tr('Edit in new branch', 'Sửa trong nhánh mới')}
                      onClick={() => fork(thread, i, true)}
                    >
                      <Pencil />
                    </button>
                  ) : (
                    <button
                      className="icon"
                      title={tr('Branch from here', 'Tạo nhánh từ đây')}
                      onClick={() => fork(thread, i)}
                    >
                      <GitFork />
                    </button>
                  )}
                  {!user &&
                    !busy &&
                    i === all.length - 1 &&
                    !all[i - 1]?.content.startsWith('/todo ') && (
                      <button
                        className="icon"
                        title={tr('Retry', 'Thử lại')}
                        onClick={() => again(i - 1)}
                      >
                        <RefreshCcw />
                      </button>
                    )}
                  {!user && !!plan.length && (
                    <button
                      className="secondary"
                      onClick={async () => {
                        const unique = Array.from(new Set(plan)).filter(
                          (title) => !data.tasks.some((t) => t.title === title),
                        )
                        for (const title of unique) await save('tasks', newTask(title))
                        toast(tr(`Added ${unique.length} tasks`, 'Đã thêm ' + unique.length + ' việc'))
                      }}
                    >
                      <ListPlus />
                      {tr('Add checklist', 'Thêm checklist')}
                    </button>
                  )}
                </div>
              )}
            </article>
          )
        })}
      </div>
      {down && (
        <button
          title={tr('Scroll to bottom', 'Xuống cuối chat')}
          className="round scroll-down"
          onClick={() => {
            follow.current = true
            ref.current!.scrollTop = ref.current!.scrollHeight
          }}
        >
          <ArrowDown />
        </button>
      )}
    </div>
  )
}
export { Today }
