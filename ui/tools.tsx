import {
  type ComponentType,
  type FormEvent,
  type InputHTMLAttributes,
  useEffect,
  useRef,
  useState,
} from 'react'
import { Diff } from './panels'
import { ThinkingSettings } from './thinking'
import { Bot as Mascot } from './mascot'
import {
  Activity,
  Archive,
  Blocks,
  Bot,
  Check,
  CheckCircle2,
  CodeXml,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  Keyboard,
  UserRound,
  Database,
  Monitor,
  Palette,
  BookOpen,
  Play,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Trash2,
  Upload,
  Volume2,
  X,
} from 'lucide-react'
import { useApp, Switch, Dialog } from './state'
import { playApprovalSound, requestNotificationPermission } from './notify'
import { CloudSettingsCard } from './cloud'
import { Accounts, Apps } from './connections'
import { Monitor as MonitorPage } from './monitor'
import { message, modes, modeLabel, rpc, type EventData, type Mode, type Row } from './api'
import { tr } from './i18n'
const getTaskTools = () => ({
  list_tasks: tr('List & filter tasks', 'Đọc & lọc danh sách việc'),
  add_task: tr('Add task', 'Thêm việc'),
  update_task: tr('Update task', 'Cập nhật việc'),
  delete_task: tr('Delete task', 'Xóa việc'),
})
const getFileTools = () => ({
  list_files: tr('List files', 'Liệt kê tệp'),
  read_file: tr('Read file content', 'Đọc nội dung'),
  read_skill: tr('Read built-in skill', 'Đọc kỹ năng tích hợp'),
  read_image: tr('Read image (multimodal)', 'Đọc ảnh (multimodal)'),
  search_files: tr('Search in folder', 'Tìm trong thư mục'),
  git_status: tr('View Git status', 'Xem trạng thái Git'),
  git_diff: tr('View Git diff', 'Xem thay đổi Git'),
  git_log: tr('View Git history', 'Xem lịch sử Git'),
  git_branch: tr('Create Git branch', 'Tạo nhánh Git'),
  git_commit: tr('Commit workspace changes', 'Commit thay đổi workspace'),
  edit_file: tr('Edit part of a file', 'Sửa một phần tệp'),
  write_file: tr('Write full file', 'Ghi toàn bộ tệp'),
  apply_patch: tr('Apply multi-file patch', 'Áp dụng bản vá nhiều tệp'),
  verify_changes: tr('Run verification command', 'Chạy lệnh kiểm chứng'),
  run_command: tr('Run shell command', 'Chạy lệnh hệ thống'),
})
const getWebTools = () => ({
  web_search: tr('Web search', 'Tìm kiếm web'),
  web_fetch: tr('Fetch web page', 'Đọc trang web'),
  browser_open: tr('Open URL (built-in browser)', 'Mở URL (built-in browser)'),
  browser_snapshot: tr('Snapshot browser DOM', 'Chụp DOM trình duyệt'),
  browser_click: tr('Click web element', 'Click phần tử web'),
  browser_type: tr('Type into web input', 'Nhập liệu web'),
  browser_press: tr('Press browser key', 'Nhấn phím trên trang'),
  browser_hover: tr('Hover on page', 'Di chuột trên trang'),
  browser_resize: tr('Resize viewport', 'Đổi kích thước khung nhìn'),
  browser_scroll: tr('Scroll web page', 'Cuộn trang web'),
  browser_eval: tr('Run JS in page', 'Chạy JS trong trang'),
  browser_screenshot: tr('Take web screenshot', 'Chụp ảnh màn hình web'),
  browser_back: tr('Go back in browser', 'Quay lại trang trước'),
  browser_close: tr('Close browser', 'Đóng trình duyệt'),
})
const getGraphTools = () => ({
  graph_overview: tr('Graph overview (Graphify)', 'Tổng quan đồ thị (Graphify)'),
  graph_query: tr('Query code graph', 'Truy vấn đồ thị mã'),
  graph_path: tr('Find dependency path', 'Tìm đường nối phụ thuộc'),
  graph_explain: tr('Explain code node', 'Giải thích nút mã nguồn'),
  graph_rebuild: tr('Rebuild code graph', 'Xây dựng lại đồ thị'),
})
const getMemoryTools = () => ({
  memory_save: tr('Save cross-session memory', 'Lưu bộ nhớ liên phiên'),
  memory_search: tr('Search cross-session memory', 'Tìm bộ nhớ liên phiên'),
  memory_delete: tr('Delete memory', 'Xóa bộ nhớ'),
  scratchpad_read: tr('Read Scratchpad', 'Đọc Scratchpad'),
  scratchpad_write: tr('Write Scratchpad', 'Ghi Scratchpad'),
  read_rules: tr('Read rule files (AGENTS.md)', 'Đọc tệp quy tắc (AGENTS.md)'),
  list_artifacts: tr('List artifacts', 'Danh sách Artifact'),
  read_artifact: tr('Read artifact by lines', 'Đọc Artifact theo dòng'),
  save_artifact: tr('Save new artifact', 'Lưu Artifact mới'),
})
const getJobTools = () => ({
  start_background_job: tr('Start background job', 'Khởi chạy job nền'),
  list_background_jobs: tr('List background jobs', 'Xem job nền'),
  read_background_job: tr('Read background job log', 'Đọc log job nền'),
  stop_background_job: tr('Stop background job', 'Dừng job nền'),
  schedule_create: tr('Create schedule', 'Tạo lịch chạy'),
  schedule_list: tr('List schedules', 'Xem lịch chạy'),
  schedule_toggle: tr('Toggle schedule', 'Bật/tắt lịch chạy'),
  schedule_delete: tr('Delete schedule', 'Xóa lịch chạy'),
})
const getPolicyOptions = (): [string, string, string][] => [
  ['ask', 'Ask for Approve', tr('Always ask before actions', 'Luôn hỏi trước mọi thao tác')],
  [
    'auto_review',
    'Auto Review',
    tr('Auto-approve safe work; ask on risky actions', 'Tự duyệt việc an toàn; hỏi khi rủi ro'),
  ],
  ['turbo', 'Turbo', tr('Auto-approve within the sandbox', 'Tự duyệt trong sandbox')],
]
function normalizedPolicy(val?: string): string {
  if (val === 'turbo') return 'turbo'
  if (val === 'auto_review' || val === 'auto_read' || val === 'auto_edit') return 'auto_review'
  return 'ask'
}
const getAgentTools = () => ({
  invoke_subagent: tr('Invoke single subagent', 'Gọi Subagent đơn'),
  parallel_subagents: tr('Run subagents in parallel', 'Gọi nhiều Subagent song song'),
  run_orchestrator: tr('Run Orchestrator workflow', 'Chạy bộ Orchestrator'),
})
export function Tools() {
  const { data, settings, popup, busy, job, run, stop, script, toast } = useApp()
  const { root, disabled = [] } = data.settings
  const { source, setSource, output, setOutput } = script
  const [turboConfirm, setTurboConfirm] = useState(false)
  const activePolicy = normalizedPolicy(data.settings.approvalPolicy)
  function choosePolicy(val: string) {
    if (val === 'turbo' && activePolicy !== 'turbo') {
      setTurboConfirm(true)
      return
    }
    void settings({ approvalPolicy: val })
  }
  function toggle(id: string) {
    settings({
      disabled: disabled.includes(id) ? disabled.filter((v: string) => v !== id) : [...disabled, id],
    })
  }
  function rows(group: Record<string, string>) {
    return Object.entries(group).map(([id, text]) => (
      <div key={id} className="row">
        <span className="grow">{text}</span>
        <code>{id}</code>
        <Switch title={text} on={!disabled.includes(id)} toggle={() => toggle(id)} />
      </div>
    ))
  }
  const policyOptions = getPolicyOptions()
  return (
    <div className="page">
      <h1>{tr('Tools', 'Công cụ')}</h1>

      <section className="rattle-card">
        <div className="flex">
          <h2>
            <ShieldCheck size={18} />
            {tr('Rattle Approval Policy', 'Chính sách duyệt Rattle')}
          </h2>
        </div>
        <div className="policy-grid">
          {policyOptions.map(([val, title, desc]) => {
            const active = activePolicy === val
            return (
              <button
                key={val}
                type="button"
                aria-pressed={active}
                className={'policy-option ' + (active ? 'on ' : '') + (val === 'turbo' ? 'turbo' : '')}
                onClick={() => choosePolicy(val)}
              >
                <strong>{title}</strong>
                <small>{desc}</small>
              </button>
            )
          })}
        </div>
      </section>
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
              onClick={async () => {
                await settings({ approvalPolicy: 'turbo' })
                setTurboConfirm(false)
                toast(tr('Turbo mode enabled', 'Đã bật chế độ Turbo'))
              }}
            >
              {tr('I understand the risk · Enable Turbo', 'Tôi hiểu rủi ro · Bật Turbo')}
            </button>
          </div>
        </Dialog>
      )}
      <div className="flex">
        <h2>
          {job ? <Mascot mini state={job.approval ? 'review' : 'tool'} /> : <CodeXml />}
          Code Mode
        </h2>
        <Switch
          title="Code Mode"
          on={!disabled.includes('code_mode')}
          toggle={() => toggle('code_mode')}
        />
      </div>

      <div className="editor">
        <textarea
          aria-label={tr('JavaScript code', 'Mã JavaScript')}
          readOnly={busy}
          spellCheck={false}
          rows={4}
          value={source}
          onChange={(e) => setSource(e.target.value)}
        />
        <div className="flex">
          <div className="grow" />
          {busy ? (
            <button className="secondary" onClick={stop}>
              <Square />
              {tr('Stop', 'Dừng')}
            </button>
          ) : (
            <button
              disabled={disabled.includes('code_mode') || !source.trim()}
              className="primary"
              onClick={async () => {
                setOutput(tr('Running…', 'Đang chạy…'))
                try {
                  await run({ script: source, mode: 'code' }, (ev) => {
                    if (ev.event === 'result') setOutput(JSON.stringify(ev.value, null, 2))
                  })
                } catch (e) {
                  setOutput((e as Error).name === 'AbortError' ? tr('Stopped.', 'Đã dừng.') : message(e))
                }
              }}
            >
              <Play />
              {tr('Run code', 'Chạy mã')}
            </button>
          )}
        </div>
      </div>
      {output && <pre className="output">{output}</pre>}
      <h3>
        <Bot size={17} /> Subagents
      </h3>
      <div className="flex route-actions">
        <button className="secondary" onClick={() => popup('delegate')}>
          {tr('Create subagent', 'Tạo subagent')}
        </button>
        <button className="secondary" onClick={() => popup('orchestrator')}>
          {tr('Orchestrator settings', 'Cài đặt Orchestrator')}
        </button>
      </div>
      {rows(getAgentTools())}
      <h3>{tr('Tasks', 'Công việc')}</h3>
      {rows(getTaskTools())}
      <h3>{tr('Files and shell', 'Thư mục và dòng lệnh')}</h3>
      <button className="row full" onClick={() => popup('folder')}>
        <FolderOpen />
        <span className="grow ellipsis">
          {root || tr('Select workspace folder', 'Chọn thư mục làm việc')}
        </span>
      </button>
      {rows(getFileTools())}
      <h3>{tr('Web & Built-in Browser', 'Web & Trình duyệt tích hợp')}</h3>
      {rows(getWebTools())}
      <h3>{tr('Code Graph (Graphify)', 'Đồ thị mã (Graphify)')}</h3>
      {rows(getGraphTools())}
      <h3>{tr('Memory, Rules & Artifacts', 'Bộ nhớ, Rules & Artifact')}</h3>
      {rows(getMemoryTools())}
      <h3>{tr('Background Jobs & Scheduler', 'Job nền & Lịch chạy')}</h3>
      {rows(getJobTools())}
    </div>
  )
}
export function FolderDialog() {
  const { data, setRoot: applyRoot, root: chosen, popup } = useApp()
  const [root, setRoot] = useState(chosen),
    [error, setError] = useState('')
  return (
    <Dialog title={tr('Workspace folder', 'Thư mục làm việc')} close={() => popup()}>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          try {
            await applyRoot(root.trim())
            popup()
          } catch (e) {
            setError(message(e))
          }
        }}
      >
        <label>
          {tr('Path', 'Đường dẫn')}
          <div className="actions">
            <input
              autoFocus
              value={root}
              onChange={(e) => setRoot(e.target.value)}
              placeholder="C:\Projects\MyApp"
            />
            <button
              title={tr('Browse folder', 'Duyệt thư mục')}
              type="button"
              className="secondary"
              onClick={async () => {
                const v = await rpc('folder')
                if (v) setRoot(v)
              }}
            >
              <FolderOpen />
            </button>
          </div>
        </label>
        {!!data.settings.recentRoots?.length && (
          <div className="results recent-roots">
            <small>{tr('Recent folders', 'Thư mục gần đây')}</small>
            {data.settings.recentRoots.map((p: string) => (
              <button key={p} type="button" onClick={() => setRoot(p)}>
                <FolderOpen />
                <span className="ellipsis">{p}</span>
              </button>
            ))}
          </div>
        )}

        {error && <p className="error">{error}</p>}
        <div className="flex">
          <button type="button" className="subtle" onClick={() => setRoot('')}>
            {tr('Clear', 'Bỏ chọn')}
          </button>
          <button className="primary">{tr('Save folder', 'Lưu thư mục')}</button>
        </div>
      </form>
    </Dialog>
  )
}
const getShortcuts = (): [string, string][] => [
  ['Ctrl I', tr('New chat', 'Chat mới')],
  ['Ctrl K', tr('Search', 'Tìm kiếm')],
  ['Ctrl J', tr('Add task', 'Thêm việc')],
  ['Ctrl B', tr('Toggle sidebar', 'Ẩn / hiện thanh bên')],
  ['Ctrl P / E', tr('Files panel', 'Bảng tệp')],
  ['Ctrl ,', tr('Settings', 'Cài đặt')],
  ['Ctrl /', tr('Shortcuts', 'Phím tắt')],
  ['Shift Enter', tr('New line', 'Xuống dòng')],
]

