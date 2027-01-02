import { RoutingDialog } from './routing'
import type { Routing } from './runs'
import { useState, useEffect, useRef, useCallback } from 'react'
import { createRoot } from 'react-dom/client'
import {
  SquarePen,
  Search,
  SlidersHorizontal,
  Settings2,
  Folder,
  FolderOpen,
  PanelLeft,
  ChevronDown,
  MessageSquare,
  Ellipsis,
  Archive,
  PanelRight,
  LoaderCircle,
  CircleDot,
  ArrowUpRight,
  PlugZap,
  Keyboard,
  Plus,
  HardDrive,
  Cpu,
  Settings,
  SquareCheckBig,
  X,
} from 'lucide-react'
import {
  type Data,
  type Row,
  type Page,
  type EventData,
  type Mode,
  type Kind,
  uid,
  localDay,
  newTask,
  message,
  isLocalCommand,
  replace,
  rpc,
  dirName,
} from './api'
import { Context, Dialog, type BloodEngine, type Popup, useApp } from './state'
import { setUiLang, tr, uiLocale } from './i18n'
import { AccountDialog, AppInfo, ConnectDialog } from './connections'
import { CloudAuthDialog, CloudAvatar } from './cloud'
import { Guide, Approval, InputRequest, FolderDialog, Settings as SettingsPage } from './tools'
import { TaskPage, TaskDialog, tagColor } from './tasks'
import { Composer, Thread, Today } from './chat'
import { ProjectDialog, ProjectList, ProjectChats } from './projects'
import { BrandMark } from './brand'
import '@fontsource-variable/inter/wght.css'
import './style.css'
import './harness.css'
import './workspace.css'
import './dock.css'
import { useRuns, serialized, envelope, scriptJob, type Attachment } from './runs'
import { unlockAudio, playApprovalSound, requestNotificationPermission, notifyDesktop } from './notify'
import { ChatOptions, ArchiveDialog, ShortcutDialog, Queue, Panel, RunStrip } from './panels'