function SettingsPanelTitle({
  icon: Icon,
  title,
  desc,
}: {
  icon: ComponentType<{ size?: number }>
  title: string
  desc?: string
}) {
  return (
    <div className="settings-panel-head">
      <span className="settings-panel-icon">
        <Icon size={17} />
      </span>
      <div className="stack">
        <h2>{title}</h2>
        {desc && <p>{desc}</p>}
      </div>
    </div>
  )
}

function DraftInput({
  value,
  commit,
  live = false,
  normalize,
  ...props
}: {
  value: string | number
  commit: (raw: string) => void
  live?: boolean
  normalize?: (raw: string) => string
} & Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange'>) {
  const server = String(value)
  const [draft, setDraft] = useState(server)
  const previous = useRef(server)
  useEffect(() => {
    if (previous.current !== server) {
      previous.current = server
      setDraft(server)
    }
  }, [server])
  const flush = (raw: string) => {
    const next = normalize ? normalize(raw) : raw
    setDraft(next)
    if (next !== server) commit(next)
  }
  return (
    <input
      {...props}
      value={draft}
      onChange={(e) => {
        const next = e.target.value
        setDraft(next)
        if (live) {
          const normalized = normalize ? normalize(next) : next
          if (normalized !== server) commit(normalized)
        }
      }}
      onBlur={(e) => {
        flush(draft)
        props.onBlur?.(e)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') flush(draft)
        props.onKeyDown?.(e)
      }}
    />
  )
}

const sectionIds = [
  'account',
  'general',
  'personal',
  'models',
  'connections',
  'tools',
  'monitor',
  'agent',
  'data',
  'about',
] as const
type SettingsSection = (typeof sectionIds)[number]
const normalizeSection = (value?: string): SettingsSection =>
  sectionIds.includes(value as SettingsSection) ? (value as SettingsSection) : 'account'

export function Settings({ initial }: { initial?: string }) {
  const { data, blood, settings, popup, toast, nav, jobs, save, remove, setSettingsSection } = useApp()
  const cfg = data.settings
  const [text, setText] = useState(cfg.instructions || '')
  const [name, setName] = useState(cfg.name || '')
  const lspServersJson = JSON.stringify(Array.isArray(cfg.lspServers) ? cfg.lspServers : [], null, 2)
  const [lspServersText, setLspServersText] = useState(() => lspServersJson)
  const previousLsp = useRef(lspServersJson)
  useEffect(() => {
    if (previousLsp.current !== lspServersJson) {
      previousLsp.current = lspServersJson
      setLspServersText(lspServersJson)
    }
  }, [lspServersJson])
  const savedFields = useRef({ instructions: cfg.instructions || '', name: cfg.name || '' })
  useEffect(() => {
    const before = savedFields.current
    const after = { instructions: cfg.instructions || '', name: cfg.name || '' }
    setText((value: string) => (value === before.instructions ? after.instructions : value))
    setName((value: string) => (value === before.name ? after.name : value))
    savedFields.current = after
  }, [cfg.instructions, cfg.name])
  const [confirmArchiveAll, setConfirmArchiveAll] = useState(false)
  const [confirmPurgeArchived, setConfirmPurgeArchived] = useState(false)
  const [turboConfirm, setTurboConfirm] = useState(false)
  const [importing, setImporting] = useState(false)
  const [codexInfo, setCodexInfo] = useState<{
    available: boolean
    version: string
    source: string
    error?: string
  }>()
  const importInput = useRef<HTMLInputElement>(null)

  useEffect(() => {
    let active = true
    rpc('codex_info')
      .then((info) => {
        if (active) setCodexInfo(info)
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [])

  const apply = async (patch: EventData, feedback?: string) => {
    try {
      await settings(patch)
      if (feedback) toast(feedback)
    } catch (e) {
      toast(message(e))
    }
  }

  const [section, setSection] = useState<SettingsSection>(() => normalizeSection(initial))
  useEffect(() => {
    if (!initial) return
    const next = normalizeSection(initial)
    setSection(next)
    setSettingsSection(next)
  }, [initial, setSettingsSection])
  const groups: {
    id: SettingsSection
    label: string
    desc: string
    icon: ComponentType<{ size?: number }>
  }[] = [
    {
      id: 'account',
      label: tr('Account & sync', 'Tài khoản & đồng bộ'),
      desc: tr('Sign in to Codey and control cloud sync.', 'Đăng nhập Codey và điều khiển đồng bộ.'),
      icon: UserRound,
    },
    {
      id: 'general',
      label: tr('General', 'Chung'),
      desc: tr(
        'Language, appearance, layout and workspace defaults.',
        'Ngôn ngữ, giao diện, bố cục và mặc định làm việc.',
      ),
      icon: Monitor,
    },
    {
      id: 'personal',
      label: tr('Personalization', 'Cá nhân hóa'),
      desc: tr(
        'Display name, tone, custom instructions and motion.',
        'Tên hiển thị, phong cách, chỉ dẫn và chuyển động.',
      ),
      icon: Palette,
    },
    {
      id: 'models',
      label: tr('Models & accounts', 'Mô hình & tài khoản'),
      desc: tr(
        'Connect AI providers and manage your accounts.',
        'Kết nối nhà cung cấp AI và quản lý tài khoản.',
      ),
      icon: Cpu,
    },
    {
      id: 'connections',
      label: tr('Connections', 'Kết nối'),
      desc: tr('External apps and MCP servers.', 'Ứng dụng ngoài và máy chủ MCP.'),
      icon: Blocks,
    },
    {
      id: 'tools',
      label: tr('Tools & Code Mode', 'Công cụ & Code Mode'),
      desc: tr(
        'Control enabled tools and run JavaScript against them.',
        'Điều khiển công cụ đang bật và chạy JavaScript với chúng.',
      ),
      icon: SlidersHorizontal,
    },
    {
      id: 'monitor',
      label: tr('Monitor & usage', 'Giám sát & sử dụng'),
      desc: tr(
        'Usage, token savings, tool audit and scheduled jobs.',
        'Sử dụng, tiết kiệm token, kiểm toán công cụ và lịch chạy.',
      ),
      icon: Activity,
    },
    {
      id: 'agent',
      label: 'Agent',
      desc: tr(
        'Approval policy, context, verification and automation.',
        'Chính sách duyệt, ngữ cảnh, kiểm chứng và tự động hóa.',
      ),
      icon: Bot,
    },
    {
      id: 'data',
      label: tr('Data', 'Dữ liệu'),
      desc: tr('Backups, storage and chat cleanup.', 'Sao lưu, lưu trữ và dọn dẹp chat.'),
      icon: Database,
    },
    {
      id: 'about',
      label: tr('System', 'Hệ thống'),
      desc: tr(
        'Shortcuts, Codex CLI and runtime status.',
        'Phím tắt, Codex CLI và trạng thái hệ thống.',
      ),
      icon: Keyboard,
    },
  ]
  const activeGroup = groups.find((group) => group.id === section) || groups[0]
  const jumpTo = (id: string) => {
    const next = normalizeSection(id)
    setSection(next)
    setSettingsSection(next)
    document.querySelector('.settings-page')?.closest('.scroll')?.scrollTo({ top: 0 })
  }
  const saveLspServers = async () => {
    try {
      const parsed = JSON.parse(lspServersText || '[]')
      if (!Array.isArray(parsed)) {
        throw new Error(tr('Expected a JSON array of servers.', 'Cần một mảng JSON các server.'))
      }
      await apply({ lspServers: parsed }, tr('Saved language servers', 'Đã lưu language servers'))
    } catch (e) {
      toast(message(e))
    }
  }

  const activeThreads = data.threads.filter((t) => !t.archived)
  const archivedThreads = data.threads.filter((t) => t.archived)
  const openTasks = data.tasks.filter((t) => !t.done && !t.archived)
  const rounds = Number(cfg.agentRounds ?? 120)
  const maxTools = Number(cfg.agentTools ?? 400)
  const rememberDrafts = cfg.rememberDrafts !== false
  const notifyOnComplete = cfg.notifyOnComplete !== false
  const soundOnApproval = cfg.soundOnApproval !== false
  const notifyOnApproval = cfg.notifyOnApproval !== false

  async function exportBackup() {
    const threads: Row[] = []
    for (const t of data.threads) threads.push(t.unloaded ? await rpc('thread_get', { id: t.id }) : t)
    const payload = {
      version: '0.4.2.1',
      exportedAt: new Date().toISOString(),
      projects: data.projects.map(({ id, name }) => ({ id, name })),
      projectTasks: data.projectTasks,
      tasks: data.tasks,
      threads,
      settings: {
        name: cfg.name || '',
        instructions: cfg.instructions || '',
        uiLanguage: cfg.uiLanguage === 'vi' ? 'vi' : 'en',
        responseLanguage: cfg.responseLanguage || 'auto',
        tone: cfg.tone || 'balanced',
        defaultMode: cfg.defaultMode || 'agent',
        sendKey: cfg.sendKey || 'enter',
        fontScale: cfg.fontScale || 'normal',
        chatWidth: cfg.chatWidth || 'standard',
        theme: cfg.theme || 'dark',
        thinking: cfg.thinking || 'auto',
        expandToolLogs: !!cfg.expandToolLogs,
        autoPanel: !!cfg.autoPanel,
        notifyOnComplete,
        soundOnApproval,
        notifyOnApproval,
        approvalPolicy: cfg.approvalPolicy || 'ask',
        contextWindow: cfg.contextWindow ?? 0,
        contextCompactPercent: cfg.contextCompactPercent ?? 80,
        verifyTimeoutSecs: cfg.verifyTimeoutSecs ?? 180,
        verifyAutoFixAttempts: cfg.verifyAutoFixAttempts ?? 2,
        sessionTokenBudget: cfg.sessionTokenBudget ?? 0,
        sessionCostBudgetUsd: cfg.sessionCostBudgetUsd ?? 0,
        sessionTimeBudgetSecs: cfg.sessionTimeBudgetSecs ?? 0,
        chatTokenBudget: cfg.chatTokenBudget ?? 0,
        chatCostBudgetUsd: cfg.chatCostBudgetUsd ?? 0,
        projectTokenBudget: cfg.projectTokenBudget ?? 0,
        projectCostBudgetUsd: cfg.projectCostBudgetUsd ?? 0,
        rateLimitRpm: cfg.rateLimitRpm ?? 0,
        agentRounds: cfg.agentRounds ?? 120,
        agentTools: cfg.agentTools ?? 400,
        verificationLoop: cfg.verificationLoop !== false,
        defaultGraphify: cfg.defaultGraphify !== false,
        lspEnabled: cfg.lspEnabled === true,
        lspTimeoutMs: cfg.lspTimeoutMs ?? 4000,
        mcpDeferredTools: cfg.mcpDeferredTools || 'auto',
        mcpToolLimit: cfg.mcpToolLimit ?? 32,
        fallbackAccount: cfg.fallbackAccount || '',
        fallbackModel: cfg.fallbackModel || '',
      },
    }
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json' }),
    )
    const a = document.createElement('a')
    a.download = 'Codey-backup-' + new Date().toISOString().slice(0, 10) + '.json'
    a.href = url
    a.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
    toast(tr('Exported JSON backup', 'Đã xuất bản sao lưu JSON'))
  }

  async function importBackup(file: File | undefined) {
    if (!file) return
    setImporting(true)
    try {
      const parsed = JSON.parse(await file.text())
      if (!parsed || typeof parsed !== 'object')
        throw new Error(tr('Invalid backup file.', 'Tệp sao lưu không hợp lệ.'))
      const taskIds = new Set(data.tasks.map((t) => t.id))
      const threadIds = new Set(data.threads.map((t) => t.id))
      let addedTasks = 0,
        addedThreads = 0
      let missingFallback = false
      // Restoring a backup must never silently grant access to a local folder.
      const projectIds = new Set(data.projects.map((p) => p.id))
      if (Array.isArray(parsed.projects)) {
        for (const p of parsed.projects as Row[]) {
          if (!p?.id || typeof p.id !== 'string' || typeof p.name !== 'string' || projectIds.has(p.id))
            continue
          await save('projects', { id: p.id, name: p.name, root: '' })
          projectIds.add(p.id)
        }
      }
      if (Array.isArray(parsed.projectTasks)) {
        const owners = new Map(data.projectTasks.map((t) => [t.id, t.projectId]))
        const pending: Row[] = []
        // Insert all targets before restoring dependency edges, in any export order.
        for (const t of parsed.projectTasks as Row[]) {
          if (
            !t?.id ||
            typeof t.id !== 'string' ||
            typeof t.title !== 'string' ||
            !projectIds.has(t.projectId) ||
            owners.has(t.id)
          )
            continue
          await save('projectTasks', { ...t, dependsOn: [] })
          owners.set(t.id, t.projectId)
          if (Array.isArray(t.dependsOn) && t.dependsOn.length) pending.push(t)
          addedTasks++
        }
        for (const t of pending) {
          await save('projectTasks', {
            ...t,
            dependsOn: t.dependsOn.filter((id: string) => owners.get(id) === t.projectId),
          })
        }
      }
      if (Array.isArray(parsed.tasks)) {
        for (const t of parsed.tasks as Row[]) {
          if (t && typeof t.id === 'string' && typeof t.title === 'string' && !taskIds.has(t.id)) {
            taskIds.add(t.id)
            await save('tasks', t)
            addedTasks++
          }
        }
      }
      if (Array.isArray(parsed.threads)) {
        for (const th of parsed.threads as Row[]) {
          if (
            th &&
            typeof th.id === 'string' &&
            typeof th.title === 'string' &&
            Array.isArray(th.messages) &&
            !threadIds.has(th.id)
          ) {
            threadIds.add(th.id)
            await save('threads', {
              ...th,
              projectId: projectIds.has(th.projectId) ? th.projectId : '',
              root: '',
            })
            addedThreads++
          }
        }
      }
      if (parsed.settings && typeof parsed.settings === 'object') {
        const allow = [
          'name',
          'instructions',
          'uiLanguage',
          'responseLanguage',
          'tone',
          'defaultMode',
          'sendKey',
          'fontScale',
          'chatWidth',
          'theme',
          'thinking',
          'expandToolLogs',
          'autoPanel',
          'notifyOnComplete',
          'soundOnApproval',
          'notifyOnApproval',
          'approvalPolicy',
          'contextWindow',
          'contextCompactPercent',
          'verifyTimeoutSecs',
          'verifyAutoFixAttempts',
          'sessionTokenBudget',
          'sessionCostBudgetUsd',
          'sessionTimeBudgetSecs',
          'chatTokenBudget',
          'chatCostBudgetUsd',
          'projectTokenBudget',
          'projectCostBudgetUsd',
          'rateLimitRpm',
          'agentRounds',
          'agentTools',
          'verificationLoop',
          'defaultGraphify',
          'lspEnabled',
          'lspTimeoutMs',
          'mcpDeferredTools',
          'mcpToolLimit',
          'fallbackAccount',
          'fallbackModel',
        ]
        const numeric: Record<string, [number, number]> = {
          contextWindow: [0, 4_000_000],
          contextCompactPercent: [50, 95],
          verifyTimeoutSecs: [15, 600],
          verifyAutoFixAttempts: [0, 5],
          sessionTokenBudget: [0, 1e12],
          sessionCostBudgetUsd: [0, 1e6],
          sessionTimeBudgetSecs: [0, 86_400],
          chatTokenBudget: [0, 1e12],
          chatCostBudgetUsd: [0, 1e6],
          projectTokenBudget: [0, 1e12],
          projectCostBudgetUsd: [0, 1e6],
          rateLimitRpm: [0, 600],
          agentRounds: [1, 200],
          agentTools: [32, 1000],
          lspTimeoutMs: [500, 15000],
          mcpToolLimit: [1, 512],
        }
        const booleans = [
          'autoPanel',
          'notifyOnComplete',
          'expandToolLogs',
          'soundOnApproval',
          'notifyOnApproval',
          'verificationLoop',
          'defaultGraphify',
          'lspEnabled',
        ]
        const patch: EventData = {}
        for (const k of allow) {
          const v = parsed.settings[k]
          if (numeric[k]) {
            if (typeof v === 'number' && Number.isFinite(v) && v >= numeric[k][0] && v <= numeric[k][1])
              patch[k] = v
          } else if (booleans.includes(k)) {
            if (typeof v === 'boolean') patch[k] = v
          } else if (k === 'uiLanguage') {
            if (v === 'en' || v === 'vi') patch[k] = v
          } else if (k === 'approvalPolicy') {
            if (['ask', 'auto_review', 'turbo'].includes(v)) patch[k] = v
          } else if (k === 'mcpDeferredTools') {
            if (['auto', 'always', 'never'].includes(v)) patch[k] = v
          } else if (k === 'fallbackAccount') {
            if (typeof v === 'string' && (!v || /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i.test(v))) {
              patch[k] = v
              missingFallback = !!v && !data.accounts.some((a: Row) => a.id === v)
            }
          } else if (k === 'fallbackModel') {
            if (
              typeof v === 'string' &&
              new TextEncoder().encode(v).length <= 512 &&
              !/\p{Cc}/u.test(v) &&
              !v.trim().startsWith('-')
            )
              patch[k] = v
          } else if (typeof v === 'string' && (k !== 'defaultMode' || Object.hasOwn(modes, v))) {
            patch[k] = v.slice(0, k === 'instructions' ? 6000 : 32)
          }
        }
        if (Object.keys(patch).length) await settings(patch)
      }
      toast(
        tr(
          `Imported ${addedTasks} tasks and ${addedThreads} chats`,
          `Đã nhập ${addedTasks} việc và ${addedThreads} cuộc chat`,
        ) +
          (missingFallback
            ? tr(
                '. Select a fallback account on this device.',
                '. Hãy chọn lại tài khoản dự phòng trên thiết bị này.',
              )
            : ''),
      )
    } catch (e) {
      toast(message(e))
    } finally {
      setImporting(false)
    }
  }

  async function archiveAll() {
    let count = 0
    for (const t of activeThreads) {
      if (jobs.has(t.id)) continue
      await save('threads', { ...t, archived: true, pinned: false })
      count++
    }
    setConfirmArchiveAll(false)
    toast(tr(`Archived ${count} chats`, `Đã lưu trữ ${count} cuộc chat`))
  }

  async function purgeArchived() {
    let count = 0
    for (const t of archivedThreads) {
      if (jobs.has(t.id)) continue
      await remove('threads', t)
      count++
    }
    setConfirmPurgeArchived(false)
    toast(tr(`Deleted ${count} archived chats`, `Đã xóa ${count} cuộc chat đã lưu trữ`))
  }

  const policyOptions = getPolicyOptions()
  const shortcuts = getShortcuts()
  return (
    <div className="page settings-page">
      <div className="settings-head">
        <div>
          <h1>{tr('Settings', 'Cài đặt')}</h1>
          <p>
            {tr(
              'Configure Codey, AI providers, connections, tools and automation in one place.',
              'Quản lý Codey, nhà cung cấp AI, kết nối, công cụ và tự động hóa ở một nơi.',
            )}
          </p>
        </div>
        <button type="button" className="secondary settings-back" onClick={() => nav('chat')}>
          {tr('Back to chat', 'Quay lại chat')}
        </button>
      </div>

      <div className="preferences">
        <div
          role="navigation"
          className="settings-nav"
          aria-label={tr('Settings sections', 'Nhóm cài đặt')}
        >
          {groups.map((group) => {
            const Icon = group.icon
            return (
              <button
                type="button"
                key={group.id}
                aria-pressed={group.id === section}
                onClick={() => jumpTo(group.id)}
              >
                <Icon size={16} />
                {group.label}
              </button>
            )
          })}
          <button onClick={() => nav('guide')}>
            <BookOpen size={16} />
            {tr('Guide', 'Hướng dẫn')}
          </button>
        </div>
        <div className="settings-content" data-section={section}>
          {section === 'account' && (
            <div className="settings-panel settings-account-panel">
              <SettingsPanelTitle
                icon={UserRound}
                title={tr('Account & sync', 'Tài khoản & đồng bộ')}
                desc={activeGroup.desc}
              />
              <CloudSettingsCard />
            </div>
          )}
          {section === 'models' && (
            <div className="settings-panel settings-embed">
              <Accounts />
            </div>
          )}
          {section === 'connections' && (
            <div className="settings-panel settings-embed">
              <Apps />
            </div>
          )}
          {section === 'tools' && (
            <div className="settings-panel settings-embed">
              <Tools />
            </div>
          )}
          {section === 'monitor' && (
            <div className="settings-panel settings-embed">
              <MonitorPage />
            </div>
          )}
          {section === 'general' && (
            <section id="settings-general" className="settings-card">
              <SettingsPanelTitle
                icon={activeGroup.icon}
                title={tr('General & appearance', 'Chung & giao diện')}
                desc={activeGroup.desc}
              />
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('App language', 'Ngôn ngữ ứng dụng')}</strong>
                </div>
                <select
                  aria-label={tr('App language', 'Ngôn ngữ ứng dụng')}
                  value={cfg.uiLanguage === 'vi' ? 'vi' : 'en'}
                  onChange={(e) =>
                    void apply(
                      { uiLanguage: e.target.value },
                      e.target.value === 'vi' ? 'Đã chuyển sang Tiếng Việt' : 'Switched to English',
                    )
                  }
                >
                  <option value="en">English</option>
                  <option value="vi">Tiếng Việt</option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Theme', 'Giao diện')}</strong>
                </div>
                <select
                  aria-label={tr('Theme', 'Giao diện')}
                  value={cfg.theme || 'dark'}
                  onChange={(e) =>
                    apply({ theme: e.target.value }, tr('Theme updated', 'Đã cập nhật giao diện'))
                  }
                >
                  <option value="dark">{tr('Dark', 'Tối')}</option>
                  <option value="light">{tr('Light', 'Sáng')}</option>
                  <option value="system">{tr('System', 'Theo hệ thống')}</option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('AI response language', 'Ngôn ngữ trả lời của AI')}</strong>
                </div>
                <select
                  aria-label={tr('AI response language', 'Ngôn ngữ trả lời của AI')}
                  value={cfg.responseLanguage || 'auto'}
                  onChange={(e) => apply({ responseLanguage: e.target.value })}
                >
                  <option value="auto">{tr('Auto', 'Tự động')}</option>
                  <option value="en">English</option>
                  <option value="vi">Tiếng Việt</option>
                  <option value="zh">中文</option>
                  <option value="ja">日本語</option>
                  <option value="ko">한국어</option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Default mode for new chats', 'Chế độ mặc định cho chat mới')}</strong>
                </div>
                <select
                  aria-label={tr('Default mode for new chats', 'Chế độ mặc định cho chat mới')}
                  value={cfg.defaultMode || 'agent'}
                  onChange={(e) => apply({ defaultMode: e.target.value as Mode })}
                >
                  {(Object.keys(modes) as Mode[]).map((m) => (
                    <option key={m} value={m}>
                      {modeLabel(m)}
                    </option>
                  ))}
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Send shortcut', 'Phím gửi tin nhắn')}</strong>
                </div>
                <select
                  aria-label={tr('Send shortcut', 'Phím gửi tin nhắn')}
                  value={cfg.sendKey || 'enter'}
                  onChange={(e) => apply({ sendKey: e.target.value })}
                >
                  <option value="enter">
                    {tr('Enter sends · Shift+Enter new line', 'Enter gửi · Shift+Enter xuống dòng')}
                  </option>
                  <option value="ctrlEnter">
                    {tr('Ctrl+Enter sends · Enter new line', 'Ctrl+Enter gửi · Enter xuống dòng')}
                  </option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Interface font size', 'Cỡ chữ giao diện')}</strong>
                </div>
                <select
                  aria-label={tr('Interface font size', 'Cỡ chữ giao diện')}
                  value={cfg.fontScale || 'normal'}
                  onChange={(e) =>
                    apply({ fontScale: e.target.value }, tr('Font size updated', 'Đã cập nhật cỡ chữ'))
                  }
                >
                  <option value="compact">{tr('Compact (13px)', 'Nhỏ gọn (13px)')}</option>
                  <option value="normal">{tr('Standard (14px)', 'Tiêu chuẩn (14px)')}</option>
                  <option value="large">{tr('Large (15.5px)', 'Lớn (15.5px)')}</option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Chat width', 'Độ rộng khung chat')}</strong>
                </div>
                <select
                  aria-label={tr('Chat width', 'Độ rộng khung chat')}
                  value={cfg.chatWidth || 'standard'}
                  onChange={(e) =>
                    apply(
                      { chatWidth: e.target.value },
                      tr('Chat width updated', 'Đã cập nhật độ rộng chat'),
                    )
                  }
                >
                  <option value="standard">{tr('Standard (744px)', 'Tiêu chuẩn (744px)')}</option>
                  <option value="wide">{tr('Wide (960px)', 'Rộng (960px)')}</option>
                </select>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Default workspace folder', 'Thư mục làm việc mặc định')}</strong>
                  <small className="ellipsis">
                    {cfg.root || tr('No folder selected', 'Chưa chọn thư mục')}
                  </small>
                </div>
                <button type="button" className="secondary" onClick={() => popup('folder')}>
                  <FolderOpen size={15} />
                  {tr('Change folder', 'Đổi thư mục')}
                </button>
              </div>
            </section>
          )}

          {section === 'personal' && (
            <section id="settings-personal" className="settings-card">
              <SettingsPanelTitle
                icon={activeGroup.icon}
                title={tr('Personalization', 'Cá nhân hóa')}
                desc={activeGroup.desc}
              />
              <form
                className="settings"
                onSubmit={async (e) => {
                  e.preventDefault()
                  await apply(
                    { instructions: text, name: name.trim() },
                    tr('Saved profile and instructions', 'Đã lưu hồ sơ và chỉ dẫn'),
                  )
                }}
              >
                <label>
                  {tr('Display name', 'Tên hiển thị')}
                  <input
                    maxLength={32}
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder={tr('User', 'Người dùng')}
                  />
                </label>
                <div className="setting-row compact">
                  <div className="stack grow">
                    <strong>{tr('Response style', 'Phong cách trả lời')}</strong>
                  </div>
                  <select
                    aria-label={tr('Response style', 'Phong cách trả lời')}
                    value={cfg.tone || 'balanced'}
                    onChange={(e) => apply({ tone: e.target.value })}
                  >
                    <option value="balanced">{tr('Balanced', 'Cân bằng')}</option>
                    <option value="concise">{tr('Concise', 'Ngắn gọn')}</option>
                    <option value="technical">{tr('Technical', 'Kỹ thuật chuyên sâu')}</option>
                    <option value="friendly">{tr('Friendly', 'Thân thiện')}</option>
                  </select>
                </div>
                <label>
                  <div className="flex">
                    <span>{tr('Custom AI instructions', 'Chỉ dẫn tùy chỉnh cho AI')}</span>
                    <small>{text.length} / 6000</small>
                  </div>
                  <textarea
                    maxLength={6000}
                    value={text}
                    rows={5}
                    onChange={(e) => setText(e.target.value)}
                    placeholder={tr(
                      'e.g. Answer concisely, prefer Rust and TypeScript, always include test commands…',
                      'Ví dụ: trả lời ngắn bằng tiếng Việt, ưu tiên Rust và TypeScript, luôn kèm lệnh kiểm thử…',
                    )}
                  />
                </label>
                <div className="end">
                  <button className="primary">
                    <Check />
                    {tr('Save changes', 'Lưu thay đổi')}
                  </button>
                </div>
              </form>
              <ThinkingSettings />
            </section>
          )}

          {section === 'agent' && (
            <section id="settings-agent" className="settings-card">
              <SettingsPanelTitle
                icon={activeGroup.icon}
                title={tr('Agent & automation', 'Agent & tự động hóa')}
                desc={activeGroup.desc}
              />
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Approval policy (Rattle)', 'Chính sách duyệt tự động (Rattle)')}</strong>
                </div>
                <select
                  aria-label={tr('Approval policy', 'Chính sách duyệt tự động')}
                  value={normalizedPolicy(cfg.approvalPolicy)}
                  onChange={(e) => {
                    if (e.target.value === 'turbo' && normalizedPolicy(cfg.approvalPolicy) !== 'turbo') {
                      setTurboConfirm(true)
                    } else {
                      void apply({ approvalPolicy: e.target.value })
                    }
                  }}
                >
                  {policyOptions.map(([val, title]) => (
                    <option key={val} value={val}>
                      {title}
                    </option>
                  ))}
                </select>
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
                  <div className="end">
                    <button type="button" className="secondary" onClick={() => setTurboConfirm(false)}>
                      {tr('Cancel', 'Hủy')}
                    </button>
                    <button
                      type="button"
                      className="primary delete"
                      onClick={() => {
                        setTurboConfirm(false)
                        void apply(
                          { approvalPolicy: 'turbo' },
                          tr('Turbo mode enabled', 'Đã bật chế độ Turbo'),
                        )
                      }}
                    >
                      {tr('I understand the risk · Enable Turbo', 'Tôi hiểu rủi ro · Bật Turbo')}
                    </button>
                  </div>
                </Dialog>
              )}
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Enable Graphify by default', 'Áp dụng Graphify mặc định')}</strong>
                </div>
                <Switch
                  title={tr('Enable Graphify by default', 'Áp dụng Graphify mặc định')}
                  on={cfg.defaultGraphify !== false}
                  toggle={() => void apply({ defaultGraphify: cfg.defaultGraphify === false })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>Verification Loop</strong>
                </div>
                <Switch
                  title="Verification Loop"
                  on={cfg.verificationLoop !== false}
                  toggle={() => void apply({ verificationLoop: cfg.verificationLoop === false })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Default verify command', 'Lệnh kiểm chứng mặc định')}</strong>
                </div>
                <DraftInput
                  aria-label={tr('Verify command', 'Lệnh kiểm chứng')}
                  placeholder={tr('Auto-detect', 'Tự phát hiện')}
                  value={cfg.verifyCommand || ''}
                  commit={(raw) => void apply({ verifyCommand: raw })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Context window (tokens, 0 = auto)', 'Ngữ cảnh tối đa (token, 0 = tự động)')}
                  </strong>
                </div>
                <DraftInput
                  type="number"
                  min={0}
                  step={1000}
                  style={{ width: 110 }}
                  aria-label={tr('Context window tokens', 'Token ngữ cảnh tối đa')}
                  title={tr(
                    'Older turns are auto-compacted near 80% of this window',
                    'Các lượt cũ được tự nén gần 80% ngân sách này',
                  )}
                  value={cfg.contextWindow ?? 0}
                  normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                  commit={(raw) => void apply({ contextWindow: Number(raw) })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Auto-compact threshold (%)', 'Ngưỡng tự nén ngữ cảnh (%)')}</strong>
                </div>
                <DraftInput
                  type="number"
                  min={50}
                  max={95}
                  step={1}
                  style={{ width: 70 }}
                  aria-label={tr('Auto-compact threshold', 'Ngưỡng tự nén')}
                  value={cfg.contextCompactPercent ?? 80}
                  normalize={(raw) => String(Math.max(50, Math.min(95, Number(raw) || 80)))}
                  commit={(raw) => void apply({ contextCompactPercent: Number(raw) })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Verify command timeout (s)', 'Thời gian chờ lệnh kiểm chứng (giây)')}
                  </strong>
                </div>
                <DraftInput
                  type="number"
                  min={15}
                  max={600}
                  step={15}
                  style={{ width: 78 }}
                  aria-label={tr('Verify timeout seconds', 'Thời gian chờ kiểm chứng')}
                  value={cfg.verifyTimeoutSecs ?? 180}
                  normalize={(raw) => String(Math.max(15, Math.min(600, Number(raw) || 180)))}
                  commit={(raw) => void apply({ verifyTimeoutSecs: Number(raw) })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Auto-fix attempts after verify fails', 'Số lần tự sửa sau khi kiểm chứng lỗi')}
                  </strong>
                </div>
                <DraftInput
                  type="number"
                  min={0}
                  max={5}
                  step={1}
                  style={{ width: 70 }}
                  aria-label={tr('Auto-fix attempts', 'Số lần tự sửa')}
                  value={cfg.verifyAutoFixAttempts ?? 2}
                  normalize={(raw) => String(Math.max(0, Math.min(5, Number(raw) || 0)))}
                  commit={(raw) => void apply({ verifyAutoFixAttempts: Number(raw) })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr(
                      'Per-chat cumulative budget (0 = unlimited)',
                      'Ngân sách cộng dồn theo chat (0 = không giới hạn)',
                    )}
                  </strong>
                </div>
                <div className="actions">
                  <DraftInput
                    type="number"
                    min={0}
                    step={5000}
                    style={{ width: 92 }}
                    aria-label={tr('Chat token budget', 'Ngân sách token theo chat')}
                    title={tr('Total tokens per chat', 'Tổng token cho một chat')}
                    value={cfg.chatTokenBudget ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ chatTokenBudget: Number(raw) })}
                  />
                  <DraftInput
                    type="number"
                    min={0}
                    step={0.25}
                    style={{ width: 70 }}
                    aria-label={tr('Chat USD budget', 'Ngân sách USD theo chat')}
                    title={tr('Total USD per chat', 'Tổng USD cho một chat')}
                    value={cfg.chatCostBudgetUsd ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ chatCostBudgetUsd: Number(raw) })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr(
                      'Per-project cumulative budget (0 = unlimited)',
                      'Ngân sách cộng dồn theo dự án (0 = không giới hạn)',
                    )}
                  </strong>
                </div>
                <div className="actions">
                  <DraftInput
                    type="number"
                    min={0}
                    step={5000}
                    style={{ width: 92 }}
                    aria-label={tr('Project token budget', 'Ngân sách token theo dự án')}
                    title={tr('Total tokens per project', 'Tổng token cho một dự án')}
                    value={cfg.projectTokenBudget ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ projectTokenBudget: Number(raw) })}
                  />
                  <DraftInput
                    type="number"
                    min={0}
                    step={0.25}
                    style={{ width: 70 }}
                    aria-label={tr('Project USD budget', 'Ngân sách USD theo dự án')}
                    title={tr('Total USD per project', 'Tổng USD cho một dự án')}
                    value={cfg.projectCostBudgetUsd ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ projectCostBudgetUsd: Number(raw) })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('MCP tool discovery', 'Khám phá công cụ MCP')}</strong>
                  <small>
                    {tr(
                      'Large MCP catalogs are deferred behind search/call helpers to save context. Auto defers above the limit.',
                      'Danh mục MCP lớn được ẩn sau công cụ tìm/gọi để tiết kiệm ngữ cảnh. Chế độ Tự động áp dụng khi vượt giới hạn.',
                    )}
                  </small>
                </div>
                <div className="actions">
                  <select
                    aria-label={tr('MCP tool discovery mode', 'Chế độ khám phá công cụ MCP')}
                    value={cfg.mcpDeferredTools === true ? 'auto' : cfg.mcpDeferredTools || 'auto'}
                    onChange={(e) => void apply({ mcpDeferredTools: e.target.value })}
                  >
                    <option value="auto">{tr('Auto', 'Tự động')}</option>
                    <option value="always">{tr('Always defer', 'Luôn ẩn')}</option>
                    <option value="never">{tr('Never defer', 'Không ẩn')}</option>
                  </select>
                  <DraftInput
                    type="number"
                    min={1}
                    max={512}
                    style={{ width: 70 }}
                    aria-label={tr('MCP deferred tool limit', 'Giới hạn công cụ MCP')}
                    value={cfg.mcpToolLimit ?? 32}
                    normalize={(raw) => String(Math.max(1, Math.min(512, Number(raw) || 32)))}
                    commit={(raw) => void apply({ mcpToolLimit: Number(raw) })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Fallback model on rate limit', 'Mô hình dự phòng khi bị giới hạn')}
                  </strong>
                  <small>
                    {tr(
                      'Switch account/model once when the primary provider returns 429 or quota errors.',
                      'Chuyển tài khoản/mô hình một lần khi nhà cung cấp chính trả 429 hoặc hết hạn mức.',
                    )}
                  </small>
                </div>
                <div className="actions">
                  <select
                    aria-label={tr('Fallback account', 'Tài khoản dự phòng')}
                    value={cfg.fallbackAccount || ''}
                    onChange={(e) => void apply({ fallbackAccount: e.target.value })}
                  >
                    <option value="">{tr('None', 'Không dùng')}</option>
                    {data.accounts.map((a: Row) => (
                      <option key={a.id} value={a.id}>
                        {a.name || `${a.provider} · ${a.model || ''}`}
                      </option>
                    ))}
                  </select>
                  <DraftInput
                    aria-label={tr('Fallback model', 'Mô hình dự phòng')}
                    placeholder={tr('Account default', 'Mặc định của tài khoản')}
                    value={cfg.fallbackModel || ''}
                    commit={(raw) => void apply({ fallbackModel: raw })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Saved allow rules', 'Quy tắc luôn cho phép')}</strong>
                  <small>
                    {tr(
                      'Local commands and file paths you marked Always allow. External app writes and MCP still require approval.',
                      'Lệnh cục bộ và đường dẫn tệp bạn đã chọn Luôn cho phép. Ghi ứng dụng ngoài và MCP vẫn cần duyệt.',
                    )}
                  </small>
                </div>
              </div>
              {Array.isArray(cfg.approvalRules) && cfg.approvalRules.length ? (
                cfg.approvalRules.map((rule: Row, index: number) => (
                  <div className="setting-row" key={rule.tool + ':' + rule.match}>
                    <div className="stack grow">
                      <code>{rule.tool}</code>
                      <small>{rule.match}</small>
                    </div>
                    <button
                      type="button"
                      className="icon"
                      title={tr('Remove rule', 'Xóa quy tắc')}
                      onClick={() =>
                        void apply({
                          approvalRules: cfg.approvalRules.filter((_: Row, i: number) => i !== index),
                        })
                      }
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                ))
              ) : (
                <div className="setting-row">
                  <small className="muted">{tr('No saved rules yet.', 'Chưa có quy tắc nào.')}</small>
                </div>
              )}
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Session budget (0 = unlimited)', 'Ngân sách phiên (0 = không giới hạn)')}
                  </strong>
                </div>
                <div className="actions">
                  <DraftInput
                    type="number"
                    min={0}
                    step={5000}
                    style={{ width: 92 }}
                    aria-label={tr('Token budget', 'Ngân sách token')}
                    title={tr('Max tokens per run', 'Token tối đa / lượt')}
                    value={cfg.sessionTokenBudget ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ sessionTokenBudget: Number(raw) })}
                  />
                  <DraftInput
                    type="number"
                    min={0}
                    step={0.25}
                    style={{ width: 70 }}
                    aria-label={tr('USD budget', 'Ngân sách USD')}
                    title={tr('Max USD per run', 'USD tối đa / lượt')}
                    value={cfg.sessionCostBudgetUsd ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ sessionCostBudgetUsd: Number(raw) })}
                  />
                  <DraftInput
                    type="number"
                    min={0}
                    step={60}
                    style={{ width: 70 }}
                    aria-label={tr('Time budget (seconds)', 'Ngân sách thời gian (giây)')}
                    title={tr('Max seconds per run', 'Giây tối đa / lượt')}
                    value={cfg.sessionTimeBudgetSecs ?? 0}
                    normalize={(raw) => String(Math.max(0, Number(raw) || 0))}
                    commit={(raw) => void apply({ sessionTimeBudgetSecs: Number(raw) })}
                  />
                  <DraftInput
                    type="number"
                    min={0}
                    max={600}
                    style={{ width: 62 }}
                    aria-label={tr('RPM limit', 'Giới hạn RPM')}
                    title={tr('Calls per minute', 'Lượt gọi / phút')}
                    value={cfg.rateLimitRpm || 0}
                    normalize={(raw) => String(Math.max(0, Math.min(600, Number(raw) || 0)))}
                    commit={(raw) => void apply({ rateLimitRpm: Number(raw) })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Search endpoint (optional SearXNG)', 'Endpoint tìm kiếm (SearXNG tùy chọn)')}
                  </strong>
                </div>
                <DraftInput
                  aria-label={tr('Search endpoint', 'Endpoint tìm kiếm')}
                  placeholder="https://searx.example/search"
                  value={cfg.searchEndpoint || ''}
                  commit={(raw) => void apply({ searchEndpoint: raw })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Auto-load project rules', 'Tự đọc quy tắc dự án')}</strong>
                </div>
                <Switch
                  title={tr('Auto-load project rules', 'Tự đọc quy tắc dự án')}
                  on={cfg.loadProjectRules !== false}
                  toggle={() => void apply({ loadProjectRules: cfg.loadProjectRules === false })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr(
                      'Soft round limit before asking to extend',
                      'Số vòng mềm trước khi hỏi xin thêm',
                    )}
                  </strong>
                </div>
                <div className="range-control">
                  <DraftInput
                    type="range"
                    aria-label={tr('Max model rounds', 'Số vòng mô hình tối đa')}
                    min={1}
                    max={200}
                    value={rounds}
                    live
                    normalize={(raw) => String(Number(raw))}
                    commit={(raw) => void apply({ agentRounds: Number(raw) })}
                  />
                  <code>{rounds}</code>
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Safety cap against loops (tool calls)', 'Trần an toàn chống treo (tool calls)')}
                  </strong>
                </div>
                <div className="range-control">
                  <DraftInput
                    type="range"
                    aria-label={tr('Max tool calls', 'Số lần gọi công cụ tối đa')}
                    min={32}
                    max={1000}
                    step={8}
                    value={maxTools}
                    live
                    normalize={(raw) => String(Number(raw))}
                    commit={(raw) => void apply({ agentTools: Number(raw) })}
                  />
                  <code>{maxTools}</code>
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Auto-expand tool logs', 'Tự mở rộng nhật ký công cụ')}</strong>
                </div>
                <Switch
                  title={tr('Auto-expand tool logs', 'Tự mở rộng nhật ký công cụ')}
                  on={!!cfg.expandToolLogs}
                  toggle={() => void apply({ expandToolLogs: !cfg.expandToolLogs })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr(
                      'Auto-open files panel for workspace chats',
                      'Tự mở bảng tệp khi vào chat có thư mục',
                    )}
                  </strong>
                </div>
                <Switch
                  title={tr('Auto-open files panel', 'Tự mở bảng tệp')}
                  on={!!cfg.autoPanel}
                  toggle={() => void apply({ autoPanel: !cfg.autoPanel })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Sound on approval request', 'Âm thanh khi có yêu cầu duyệt')}</strong>
                </div>
                <div className="actions">
                  <button
                    type="button"
                    className="secondary"
                    title={tr('Preview notification sound', 'Nghe thử âm thông báo')}
                    onClick={() => playApprovalSound(true)}
                  >
                    <Volume2 size={14} />
                    {tr('Test', 'Thử')}
                  </button>
                  <Switch
                    title={tr('Sound on approval request', 'Âm thanh khi có yêu cầu duyệt')}
                    on={soundOnApproval}
                    toggle={() => void apply({ soundOnApproval: !soundOnApproval })}
                  />
                </div>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Desktop notification on approval', 'Thông báo hệ thống khi cần duyệt')}
                  </strong>
                </div>
                <Switch
                  title={tr('Desktop notification on approval', 'Thông báo hệ thống khi cần duyệt')}
                  on={notifyOnApproval}
                  toggle={() => {
                    const next = !notifyOnApproval
                    if (next) requestNotificationPermission(true)
                    void apply({ notifyOnApproval: next })
                  }}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Notify when background run finishes', 'Thông báo khi phiên chạy nền hoàn tất')}
                  </strong>
                </div>
                <Switch
                  title={tr(
                    'Notify when background run finishes',
                    'Thông báo khi phiên chạy nền hoàn tất',
                  )}
                  on={notifyOnComplete}
                  toggle={() => void apply({ notifyOnComplete: !notifyOnComplete })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('LSP diagnostics after edits', 'Chẩn đoán LSP sau khi sửa tệp')}</strong>
                  <small>
                    {tr(
                      'Auto-detect installed language servers and attach diagnostics to edit results.',
                      'Tự phát hiện language server đã cài và đính chẩn đoán vào kết quả sửa tệp.',
                    )}
                  </small>
                </div>
                <Switch
                  title={tr('LSP diagnostics after edits', 'Chẩn đoán LSP sau khi sửa tệp')}
                  on={cfg.lspEnabled === true}
                  toggle={() => void apply({ lspEnabled: cfg.lspEnabled !== true })}
                />
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('LSP diagnostic timeout (ms)', 'Thời gian chờ chẩn đoán LSP (ms)')}
                  </strong>
                </div>
                <DraftInput
                  type="number"
                  min={500}
                  max={15000}
                  step={500}
                  style={{ width: 92 }}
                  aria-label={tr('LSP diagnostic timeout', 'Thời gian chờ chẩn đoán LSP')}
                  value={cfg.lspTimeoutMs ?? 4000}
                  normalize={(raw) => String(Math.max(500, Math.min(15000, Number(raw) || 4000)))}
                  commit={(raw) => void apply({ lspTimeoutMs: Number(raw) })}
                />
              </div>
              <details className="settings-advanced">
                <summary>
                  {tr('Custom language servers (JSON)', 'Language server tùy chỉnh (JSON)')}
                </summary>
                <textarea
                  spellCheck={false}
                  value={lspServersText}
                  onChange={(e) => setLspServersText(e.target.value)}
                />
                <div className="actions">
                  <button type="button" className="secondary" onClick={() => void saveLspServers()}>
                    {tr('Save servers', 'Lưu servers')}
                  </button>
                </div>
              </details>
              <div className="actions setting-shortcuts">
                <button type="button" className="secondary" onClick={() => jumpTo('tools')}>
                  <SlidersHorizontal size={15} />
                  {tr('Tools & Code Mode', 'Công cụ & Code Mode')}
                </button>
                <button type="button" className="secondary" onClick={() => jumpTo('models')}>
                  <Cpu size={15} />
                  {tr('Models & Accounts', 'Mô hình & Tài khoản')}
                </button>
              </div>
            </section>
          )}

          {section === 'data' && (
            <section id="settings-data" className="settings-card">
              <SettingsPanelTitle
                icon={activeGroup.icon}
                title={tr('Data & privacy', 'Dữ liệu & quyền riêng tư')}
                desc={activeGroup.desc}
              />
              <div className="setting-row">
                <div className="stack grow">
                  <strong>
                    {tr('Save drafts and queue locally', 'Lưu bản nháp và hàng đợi trên máy')}
                  </strong>
                </div>
                <Switch
                  title={tr('Save drafts and queue', 'Lưu bản nháp và hàng đợi')}
                  on={rememberDrafts}
                  toggle={() =>
                    void apply(
                      { rememberDrafts: !rememberDrafts },
                      rememberDrafts
                        ? tr('Disabled draft saving', 'Đã tắt lưu bản nháp')
                        : tr('Enabled draft saving', 'Đã bật lưu bản nháp'),
                    )
                  }
                />
              </div>
              <div className="stat-grid">
                <div>
                  <strong>{activeThreads.length}</strong>
                  <small>{tr('Active chats', 'Chat đang mở')}</small>
                </div>
                <div>
                  <strong>{archivedThreads.length}</strong>
                  <small>{tr('Archived', 'Đã lưu trữ')}</small>
                </div>
                <div>
                  <strong>{openTasks.length}</strong>
                  <small>{tr('Open tasks', 'Việc chưa xong')}</small>
                </div>
                <div>
                  <strong>{data.accounts.length}</strong>
                  <small>{tr('AI accounts', 'Tài khoản AI')}</small>
                </div>
                <div>
                  <strong>{data.apps.length}</strong>
                  <small>{tr('Connections', 'Kết nối ngoài')}</small>
                </div>
              </div>

              <div className="path-row">
                <code className="path">{data.home}</code>
                <button
                  type="button"
                  className="secondary"
                  onClick={() => {
                    void navigator.clipboard.writeText(data.home)
                    toast(tr('Copied data folder path', 'Đã sao chép đường dẫn dữ liệu'))
                  }}
                >
                  <Copy size={14} />
                  {tr('Copy', 'Sao chép')}
                </button>
              </div>
              <input
                ref={importInput}
                hidden
                type="file"
                accept="application/json,.json"
                onChange={(e) => {
                  void importBackup(e.target.files?.[0])
                  e.target.value = ''
                }}
              />
              <div className="actions setting-shortcuts">
                <button type="button" className="secondary" onClick={exportBackup}>
                  <Download size={15} />
                  {tr('Export data (JSON)', 'Xuất dữ liệu (JSON)')}
                </button>
                <button
                  type="button"
                  className="secondary"
                  disabled={importing}
                  onClick={() => importInput.current?.click()}
                >
                  <Upload size={15} />
                  {importing ? tr('Importing…', 'Đang nhập…') : tr('Import backup', 'Nhập bản sao lưu')}
                </button>
                <button type="button" className="secondary" onClick={() => popup('archive')}>
                  <Archive size={15} />
                  {tr('Archived chats', 'Chat đã lưu trữ')} ({archivedThreads.length})
                </button>
              </div>
              <div className="danger-zone">
                {confirmArchiveAll ? (
                  <div className="confirm-bar">
                    <span>
                      {tr(
                        `Archive all ${activeThreads.length} active chats?`,
                        `Lưu trữ tất cả ${activeThreads.length} cuộc chat đang mở?`,
                      )}
                    </span>
                    <div className="actions">
                      <button className="secondary" onClick={() => setConfirmArchiveAll(false)}>
                        {tr('Cancel', 'Hủy')}
                      </button>
                      <button className="primary" onClick={archiveAll}>
                        {tr('Confirm', 'Xác nhận')}
                      </button>
                    </div>
                  </div>
                ) : (
                  <button
                    type="button"
                    className="secondary"
                    disabled={!activeThreads.length}
                    onClick={() => setConfirmArchiveAll(true)}
                  >
                    <Archive size={15} />
                    {tr('Archive all chats', 'Lưu trữ tất cả chat')}
                  </button>
                )}
                {confirmPurgeArchived ? (
                  <div className="confirm-bar">
                    <span>
                      {tr(
                        `Permanently delete ${archivedThreads.length} archived chats?`,
                        `Xóa vĩnh viễn ${archivedThreads.length} cuộc chat đã lưu trữ?`,
                      )}
                    </span>
                    <div className="actions">
                      <button className="secondary" onClick={() => setConfirmPurgeArchived(false)}>
                        {tr('Cancel', 'Hủy')}
                      </button>
                      <button className="delete primary" onClick={purgeArchived}>
                        {tr('Delete permanently', 'Xóa vĩnh viễn')}
                      </button>
                    </div>
                  </div>
                ) : (
                  <button
                    type="button"
                    className="secondary"
                    disabled={!archivedThreads.length}
                    onClick={() => setConfirmPurgeArchived(true)}
                  >
                    <Trash2 size={15} />
                    {tr('Delete archived chats', 'Xóa chat đã lưu trữ')}
                  </button>
                )}
              </div>
            </section>
          )}

          {section === 'about' && (
            <section id="settings-about" className="settings-card">
              <SettingsPanelTitle
                icon={activeGroup.icon}
                title={tr('Shortcuts & system', 'Phím tắt & hệ thống')}
                desc={activeGroup.desc}
              />
              <div className="shortcut-grid">
                {shortcuts.map(([key, label]) => (
                  <div className="shortcut-item" key={key}>
                    <span>{label}</span>
                    <kbd>{key}</kbd>
                  </div>
                ))}
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>Codex CLI (ChatGPT Login)</strong>
                  <small>
                    {codexInfo
                      ? codexInfo.available
                        ? `${tr('Ready', 'Sẵn sàng')} · ${codexInfo.version} (${codexInfo.source})`
                        : codexInfo.error ||
                          tr('Not detected on this machine', 'Chưa phát hiện trên máy')
                      : tr('Checking…', 'Đang kiểm tra…')}
                  </small>
                </div>
                {codexInfo?.available ? (
                  <span className="status-pill ok">
                    <CheckCircle2 size={14} />
                    {tr('Installed', 'Đã cài')}
                  </span>
                ) : codexInfo ? (
                  <button
                    type="button"
                    className="secondary"
                    onClick={() =>
                      void rpc('open_link', { url: 'https://developers.openai.com/codex/cli/' }).catch(
                        (e) => toast(message(e)),
                      )
                    }
                  >
                    <ExternalLink size={14} />
                    {tr('Install Codex CLI', 'Cài Codex CLI')}
                  </button>
                ) : null}
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>{tr('Ranking & context engine', 'Xếp hạng & ngữ cảnh')}</strong>
                </div>
                <span className="status-pill ok">
                  <CheckCircle2 size={14} />
                  {blood.wasm ? 'Blood WASM' : tr('JS fallback', 'JS dự phòng')}
                </span>
              </div>
              <div className="setting-row">
                <div className="stack grow">
                  <strong>Codey Desktop 0.4.2.1</strong>
                </div>
                <button type="button" className="subtle" onClick={() => popup('keys')}>
                  <Keyboard size={15} />
                  {tr('Shortcut sheet', 'Bảng phím tắt')}
                </button>
              </div>
            </section>
          )}
        </div>
      </div>
    </div>
  )
}
export function InputRequest({
  ev,
  answer,
  cancel,
}: {
  ev: EventData
  answer: (value: EventData) => void
  cancel: () => void
}) {
  const requests = (ev.requests || {}) as Record<string, Row>
  const keys = Object.keys(requests)
  const [values, setValues] = useState<Record<string, any>>(() =>
    Object.fromEntries(
      keys.map((key) => {
        const schema = requests[key]?.schema || {}
        return [key, schema.type === 'boolean' ? false : (schema.default ?? '')]
      }),
    ),
  )
  const [error, setError] = useState('')
  function submit(e: FormEvent) {
    e.preventDefault()
    const out: EventData = {}
    for (const key of keys) {
      const schema = requests[key]?.schema || {}
      const raw = values[key]
      if (schema.type === 'boolean') out[key] = raw === true
      else if (schema.type === 'integer' || schema.type === 'number') {
        if (raw === '' || raw === null || raw === undefined) {
          setError(tr('Fill in every requested value.', 'Hãy nhập đủ các giá trị được yêu cầu.'))
          return
        }
        const n = Number(raw)
        if (!Number.isFinite(n) || (schema.type === 'integer' && !Number.isInteger(n))) {
          setError(tr('Enter a valid number.', 'Hãy nhập số hợp lệ.'))
          return
        }
        out[key] = n
      } else if (Array.isArray(schema.enum) && schema.enum.length) {
        if (!schema.enum.includes(raw)) {
          setError(tr('Choose one of the listed values.', 'Hãy chọn một giá trị trong danh sách.'))
          return
        }
        out[key] = raw
      } else if (schema.type === 'object' || schema.type === 'array') {
        try {
          out[key] = JSON.parse(String(raw || ''))
        } catch {
          setError(tr('Enter valid JSON for this field.', 'Hãy nhập JSON hợp lệ cho trường này.'))
          return
        }
      } else out[key] = String(raw ?? '')
    }
    setError('')
    answer(out)
  }
  return (
    <dialog
      open
      className="approval-dock input-request"
      aria-label={tr('Input required', 'Cần thêm thông tin')}
    >
      <form onSubmit={submit}>
        <div className="approval-head">
          <Mascot mini state="review" />
          <strong className="ellipsis">
            {ev.name} · {tr('Input required', 'Cần thêm thông tin')}
          </strong>
          <div className="grow" />
          <button type="button" className="icon" title={tr('Cancel', 'Hủy')} onClick={cancel}>
            <X size={15} />
          </button>
        </div>
        <div className="approval-body log">
          {keys.map((key) => {
            const request = requests[key] || {}
            const schema = request.schema || {}
            const label = request.message || key
            const value = values[key]
            const update = (next: any) => setValues((prev) => ({ ...prev, [key]: next }))
            return (
              <label key={key} className={schema.type === 'boolean' ? 'check-row' : 'stack'}>
                <strong>{label}</strong>
                {schema.type === 'boolean' ? (
                  <input
                    type="checkbox"
                    checked={value === true}
                    onChange={(e) => update(e.target.checked)}
                  />
                ) : Array.isArray(schema.enum) && schema.enum.length ? (
                  <select value={value} onChange={(e) => update(e.target.value)}>
                    {schema.enum.map((option: any) => (
                      <option key={String(option)} value={option}>
                        {String(option)}
                      </option>
                    ))}
                  </select>
                ) : schema.type === 'object' || schema.type === 'array' ? (
                  <textarea
                    rows={4}
                    value={value}
                    placeholder={tr('JSON value', 'Giá trị JSON')}
                    onChange={(e) => update(e.target.value)}
                  />
                ) : (
                  <input
                    type={schema.type === 'integer' || schema.type === 'number' ? 'number' : 'text'}
                    value={value ?? ''}
                    onChange={(e) => update(e.target.value)}
                  />
                )}
                {request.description && <small>{request.description}</small>}
              </label>
            )
          })}
          {error && <div className="error">{error}</div>}
        </div>
        <div className="approval-foot">
          <button type="button" className="subtle" disabled={ev.answering} onClick={cancel}>
            {tr('Cancel', 'Hủy')}
          </button>
          <div className="grow" />
          <button type="submit" className="primary" disabled={ev.answering}>
            {tr('Send answers', 'Gửi câu trả lời')}
          </button>
        </div>
      </form>
    </dialog>
  )
}
export function Approval({
  ev,
  answer,
  defer,
}: {
  ev: EventData
  answer: (v: boolean) => void
  defer: () => void
}) {
  const { job, current, data, toast, put } = useApp()
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !document.querySelector('dialog[open]:not(.approval-dock)')) {
        defer()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [defer])
  const agent =
    ev.subagent &&
    data.threads
      .find((t) => t.id === current)
      ?.messages.at(-1)
      ?.subagents?.find((a: Row) => a.id === ev.subagent)
  const extra =
    ['run_command', 'verify_changes', 'start_background_job'].includes(ev.name) &&
    (ev.args?.network === true || !!ev.args?.sdk_path)
  const isBudgetExt = ev.name === 'extend_budget'
  const patchPaths =
    ev.name === 'apply_patch'
      ? String(ev.args?.patch || '')
          .split('\n')
          .map((line) => line.trim())
          .flatMap((line) =>
            ['*** Add File:', '*** Update File:', '*** Delete File:', '*** Move to:']
              .filter((prefix) => line.startsWith(prefix))
              .map((prefix) => line.slice(prefix.length).trim().replace(/\\/g, '/')),
          )
      : []
  const patchRule = (() => {
    if (!patchPaths.length) return ''
    if (patchPaths.length === 1) return patchPaths[0]
    const shared = patchPaths[0].split('/').slice(0, -1)
    for (const path of patchPaths.slice(1)) {
      const parts = path.split('/').slice(0, -1)
      let index = 0
      while (index < shared.length && index < parts.length && shared[index] === parts[index]) index++
      shared.length = index
    }
    return shared.concat('**').join('/')
  })()
  const rulePattern =
    !isBudgetExt && ['run_command', 'verify_changes'].includes(ev.name)
      ? String(ev.args?.command || '').trim()
      : ['write_file', 'edit_file'].includes(ev.name)
        ? String(ev.args?.path || '').replace(/\\/g, '/')
        : ev.name === 'apply_patch'
          ? patchRule
          : ''
  const canAlways = !!rulePattern && !extra && !isBudgetExt
  const title = isBudgetExt
    ? tr('Grant extra budget?', 'Cấp thêm ngân sách?')
    : tr('Approve action', 'Duyệt thao tác')
  return (
    <dialog open className="approval-dock" aria-label={title}>
      <div className="approval-head">
        <Mascot mini state="review" />
        <strong className="ellipsis">
          {isBudgetExt ? tr('Extend session budget', 'Mở rộng ngân sách phiên') : ev.name}
        </strong>
        {agent && <span className="approval-badge">{agent.name}</span>}
        {(job?.approvals.length || 0) > 1 && (
          <span className="approval-badge count-badge">
            {job!.approvals.length} {tr('pending', 'chờ duyệt')}
          </span>
        )}
        <div className="grow" />
        <button type="button" className="icon" title={tr('Collapse', 'Thu gọn')} onClick={defer}>
          <X size={15} />
        </button>
      </div>
      <div className="approval-body log">
        {extra && (
          <div className="access-request">
            <strong>{tr('Extra access for this command only', 'Quyền bổ sung chỉ cho lệnh này')}</strong>
            {ev.args.network === true && (
              <p className="warning">
                {tr(
                  'Internet access lets this command send data outside your device.',
                  'Kết nối Internet cho phép lệnh gửi dữ liệu ra ngoài thiết bị.',
                )}
              </p>
            )}
            {ev.args.sdk_path && (
              <p>
                {tr('Read and run files in ', 'Đọc và chạy tệp trong ')}
                <code>{ev.args.sdk_path}</code>
              </p>
            )}
            <p>
              {tr('Reason from agent', 'Lý do agent đưa ra')} · {ev.args.justification}
            </p>
            <pre>{ev.args.command}</pre>
          </div>
        )}
        {ev.reason && <p className="warning">{ev.reason}</p>}
        {ev.target && <pre>{JSON.stringify(ev.target, null, 2)}</pre>}
        {ev.root && ev.root !== '.' && <small>{ev.root}</small>}
        {extra ? (
          <details>
            <summary>{tr('All arguments', 'Tất cả tham số')}</summary>
            <pre>{JSON.stringify(ev.args, null, 2)}</pre>
          </details>
        ) : ev.name === 'apply_patch' && ev.before?.files ? (
          <div className="patch-preview">
            {ev.before.files.map((file: Row, index: number) => (
              <div className="patch-file" key={file.path || index}>
                <div className="patch-file-head">
                  <strong className="ellipsis">{file.path}</strong>
                  <small>
                    {file.deleted
                      ? tr('Delete', 'Xóa')
                      : file.exists
                        ? tr('Update', 'Sửa')
                        : tr('Add', 'Tạo mới')}
                  </small>
                </div>
                <Diff
                  value={{
                    ...file,
                    before: file.before || '',
                    after: file.after || '',
                  }}
                />
              </div>
            ))}
          </div>
        ) : (ev.name === 'write_file' || ev.name === 'edit_file') && ev.before ? (
          <Diff
            value={{
              ...ev.before,
              before: ev.before.content,
              after: ev.args.content ?? ev.before.after,
            }}
          />
        ) : (
          <>
            <h4>
              {isBudgetExt ? tr('Budget details', 'Chi tiết ngân sách') : tr('Arguments', 'Tham số')}
            </h4>
            <pre>{JSON.stringify(ev.args, null, 2)}</pre>
          </>
        )}
      </div>
      <div className="approval-foot">
        <button type="button" className="subtle" onClick={defer}>
          {tr('Later', 'Để sau')}
        </button>
        <div className="grow" />
        <button
          type="button"
          className="secondary"
          disabled={ev.answering}
          onClick={() => answer(false)}
        >
          {isBudgetExt ? tr('Stop & Save checkpoint', 'Dừng & Lưu checkpoint') : tr('Deny', 'Từ chối')}
        </button>
        {canAlways && (
          <button
            type="button"
            className="secondary"
            disabled={ev.answering}
            title={tr('Always allow: ', 'Luôn cho phép: ') + rulePattern}
            onClick={async () => {
              try {
                const updated = await rpc('allow_rule', { tool: ev.name, match: rulePattern })
                put('settings', updated)
                toast(tr('Saved allow rule', 'Đã lưu quy tắc cho phép'))
                answer(true)
              } catch (e) {
                toast(message(e))
              }
            }}
          >
            {tr('Always allow', 'Luôn cho phép')}
          </button>
        )}
        <button type="button" className="primary" disabled={ev.answering} onClick={() => answer(true)}>
          {isBudgetExt
            ? tr('Grant +50% budget', 'Cấp thêm +50% ngân sách')
            : tr('Allow once', 'Cho phép một lần')}
        </button>
      </div>
    </dialog>
  )
}
export function Guide() {
  const { nav, compose, popup } = useApp()
  return (
    <div className="page guide">
      <h1>{tr('Getting started with Codey', 'Bắt đầu với Codey')}</h1>
      <p>
        {tr(
          'Chat, plan, and track tasks in one place. You can start immediately using local commands.',
          'Chat, lập kế hoạch và theo dõi công việc cùng một nơi. Bạn có thể bắt đầu ngay bằng lệnh cục bộ.',
        )}
      </p>
      <h3>{tr('Work offline', 'Làm việc ngoại tuyến')}</h3>
      <p>
        {tr('Type ', 'Nhập ')}
        <code>/today</code>
        {tr(' to list pending tasks or ', ' để xem việc đang chờ hoặc ')}
        <code>/todo</code>
        {tr(
          ' followed by a task title. End with “tomorrow” to set the due date.',
          ' kèm tên việc. Đặt “ngày mai” ở cuối để đổi hạn.',
        )}
      </p>
      <button className="secondary" onClick={() => compose('/today', 'agent')}>
        {tr("View today's tasks", 'Xem việc hôm nay')}
      </button>
      <h3>{tr('Chat with AI', 'Trò chuyện với AI')}</h3>
      <p>
        {tr(
          'Add ChatGPT via Codex CLI, use an API key, or connect Ollama for local models. Switch accounts right from the chat bar. Switching providers within the same conversation sends recent context to the new provider.',
          'Thêm tài khoản ChatGPT qua Codex CLI, dùng khóa API hoặc chọn Ollama để chạy mô hình ngay trên máy. Đổi tài khoản ở thanh chat. Đổi nhà cung cấp trong cùng cuộc trò chuyện sẽ gửi cả ngữ cảnh gần đây tới nhà cung cấp mới.',
        )}
      </p>
      <button className="secondary" onClick={() => nav('accounts')}>
        {tr('Connect models', 'Kết nối mô hình')}
      </button>
      <h3>{tr('Delegate to Agent', 'Giao việc cho Agent')}</h3>
      <p>
        {tr(
          'Choose Plan to generate a checklist and turn items into tasks. Agent mode proposes file edits with diffs for approval. Use Code Mode to chain tools with JavaScript.',
          'Chọn Lập kế hoạch để tạo checklist và chuyển thành việc. Chế độ Agent có thể đề xuất thay đổi kèm nội dung để duyệt. Dùng Code Mode để kết hợp nhiều công cụ bằng JavaScript.',
        )}
      </p>
      <div className="actions">
        <button className="secondary" onClick={() => popup('folder')}>
          {tr('Select folder', 'Chọn thư mục')}
        </button>
        <button className="secondary" onClick={() => nav('tools')}>
          {tr('Try Code Mode', 'Thử Code Mode')}
        </button>
      </div>
    </div>
  )
}