const pageViews = {
  tasks: TaskPage,
  accounts: () => <SettingsPage initial="models" />,
  apps: () => <SettingsPage initial="connections" />,
  tools: () => <SettingsPage initial="tools" />,
  monitor: () => <SettingsPage initial="monitor" />,
  settings: () => <SettingsPage initial="account" />,
  guide: Guide,
}
const priorityPath = '/priority.js'
const blood: BloodEngine = await import(/* @vite-ignore */ priorityPath).then((m) => m.loadBlood())
const rank = blood.rank_task
function Sidebar({ current, collapse }: { current: string; collapse: () => void }) {
  const { data, cloud, syncing, syncError, nav, page, popup, tag, jobs, unread, project } = useApp()
  const [fold, setFold] = useState<Record<string, boolean>>({})
  const groupToggle = (name: string) => (
    <button
      className="group-toggle"
      aria-expanded={!fold[name]}
      onClick={() => setFold({ ...fold, [name]: !fold[name] })}
    >
      {name}
      <ChevronDown size={13} />
    </button>
  )
  const groups = [
    [tr('Pinned', 'Đã ghim'), data.threads.filter((t) => !t.projectId && t.pinned && !t.archived)],
    [tr('Recent', 'Gần đây'), data.threads.filter((t) => !t.projectId && !t.pinned && !t.archived)],
  ] as [string, Row[]][]
  const tags = Array.from(new Set(data.tasks.map((t) => t.tag).filter(Boolean))).sort((a, b) =>
    a.localeCompare(b, uiLocale()),
  )
  const open = data.tasks.filter((t) => !t.done && !t.archived).length
  return (
    <aside>
      <div className="brand-row">
        <button className="brand" onClick={() => nav('chat')}>
          <BrandMark />
          Codey
        </button>
        <button className="icon" title={tr('Collapse sidebar', 'Thu gọn thanh bên')} onClick={collapse}>
          <PanelLeft />
        </button>
      </div>
      <nav>
        <button
          className={'new-chat ' + (page === 'chat' && !current ? 'selected' : '')}
          onClick={() => nav('chat')}
        >
          <SquarePen />
          {tr('New chat', 'Chat mới')}
          <kbd>Ctrl I</kbd>
        </button>
        <button onClick={() => popup('search')}>
          <Search />
          {tr('Search', 'Tìm kiếm')}
          <kbd>Ctrl K</kbd>
        </button>
        <button
          className={page === 'tasks' && !project && !tag ? 'selected' : ''}
          onClick={() => nav('tasks', '', '')}
        >
          <SquareCheckBig />
          {tr('Tasks', 'Việc cần làm')}
          {!project && open > 0 && <span className="number">{open}</span>}
        </button>
      </nav>
      <div className="side-scroll">
        <ProjectList />
        {!!tags.length && (
          <>
            <div className="side-title">
              {groupToggle(tr('Tags', 'Nhãn'))}
              <button
                className="icon"
                title={tr('Add tagged task', 'Thêm việc có nhãn')}
                onClick={() => popup('task', newTask())}
              >
                <Plus />
              </button>
            </div>
            <nav hidden={fold[tr('Tags', 'Nhãn')]}>
              {tags.map((s) => (
                <button key={s} className={tag === s ? 'selected' : ''} onClick={() => nav('tasks', s)}>
                  <Folder style={{ color: tagColor(s), fill: tagColor(s) + '1a' }} />
                  <span className="ellipsis">{s}</span>
                </button>
              ))}
            </nav>
          </>
        )}

        {groups.map(([name, rows], index) =>
          (index === 1 && data.threads.length) || rows.length ? (
            <section key={name}>
              <div className="side-title">
                {groupToggle(name)}
                {index === 1 && (
                  <button
                    className="icon"
                    title={tr('Archived chats', 'Chat đã lưu trữ')}
                    onClick={() => popup('archive')}
                  >
                    <Archive />
                  </button>
                )}
              </div>
              <nav hidden={fold[name]} className="recents">
                {rows.map((t) => (
                  <div className={'recent ' + (t.id === current ? 'selected' : '')} key={t.id}>
                    <button onClick={() => nav('chat', t.id)} title={t.title}>
                      {jobs.get(t.id)?.approval ? (
                        <CircleDot className="warning" />
                      ) : jobs.has(t.id) ? (
                        <LoaderCircle className="spin accent" />
                      ) : unread.has(t.id) ? (
                        <CircleDot className="accent" />
                      ) : (
                        <MessageSquare />
                      )}
                      <span className="ellipsis">{t.title}</span>
                    </button>
                    <button
                      title={tr('Chat options', 'Tùy chọn chat')}
                      className="icon"
                      onClick={() => popup('thread', t)}
                    >
                      <Ellipsis />
                    </button>
                  </div>
                ))}
              </nav>
            </section>
          ) : null,
        )}
      </div>
      <button
        className={
          'profile ' +
          (['settings', 'accounts', 'apps', 'tools', 'monitor'].includes(page) ? 'selected' : '')
        }
        title={tr('Settings', 'Cài đặt')}
        onClick={() => nav('settings')}
      >
        {cloud ? (
          <CloudAvatar cloud={cloud} fallback={data.settings.name} size={30} />
        ) : (
          <span className="avatar">{data.settings.name?.charAt(0).toUpperCase() || <HardDrive />}</span>
        )}
        <span className="stack grow">
          <strong className="ellipsis">
            {cloud?.displayName ||
              data.settings.name ||
              cloud?.email ||
              tr('My Computer', 'Máy của tôi')}
          </strong>
          <small>
            <i className={cloud ? (syncing ? 'syncing' : syncError ? 'warn' : '') : ''} />
            {cloud
              ? syncing
                ? tr('Syncing…', 'Đang đồng bộ…')
                : syncError
                  ? tr('Offline · Pending sync', 'Ngoại tuyến · Chờ đồng bộ')
                  : !cloud.syncTasks && !cloud.syncSettings
                    ? tr('Local storage', 'Lưu cục bộ')
                    : cloud.lastSync
                      ? tr('Synced', 'Đã đồng bộ')
                      : tr('Pending sync', 'Chờ đồng bộ')
              : tr('Local storage', 'Lưu cục bộ')}
          </small>
        </span>
        <Settings />
      </button>
    </aside>
  )
}
function SearchDialog({ context = false }: { context?: boolean }) {
  const { data, blood, nav, popup, compose, mode, toast } = useApp()
  const [q, setQ] = useState('')
  const [idx, setIdx] = useState(0)
  const query = q.trim().toLocaleLowerCase()
  const [hits, setHits] = useState<string[]>([])
  useEffect(() => {
    setHits([])
    if (context || !query) return
    let active = true
    const timer = window.setTimeout(() => {
      void rpc('thread_search', { query })
        .then((ids) => {
          if (active) setHits(ids)
        })
        .catch((e) => {
          if (active) toast(message(e))
        })
    }, 180)
    return () => {
      active = false
      window.clearTimeout(timer)
    }
  }, [query, context, toast])
  const match = (s: string) => s.toLocaleLowerCase().includes(query)
  const rankText = (text: string) => {
    if (!query) return 0
    const lower = text.toLocaleLowerCase()
    const pos = lower.indexOf(query)
    if (pos < 0) return 0
    const exact = lower === query ? 1 : 0
    const prefix = pos === 0 ? 1 : 0
    const boundary = pos === 0 || /[\s/_.-]/.test(lower[pos - 1]) ? 1 : 0
    return blood.score_match(query.length, lower.length, exact, prefix, boundary, pos)
  }
  const tasks = data.tasks
    .filter((t) => match(t.title + ' ' + t.note + ' ' + t.tag))
    .sort((a, b) => rankText(b.title) - rankText(a.title))
  const threads = context
    ? []
    : data.threads
        .filter(
          (t) =>
            match(t.title) ||
            (t.unloaded ? hits.includes(t.id) : t.messages.some((m: Row) => match(m.content || ''))),
        )
        .sort((a, b) => rankText(b.title) - rankText(a.title))
  const quickActions = context
    ? []
    : [
        { id: 'act-new', label: tr('New chat', 'Chat mới'), icon: SquarePen, run: () => nav('chat') },
        {
          id: 'act-task',
          label: tr('Add task', 'Thêm việc mới'),
          icon: Plus,
          run: () => popup('task', newTask()),
        },
        {
          id: 'act-models',
          label: tr('Models & Login with ChatGPT', 'Mô hình & Login with ChatGPT'),
          icon: Cpu,
          run: () => nav('accounts'),
        },
        {
          id: 'act-settings',
          label: tr('Settings', 'Cài đặt'),
          icon: Settings,
          run: () => nav('settings'),
        },
        {
          id: 'act-cloud',
          label: tr('Codey account & sync', 'Tài khoản Codey & đồng bộ'),
          icon: HardDrive,
          run: () => (data.cloud || !data.cloudConfigured ? nav('settings') : popup('cloud')),
        },
        {
          id: 'act-tools',
          label: tr('Tools & Code Mode', 'Công cụ & Code Mode'),
          icon: SlidersHorizontal,
          run: () => nav('tools'),
        },
        {
          id: 'act-folder',
          label: tr('Change workspace folder', 'Đổi thư mục làm việc'),
          icon: FolderOpen,
          run: () => popup('folder'),
        },
        {
          id: 'act-keys',
          label: tr('Keyboard shortcuts', 'Phím tắt'),
          icon: Keyboard,
          run: () => popup('keys'),
        },
      ].filter((a) => !query || match(a.label))

  const allItems: { key: string; run: () => void }[] = [
    ...quickActions.map((a) => ({ key: a.id, run: a.run })),
    ...tasks.map((t) => ({
      key: 't-' + t.id,
      run: () =>
        context
          ? compose(tr('Task', 'Công việc') + ' · ' + t.title + '\n' + (t.note || '') + '\n', mode)
          : popup('task', t),
    })),
    ...threads.map((t) => ({ key: 'th-' + t.id, run: () => nav('chat', t.id) })),
  ]
  const active = allItems.length ? Math.min(idx, allItems.length - 1) : -1
  let cursor = 0

  return (
    <Dialog
      title={context ? tr('Attach task', 'Đính kèm công việc') : tr('Search', 'Tìm kiếm')}
      close={() => popup()}
    >
      <input
        type="search"
        autoFocus
        placeholder={
          context
            ? tr('Enter task title…', 'Nhập tên việc…')
            : tr('Search tasks, chats, or commands…', 'Tìm công việc, đoạn chat hoặc lệnh…')
        }
        value={q}
        onChange={(e) => {
          setQ(e.target.value)
          setIdx(0)
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.preventDefault()
            popup()
          } else if (e.key === 'ArrowDown' && allItems.length) {
            e.preventDefault()
            setIdx((active + 1) % allItems.length)
          } else if (e.key === 'ArrowUp' && allItems.length) {
            e.preventDefault()
            setIdx((active - 1 + allItems.length) % allItems.length)
          } else if (e.key === 'Enter' && active >= 0) {
            e.preventDefault()
            allItems[active].run()
          }
        }}
      />
      <div className="log results">
        {!!quickActions.length && (
          <>
            <div className="search-section-label">{tr('Quick actions', 'Lệnh nhanh')}</div>
            {quickActions.map((a) => {
              const mine = cursor++
              const Icon = a.icon
              return (
                <button
                  key={a.id}
                  className={mine === active ? 'active-row' : ''}
                  onMouseEnter={() => setIdx(mine)}
                  onClick={a.run}
                >
                  <Icon />
                  <span className="ellipsis">{a.label}</span>
                </button>
              )
            })}
          </>
        )}
        {!!tasks.length && !context && (
          <div className="search-section-label">{tr('Tasks', 'Việc cần làm')}</div>
        )}
        {tasks.map((t) => {
          const mine = cursor++
          return (
            <button
              key={t.id}
              className={mine === active ? 'active-row' : ''}
              onMouseEnter={() => setIdx(mine)}
              onClick={() =>
                context
                  ? compose(
                      tr('Task', 'Công việc') + ' · ' + t.title + '\n' + (t.note || '') + '\n',
                      mode,
                    )
                  : popup('task', t)
              }
            >
              <SquareCheckBig />
              <span className="ellipsis">{t.title}</span>
            </button>
          )
        })}
        {!!threads.length && (
          <div className="search-section-label">{tr('Conversations', 'Cuộc trò chuyện')}</div>
        )}
        {threads.map((t) => {
          const mine = cursor++
          return (
            <button
              key={t.id}
              className={mine === active ? 'active-row' : ''}
              onMouseEnter={() => setIdx(mine)}
              onClick={() => nav('chat', t.id)}
            >
              <MessageSquare />
              <span className="ellipsis">{t.title}</span>
            </button>
          )
        })}
        {!allItems.length && <p>{tr('No results found.', 'Không tìm thấy kết quả.')}</p>}
      </div>
    </Dialog>
  )
}
function Modal({ value }: { value: Popup }) {
  const { type, item, extra } = value
  const { popup, remove, data, jobs } = useApp()
  switch (type) {
    case 'delegate':
    case 'orchestrator':
      return <RoutingDialog delegate={type === 'delegate'} />
    case 'project':
      return <ProjectDialog item={item} />
    case 'thread':
      return <ChatOptions item={data.threads.find((t) => t.id === item!.id) ?? item!} />
    case 'archive':
      return <ArchiveDialog />
    case 'keys':
      return <ShortcutDialog />
    case 'task':
      return <TaskDialog item={item!} />
    case 'search':
    case 'context':
      return <SearchDialog context={type === 'context'} />
    case 'folder':
      return <FolderDialog />
    case 'account':
      return <AccountDialog item={item} initial={extra} />
    case 'cloud':
      return <CloudAuthDialog initial={extra} />
    case 'app':
      return <ConnectDialog type={extra!} />
    case 'issues':
      return <AppInfo item={item!} />
    case 'delete':
      return (
        <Dialog
          title={
            extra === 'apps' ? tr('Disconnect', 'Gỡ kết nối') : tr('Confirm delete', 'Xác nhận xóa')
          }
          close={() => popup()}
        >
          <p>
            {tr(
              `This will remove “${item!.title || item!.name}” from Codey. This action cannot be undone.`,
              `Bạn sẽ xóa “${item!.title || item!.name}” khỏi Codey. Thao tác này không thể hoàn tác.`,
            )}
          </p>
          <div className="end">
            <button className="secondary" onClick={() => popup()}>
              {tr('Cancel', 'Hủy')}
            </button>
            <button
              className="delete primary"
              disabled={extra === 'threads' && jobs.has(item!.id)}
              onClick={async () => {
                await remove(extra as Kind, item!)
                popup()
              }}
            >
              {tr('Delete', 'Xóa')}
            </button>
          </div>
        </Dialog>
      )
  }
}
function Application({ initial }: { initial: Data }) {
  const [data, setData] = useState(initial),
    [page, setPage] = useState<Page>('chat'),
    [settingsSection, setSettingsSection] = useState('account'),
    [tag, setTag] = useState(''),
    [boardProject, setBoardProject] = useState(''),
    [blankRoot, setBlankRoot] = useState('')
  const lang = setUiLang(data.settings.uiLanguage)

  const blankBrowser = useRef(uid())
  const lastPanel = useRef('')
  const [current, setCurrent] = useState('')
  const [deferred, setDeferred] = useState('')
  const [modal, setModal] = useState<Popup>(),
    [notice, setNotice] = useState('')
  const [side, setSide] = useState(window.innerWidth > 850),
    [tab, setTab] = useState(''),
    [syncing, setSyncing] = useState(false),
    [syncError, setSyncError] = useState('')
  const timer = useRef(0),
    syncTimer = useRef(0),
    latest = useRef(initial)
  const cloud = data.cloud || null
  const unread = useRef(new Set<string>()).current
  const visible = useRef('')
  const currentRef = useRef(current)
  const navRef = useRef<(p: Page, id?: string, board?: string) => void>(() => {})
  const pageRef = useRef<Page>(page)
  const sectionRef = useRef(settingsSection)
  visible.current = page === 'chat' ? current : ''
  currentRef.current = current
  pageRef.current = page
  sectionRef.current = settingsSection
  const toast = useCallback((s: string) => {
    window.clearTimeout(timer.current)
    setNotice(s)
    timer.current = window.setTimeout(() => setNotice(''), 4200)
  }, [])
  const dropTask = useCallback((id: string) => {
    const d = latest.current
    update({
      ...d,
      tasks: d.tasks.filter((t) => t.id !== id),
      projectTasks: d.projectTasks.filter((t) => t.id !== id),
    })
  }, [])
  const handleApproval = useCallback(
    (key: string, ev: EventData) => {
      const cfg = latest.current.settings
      if (cfg.soundOnApproval !== false) playApprovalSound()
      const label =
        ev.name === 'extend_budget'
          ? tr('Requesting additional session budget', 'Xin cấp thêm ngân sách phiên')
          : String(ev.name || tr('action', 'thao tác')) + (ev.reason ? ' · ' + ev.reason : '')
      if (cfg.notifyOnApproval !== false) {
        notifyDesktop(
          tr('Codey needs your approval', 'Codey cần bạn duyệt'),
          label,
          'codey-approval-' + ev.id,
          () => {
            if (key === scriptJob) navRef.current('tools')
            else if (key) navRef.current('chat', key)
            setDeferred('')
          },
        )
      }
      const hidden =
        (key === scriptJob &&
          !(
            (pageRef.current === 'tools' || pageRef.current === 'settings') &&
            sectionRef.current === 'tools'
          )) ||
        (key !== scriptJob && key !== visible.current)
      if (hidden) {
        toast(
          tr('Approval needed · ', 'Cần duyệt · ') +
            (ev.name === 'extend_budget' ? tr('Budget', 'Ngân sách') : ev.name),
        )
      }
    },
    [toast],
  )
  const runs = useRuns(initial, () => latest.current, put, toast, dropTask, handleApproval)
  const [source, setSource] = useState(
    'const tasks = await codemode.list_tasks({});\nreturn tasks.filter(t => !t.done).map(t => t.title);',
  )
  const [output, setOutput] = useState('')
  const scriptPage = (page === 'tools' || page === 'settings') && settingsSection === 'tools'
  const jobKey = scriptPage ? scriptJob : page === 'chat' ? current : ''
  const job = runs.jobs.get(jobKey)
  const busy = !!job
  const review = scriptPage || page === 'chat' ? job?.approval : undefined
  const pendingInput = scriptPage || page === 'chat' ? job?.inputs?.[0] : undefined
  const thread = data.threads.find((t) => t.id === current)
  const projectId =
    page === 'tasks'
      ? boardProject
      : page === 'chat'
        ? thread?.projectId || (!thread ? current : '')
        : ''
  const project = data.projects.find((p) => p.id === projectId)
  const root = project
    ? project.root || ''
    : page === 'chat'
      ? thread
        ? thread.root || ''
        : blankRoot
      : data.settings.root || ''
  const scopedTasks = project ? data.projectTasks.filter((t) => t.projectId === project.id) : data.tasks
  const draft = runs.draft(page === 'chat' ? current : '')
  const mode =
    draft.mode || (page === 'chat' && thread?.mode) || (data.settings.defaultMode as Mode) || 'agent'
  const routing: Routing | undefined =
    page === 'chat' && (mode === 'agent' || mode === 'plan')
      ? draft.routing === undefined
        ? thread?.routing
        : draft.routing || undefined
      : undefined
  const accountId =
    page === 'chat' ? (draft.account ?? thread?.account ?? data.settings.active) : data.settings.active
  const base = data.accounts.find((a) => a.id === accountId)
  const override =
    page !== 'chat'
      ? undefined
      : draft.account !== undefined
        ? draft.model
        : thread
          ? thread.model
          : data.settings.activeModel
  const account = base && override ? { ...base, model: override } : base
  const scope = cloud?.scope || ''
  const syncGeneration = useRef(0)
  const syncingRef = useRef(false)
  const profileWrites = useRef(0)
  const setText = (text: string) => runs.updateDraft(current, { text })
  const setMode = (mode: Mode) =>
    runs.updateDraft(
      current,
      { mode, ...(mode === 'agent' || mode === 'plan' ? {} : { routing: null }) },
      true,
    )
  const panel = (name = '') => {
    if (name) lastPanel.current = name
    setTab(name)
  }
  useEffect(() => {
    if (job?.browsing && page === 'chat' && innerWidth > 1100) {
      lastPanel.current = 'browser'
      setTab('browser')
    }
  }, [job?.browsing, page, current])
  const attach = (files: Attachment[]) => runs.updateDraft(current, { files }, true)
  const setRoot = async (path: string) => {
    if (project) {
      if (data.threads.some((t) => t.projectId === project.id && runs.jobs.has(t.id)))
        throw new Error(
          tr('Stop active project runs first.', 'Hãy dừng các lượt chạy trong dự án trước.'),
        )
      await save('projects', { ...project, root: path })
      return
    }
    const recent = [...new Set([path, ...(data.settings.recentRoots || [])])].filter(Boolean).slice(0, 6)
    await settings({ root: path, recentRoots: recent })
    if (page === 'chat' && !thread) setBlankRoot(path)
    if (page === 'chat' && thread && !busy) await save('threads', { ...thread, root: path })
  }
  const day = Date.parse(localDay())
  const score = (t: Row) =>
    rank(t.priority, t.date ? (Date.parse(t.date) - day) / 86400000 : 366, Number(t.done))
  const ordered = [...scopedTasks].sort((a, b) => score(b) - score(a))
  const navigation = useRef(0)
  const [openingChat, setOpeningChat] = useState(false)
  async function hydrate(item: Row) {
    const loaded = await serialized('threads' + item.id, () => rpc('thread_get', { id: item.id }))
    const d = latest.current
    const index = d.threads.findIndex((t) => t.id === item.id)
    if (index < 0) return
    if (!d.threads[index].unloaded) return d.threads[index]
    let repaired = false
    const last = loaded.messages.at(-1) as EventData | undefined
    if (last?.pending) {
      last.pending = false
      last.error = tr(
        'Session was interrupted when the app closed. You can retry.',
        'Phiên bị ngắt khi đóng ứng dụng. Bạn có thể thử lại.',
      )
      repaired = true
    }
    if (Array.isArray(last?.subagents)) {
      for (const agent of last.subagents) {
        if (agent.running) {
          agent.running = false
          agent.status = 'error'
          repaired = true
        }
      }
    }
    const threads = d.threads.slice()
    threads[index] = loaded
    update({ ...d, threads })
    if (repaired) void rpc('save', { kind: 'threads', item: loaded, scope }).catch(() => {})
    return loaded
  }
  function popup(type?: string, item?: Row, extra?: string) {
    setOpeningChat(false)
    const token = ++navigation.current
    if (type === 'thread' && item?.unloaded) {
      void hydrate(item)
        .then((t) => {
          if (t && token === navigation.current) setModal({ type, item: t, extra })
        })
        .catch((e) => toast(message(e)))
      return
    }
    setModal(type ? { type, item, extra } : undefined)
  }
  function update(next: Data) {
    latest.current = next
    setData(next)
  }
  function put(kind: Kind, item: Row) {
    if (
      kind === 'threads' &&
      item.id !== visible.current &&
      latest.current.threads.find((t) => t.id === item.id)?.messages.at(-1)?.pending &&
      item.messages.at(-1)?.role === 'assistant' &&
      !item.messages.at(-1).pending
    ) {
      unread.add(item.id)
      if (latest.current.settings.notifyOnComplete !== false) {
        toast(tr('Finished · ', 'Đã xong · ') + item.title)
        notifyDesktop(
          tr('Codey finished', 'Codey đã hoàn tất'),
          item.title,
          'codey-done-' + item.id,
          () => nav('chat', item.id),
        )
      }
    }
    const d = latest.current
    if (kind === 'settings' || kind === 'tasks') {
      profileWrites.current++
      scheduleSync()
    }
    update({ ...d, [kind]: kind === 'settings' ? item : replace(d[kind], item) })
  }
  const setCloud = useCallback(async (_item: Row | null) => {
    const generation = ++syncGeneration.current
    window.clearTimeout(syncTimer.current)
    syncingRef.current = false
    setSyncing(false)
    setSyncError('')
    const { cloud, tasks, settings } = await rpc('load', { summary: true })
    if (generation !== syncGeneration.current) return
    if (latest.current.cloud?.scope !== cloud?.scope) {
      setTag('')
      setOutput('')
    }
    update({ ...latest.current, cloud, tasks, settings })
  }, [])
  const syncCloud = useCallback(
    async (silent = false) => {
      const session = latest.current.cloud
      if (!(session?.syncTasks || session?.syncSettings) || syncingRef.current) return
      const generation = syncGeneration.current
      const writes = profileWrites.current
      const active = () =>
        generation === syncGeneration.current &&
        latest.current.cloud?.scope === session.scope &&
        latest.current.cloud?.revision === session.revision
      syncingRef.current = true
      setSyncing(true)
      try {
        const res = await rpc('cloud_sync', { scope: session.scope, revision: session.revision })
        if (!active()) return
        const d = latest.current
        setSyncError('')
        // A save during network I/O wins. Reconcile it on the next pass.
        if (writes === profileWrites.current)
          update({
            ...d,
            cloud: res.cloud,
            settings: res.settings || d.settings,
            tasks: res.tasks || d.tasks,
          })
        if (!silent)
          toast(
            tr(`Synced · ↓${res.pulled} ↑${res.pushed}`, `Đã đồng bộ · ↓${res.pulled} ↑${res.pushed}`),
          )
      } catch (e) {
        if (!active()) return
        setSyncError(message(e))
        if (!silent) toast(message(e))
      } finally {
        if (generation === syncGeneration.current) {
          syncingRef.current = false
          setSyncing(false)
          if (writes !== profileWrites.current) scheduleSync()
        }
      }
    },
    [toast],
  )
  const scheduleSync = useCallback(() => {
    const session = latest.current.cloud
    if (!(session?.syncTasks || session?.syncSettings)) return
    window.clearTimeout(syncTimer.current)
    syncTimer.current = window.setTimeout(() => void syncCloud(true), 2500)
  }, [syncCloud])
  useEffect(() => {
    if (initial.cloud) void syncCloud(true)
    const onOnline = () => void syncCloud(true)
    window.addEventListener('online', onOnline)
    return () => {
      window.removeEventListener('online', onOnline)
      window.clearTimeout(syncTimer.current)
    }
  }, [initial, syncCloud])
  async function save(kind: Kind, item: Row) {
    if (kind === 'tasks' && project) {
      kind = 'projectTasks'
      item = { ...item, projectId: project.id }
    }
    return serialized(kind + item.id, async () => {
      if (kind === 'threads' && item.unloaded) {
        const full = await rpc('thread_get', { id: item.id })
        item = { ...full, archived: item.archived, pinned: item.pinned }
      }
      const saved = await rpc('save', { kind, item, scope })
      if ((kind !== 'tasks' && kind !== 'settings') || (latest.current.cloud?.scope || '') === scope)
        put(kind, saved)
      return saved
    })
  }
  const settings = (v: EventData) =>
    serialized('settings:main', async () => {
      const saved = await rpc('save', {
        kind: 'settings',
        scope,
        item: { ...latest.current.settings, ...v },
      })
      if ((latest.current.cloud?.scope || '') === scope) put('settings', saved)
      return saved
    })
  function selectRoute(route?: Routing) {
    const target = page === 'chat' ? current : ''
    if (page !== 'chat') nav('chat')
    else popup()
    runs.updateDraft(
      target,
      {
        routing: route || null,
        ...(route
          ? {
              mode: mode === 'plan' ? 'plan' : 'agent',
              ...(route.kind === 'orchestrator' || !account || page !== 'chat'
                ? { account: route.planner.account, model: route.planner.model }
                : {}),
            }
          : {}),
      },
      true,
    )
    focusInput()
  }
  function select(id: string, model?: string) {
    const selection = { account: id, model, routing: null }
    if (page === 'chat' && current) runs.updateDraft(current, selection, true)
    else {
      runs.updateDraft('', selection, true)
      void settings({ active: id, activeModel: model })
    }
  }
  async function remove(kind: Kind, item: Row) {
    if (kind === 'settings') return
    if (kind === 'tasks' && item.projectId) kind = 'projectTasks'
    if (kind === 'projects') {
      if (latest.current.threads.some((t) => t.projectId === item.id && runs.jobs.has(t.id)))
        throw new Error(
          tr('Stop active project runs first.', 'Hãy dừng các lượt chạy trong dự án trước.'),
        )
      await runs.forget(item.id)
    }
    if (kind === 'threads' && runs.jobs.has(item.id)) {
      toast(tr('Stop the session before deleting.', 'Hãy dừng phiên trước khi xóa.'))
      return
    }
    if (kind === 'threads') await runs.forget(item.id)
    await serialized(kind + item.id, () => rpc('delete', { kind, id: item.id, scope }))
    const d = latest.current
    if (kind === 'tasks' && (d.cloud?.scope || '') !== scope) return
    if (kind === 'projects') {
      update({
        ...d,
        projects: d.projects.filter((p) => p.id !== item.id),
        projectTasks: d.projectTasks.filter((t) => t.projectId !== item.id),
        threads: d.threads.map((t) => (t.projectId === item.id ? { ...t, projectId: '', root: '' } : t)),
      })
      if (project?.id === item.id) nav('chat')
      return
    }
    update({ ...d, [kind]: d[kind].filter((t) => t.id !== item.id) })
    if (kind === 'threads' && current === item.id) nav('chat')
    if (kind === 'accounts' && d.settings.active === item.id) {
      runs.updateDraft('', { account: '', model: undefined }, true)
      void settings({ active: '', activeModel: undefined })
    }
    if (kind === 'tasks') {
      profileWrites.current++
      scheduleSync()
    }
  }
  function nav(p: Page, id = '', board = project?.id || '') {
    const target = p === 'chat' && latest.current.threads.find((t) => t.id === id)
    if (target && target.unloaded) {
      const token = ++navigation.current
      setOpeningChat(true)
      setTab('')
      void hydrate(target)
        .then((t) => {
          if (t && token === navigation.current) nav(p, id, board)
        })
        .catch((e) => {
          if (token === navigation.current) toast(message(e))
        })
        .finally(() => {
          if (token === navigation.current) setOpeningChat(false)
        })
      return
    }
    setBoardProject(p === 'tasks' ? board : '')
    setDeferred('')
    setNotice('')
    if (p === 'tools') setSettingsSection('tools')
    else if (p === 'accounts') setSettingsSection('models')
    else if (p === 'apps') setSettingsSection('connections')
    else if (p === 'monitor') setSettingsSection('monitor')
    setPage(p)
    setTag(p === 'tasks' ? id : '')
    popup()
    const next = latest.current.threads.find((t) => t.id === id)
    const nextRoot = next?.projectId
      ? latest.current.projects.find((p) => p.id === next.projectId)?.root
      : next?.root
    setTab(
      p === 'chat' && id && latest.current.settings.autoPanel && nextRoot && innerWidth >= 1100
        ? 'files'
        : '',
    )
    if (p === 'chat') {
      if (currentRef.current !== id) blankBrowser.current = uid()
      if (!id) setBlankRoot('')
      setCurrent(id)
      unread.delete(id)
    }
    if (innerWidth <= 850) setSide(false)
  }
  navRef.current = nav
  function focusInput() {
    setTimeout(() => {
      const el = document.querySelector<HTMLTextAreaElement>('#message')
      el?.focus()
      el?.setSelectionRange(el.value.length, el.value.length)
    }, 45)
  }
  function compose(value: string, chosen: Mode = mode, fromWorkspace = false) {
    if (modal?.type === 'context') {
      setText(draft.text + value)
      popup()
    } else if (page === 'chat' && !thread && !modal) {
      runs.updateDraft(current, { mode: chosen, text: value + draft.text })
    } else {
      const home = runs.draft('')
      if (project || fromWorkspace || home.text || home.files.length) {
        const next = {
          id: uid(),
          title: value.split('\n')[0].slice(0, 70),
          messages: [],
          mode: chosen,
          account: fromWorkspace ? accountId || '' : data.settings.active || '',
          model: fromWorkspace ? account?.model : data.settings.activeModel,
          root: fromWorkspace && !project ? root : '',
          projectId: project?.id,
        }
        put('threads', next)
        void save('threads', next)
        runs.updateDraft(next.id, { mode: chosen, text: value }, true)
        nav('chat', next.id)
      } else {
        nav('chat')
        runs.updateDraft('', { mode: chosen, text: value }, true)
      }
    }
    focusInput()
  }
  function fork(source: Row, index: number, edit = false) {
    const messages = source.messages.slice(0, index + (edit ? 0 : 1))
    const from = source.messages[index]
    const sourceDraft = runs.draft(source.id)
    const id = uid()
    const branch = {
      ...source,
      id,
      title: tr('Branch · ', 'Nhánh · ') + source.title.slice(0, 65),
      messages,
      pinned: false,
      archived: false,
      parent: source.id,
    }
    nav('chat', id)
    put('threads', branch)
    void save('threads', branch)
    runs.updateDraft(
      id,
      {
        text: edit ? from.content : '',
        files: edit ? from.files || [] : [],
        mode: sourceDraft.mode ?? source.mode ?? 'agent',
        routing: sourceDraft.routing,
        account: sourceDraft.account ?? source.account ?? '',
        model: sourceDraft.account !== undefined ? sourceDraft.model : source.model,
      },
      true,
    )
    focusInput()
  }
  useEffect(() => {
    document.documentElement.dataset.font = data.settings.fontScale || 'normal'
    document.documentElement.dataset.width = data.settings.chatWidth || 'standard'
  }, [data.settings.fontScale, data.settings.chatWidth])
  useEffect(() => {
    const pref = data.settings.theme || 'dark'
    const media = matchMedia('(prefers-color-scheme: light)')
    const applyTheme = () => {
      document.documentElement.dataset.theme =
        pref === 'system' ? (media.matches ? 'light' : 'dark') : pref
    }
    applyTheme()
    if (pref === 'system') {
      media.addEventListener('change', applyTheme)
      return () => media.removeEventListener('change', applyTheme)
    }
  }, [data.settings.theme])
  useEffect(() => {
    function shortcut(e: KeyboardEvent) {
      if (e.key === 'Escape' && innerWidth <= 850) setSide(false)
      if ((!e.ctrlKey && !e.metaKey) || document.querySelector('dialog[open]:not(.approval-dock)'))
        return
      const key = e.key.toLowerCase()
      if (!['i', 'k', 'b', 'j', 'p', '/', 'e', ','].includes(key)) return
      e.preventDefault()
      if (key === ',') nav('settings')
      if (key === '/') popup('keys')
      if (key === 'p' || key === 'e') {
        if (page !== 'chat') nav('chat', current)
        setTab('files')
      }
      if (key === 'i') nav('chat')
      if (key === 'k') popup('search')
      if (key === 'b') setSide((v) => !v)
      if (key === 'j') popup('task', newTask())
    }
    function error(e: PromiseRejectionEvent) {
      toast(message(e.reason))
    }
    window.addEventListener('keydown', shortcut)
    window.addEventListener('unhandledrejection', error)
    return () => {
      window.removeEventListener('keydown', shortcut)
      window.removeEventListener('unhandledrejection', error)
    }
  })
  useEffect(() => {
    const media = matchMedia('(max-width:850px)')
    const change = () => setSide(!media.matches)
    media.addEventListener('change', change)
    return () => media.removeEventListener('change', change)
  }, [])

  function resumeSubagent(saved: Row) {
    if (!thread || saved.threadId !== thread.id || runs.jobs.has(thread.id)) return
    if (draft.queue.length) {
      toast(tr('Finish or clear queued messages first.', 'Hãy xử lý hoặc xóa tin nhắn đang chờ trước.'))
      return
    }
    if (mode !== 'agent' && mode !== 'plan') {
      toast(tr('Switch to Agent or Plan to resume.', 'Chuyển sang Agent hoặc Plan để tiếp tục.'))
      return
    }
    if (!saved.choice?.account || !saved.choice.model) {
      toast(tr('The original model was not saved.', 'Lượt chạy này thiếu thông tin model gốc.'))
      return
    }
    unlockAudio()
    void runs.dispatch(thread, {
      ...envelope(
        tr('Resume subagent', 'Tiếp tục subagent') + ' · ' + saved.name,
        [],
        mode,
        root,
        undefined,
        scope,
      ),
      account: saved.choice.account,
      model: saved.choice.model,
      resumeId: saved.id,
      projectId: project?.id,
    })
  }
  function send(input: string, files: Attachment[], retry?: number) {
    unlockAudio()
    if (
      latest.current.settings.notifyOnApproval !== false ||
      latest.current.settings.notifyOnComplete !== false
    ) {
      requestNotificationPermission()
    }
    if (!account && !isLocalCommand(input)) {
      popup('account')
      return
    }
    const payload = {
      ...envelope(input, files, mode, root, account, scope, routing),
      projectId: project?.id,
    }
    if (files.length && isLocalCommand(input)) {
      toast(
        tr(
          'Local commands do not accept attachments. Remove files first.',
          'Lệnh cục bộ không nhận tệp. Hãy gỡ tệp trước khi gửi.',
        ),
      )
      return
    }
    if (job && new Blob([JSON.stringify([...draft.queue, payload])]).size > 12 * 1024 * 1024) {
      toast(
        tr(
          'Queue is full. Wait for the next turn or remove attachments.',
          'Hàng đợi đã đầy. Hãy chờ lượt tiếp theo hoặc gỡ bớt tệp.',
        ),
      )
      return
    }
    const newId = retry !== undefined ? uid() : thread?.id || blankBrowser.current

    const prior = retry !== undefined ? thread!.messages.slice(0, retry) : thread?.messages || []
    const t = {
      ...thread,
      id: newId,
      projectId: project?.id,
      title:
        retry !== undefined
          ? tr('Branch · ', 'Nhánh · ') + thread!.title.slice(0, 65)
          : thread?.title || input.split('\n')[0].slice(0, 70),
      messages: prior,
    }
    if (new Blob([JSON.stringify([prior, payload])]).size > 20 * 1024 * 1024) {
      toast(
        tr(
          'Chat exceeds 20 MB. Start a new chat or remove some files.',
          'Chat đã lớn hơn 20 MB. Mở chat mới hoặc bỏ bớt tệp.',
        ),
      )
      return
    }
    if (retry !== undefined) Object.assign(t, { parent: current, archived: false, pinned: false })
    else if (!job)
      runs.updateDraft(
        current,
        {
          text: '',
          files: [],
          ...(!thread
            ? { mode: undefined, account: undefined, model: undefined, routing: undefined }
            : routing?.kind === 'delegate'
              ? { routing: null }
              : {}),
        },
        true,
      )
    if (!thread) blankBrowser.current = uid()
    setCurrent(newId)
    visible.current = newId
    void runs.dispatch(t, payload)
    if (newId !== current) focusInput()
  }
  const View = page === 'chat' ? null : pageViews[page]
  return (
    <Context.Provider
      value={{
        lang,
        blood,
        data: project ? { ...data, tasks: scopedTasks } : data,
        project,
        cloud,
        syncing,
        syncError,
        setCloud,
        syncCloud,
        account,
        mode,
        busy,
        page,
        settingsSection,
        setSettingsSection,
        tag,
        ordered,
        save,
        put,
        remove,
        nav,
        popup,
        toast,
        select,
        routing,
        selectRoute,
        setMode,
        compose,
        resumeSubagent,
        browserThread: thread?.id || blankBrowser.current,
        insertDraft: (value) => {
          setMode('agent')
          setText(value + draft.text)
          focusInput()
        },
        jobs: runs.jobs,
        script: { source, setSource, output, setOutput },
        job,
        current,
        root,
        attach,
        panel,
        fork,
        unread,
        setRoot,
        run: (params, receive) => runs.run(scriptJob, { ...params, scope }, receive),
        stop: () => runs.stop(jobKey),
        settings,
      }}
    >
      <div className={'shell ' + (side ? 'open' : '')}>
        {side && (
          <>
            <Sidebar current={page === 'chat' ? current : ''} collapse={() => setSide(false)} />
            <div className="scrim" onClick={() => setSide(false)} />
          </>
        )}
        <main className={tab ? 'panel-open' : ''}>
          <header>
            {!side && (
              <button
                className="icon"
                title={tr('Show sidebar', 'Hiện thanh bên')}
                onClick={() => setSide(true)}
              >
                <PanelLeft />
              </button>
            )}
            {!side && (
              <button className="brand compact" title="Codey" onClick={() => nav('chat')}>
                <BrandMark />
              </button>
            )}
            {project && (
              <button className="project-crumb ellipsis" onClick={() => nav('chat', project.id)}>
                <Folder size={16} />
                <span className="ellipsis">{project.name}</span>
              </button>
            )}
            {page === 'chat' && thread ? (
              <div className="crumb ellipsis">{thread.title}</div>
            ) : page === 'chat' && !project ? (
              <div className="current-day">
                {new Intl.DateTimeFormat(uiLocale(), {
                  weekday: 'long',
                  day: 'numeric',
                  month: 'long',
                }).format(new Date())}
              </div>
            ) : null}
            {page === 'chat' && thread && (
              <button
                title={tr('Conversation options', 'Tùy chọn cuộc trò chuyện')}
                className="icon"
                onClick={() => popup('thread', thread)}
              >
                <Ellipsis />
              </button>
            )}
            <div className="grow" />
            {page === 'chat' && !account && !thread && (
              <button
                className="connect-ai"
                title={tr('Connect AI', 'Kết nối AI')}
                onClick={() => nav('accounts')}
              >
                <PlugZap />
                <span>{tr('Connect AI', 'Kết nối AI')}</span>
              </button>
            )}
            {busy && scriptPage && (
              <button className="subtle" onClick={() => runs.stop(jobKey)}>
                {tr('Stop session', 'Dừng phiên')}
              </button>
            )}
            {(page === 'chat' || scriptPage) && (
              <button
                className="folder"
                disabled={busy}
                title={root || tr('Select folder', 'Chọn thư mục')}
                onClick={() => popup('folder')}
              >
                <FolderOpen size={16} />
                <span className="ellipsis">{dirName(root)}</span>
                <ChevronDown size={13} />
              </button>
            )}
            {page === 'chat' && (
              <button
                className={'icon ' + (tab ? 'active-icon' : '')}
                title={tr('Open workspace panel', 'Mở bảng làm việc')}
                aria-expanded={!!tab}
                onClick={() => (tab ? panel() : panel(lastPanel.current || (root ? 'files' : 'tasks')))}
              >
                <PanelRight />
              </button>
            )}
            {(page === 'chat' || scriptPage) && <span className="sep" />}
            <button className="icon" title={tr('Settings', 'Cài đặt')} onClick={() => nav('settings')}>
              <Settings2 size={18} />
            </button>
          </header>
          <RunStrip active={page === 'chat' ? current : scriptPage ? scriptJob : ''} />
          {review && deferred === review.id && (
            <div className="run-strip">
              <button onClick={() => setDeferred('')}>
                <CircleDot className="warning" />
                {tr('View approval request', 'Xem yêu cầu duyệt')}
                <span className="ellipsis">{review.name}</span>
                <ArrowUpRight />
              </button>
            </div>
          )}
          {openingChat ? (
            <div className="center" role="status" data-testid="opening-chat">
              <LoaderCircle className="spin" />
              {tr('Opening chat…', 'Đang mở cuộc trò chuyện…')}
            </div>
          ) : View ? (
            <>
              <div className="scroll" key={page + tag + scope + boardProject}>
                <View />
              </div>
              {scriptPage && pendingInput && deferred !== pendingInput.id && (
                <div className="tools-approval-wrap">
                  <InputRequest
                    key={pendingInput.id}
                    ev={pendingInput}
                    cancel={() => runs.answerInput(jobKey, pendingInput.id)}
                    answer={(value) => runs.answerInput(jobKey, pendingInput.id, value)}
                  />
                </div>
              )}
              {scriptPage && review && deferred !== review.id && (
                <div className="tools-approval-wrap">
                  <Approval
                    key={review.id}
                    ev={review}
                    defer={() => setDeferred(review.id)}
                    answer={(allow) => runs.approve(jobKey, allow)}
                  />
                </div>
              )}
            </>
          ) : (
            <div className={thread ? 'chat-view' : 'home scroll'} key={current}>
              {thread && (
                <Thread
                  thread={thread}
                  again={(i) => {
                    const m = thread.messages[i]
                    if (m) send(m.content, m.files || [], i)
                  }}
                />
              )}
              <div className={thread ? 'bottom' : 'center'}>
                {thread && thread.parent && data.threads.some((t) => t.id === thread.parent) && (
                  <button className="branch-link" onClick={() => nav('chat', thread.parent)}>
                    {tr('Original chat', 'Chat gốc')}
                    <ArrowUpRight />
                  </button>
                )}
                {!!draft.queue.length && thread && (
                  <Queue
                    items={draft.queue}
                    paused={!!draft.paused}
                    remove={(id) =>
                      runs.updateDraft(current, { queue: draft.queue.filter((x) => x.id !== id) }, true)
                    }
                    resume={() => runs.dispatch(thread, draft.queue[0])}
                  />
                )}
                {pendingInput && deferred !== pendingInput.id && (
                  <InputRequest
                    key={pendingInput.id}
                    ev={pendingInput}
                    cancel={() => runs.answerInput(jobKey, pendingInput.id)}
                    answer={(value) => runs.answerInput(jobKey, pendingInput.id, value)}
                  />
                )}
                {review && deferred !== review.id && (
                  <Approval
                    key={review.id}
                    ev={review}
                    defer={() => setDeferred(review.id)}
                    answer={(allow) => runs.approve(jobKey, allow)}
                  />
                )}
                <Composer
                  home={!thread}
                  text={draft.text}
                  setText={setText}
                  files={draft.files}
                  send={send}
                />
                {!thread && <Today key={scope + current} />}
                {!thread && project && <ProjectChats project={project} />}
              </div>
            </div>
          )}
        </main>
        {tab && page === 'chat' && <Panel tab={tab} key={scope + current + root} files={draft.files} />}
      </div>
      {modal && <Modal value={modal} key={modal.type} />}
      {notice && (
        <button className="toast" role="status" onClick={() => setNotice('')}>
          {notice}
          <X size={15} />
        </button>
      )}
    </Context.Provider>
  )
}
const root = createRoot(document.getElementById('root')!)
rpc('load', { summary: true })
  .then((d: Data) => {
    d.projects ??= []
    d.projectTasks ??= []
    setUiLang(d.settings?.uiLanguage)
    root.render(<Application initial={d} />)
  })
  .catch((e) => root.render(<div className="page">{message(e)}</div>))
