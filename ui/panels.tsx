import { useState, useEffect, type FormEvent } from 'react'
import {
  Maximize2,
  Minimize2,
  BookOpen,
  Archive,
  ArchiveRestore,
  Pin,
  PinOff,
  Trash2,
  Download,
  Check,
  FolderOpen,
  Folder,
  Plus,
  FileText,
  Paperclip,
  ArrowUp,
  ArrowLeft,
  SquareCheckBig,
  X,
  RotateCcw,
  GitBranch,
  GitCompareArrows,
  ChevronRight,
  RefreshCw,
  GitFork,
  ArrowUpRight,
  Sparkles,
  Network,
  Globe,
  Bot as BotIcon,
  Brain,
  KeyRound,
} from 'lucide-react'
import { useApp, Dialog } from './state'
import { scriptJob, type Envelope, type Attachment } from './runs'
import { Bot, jobMood } from './mascot'
import { message, newTask, rpc, dirName, type Row, type EventData } from './api'
import { tr, uiLocale } from './i18n'
import { TaskRow } from './tasks'
import { BrowserPanel } from './browser'
import { SubagentsPanel } from './subagents'

export function ChatOptions({ item }: { item: Row }) {
  const { save, popup, nav, current, jobs, fork, data } = useApp()
  const [title, setTitle] = useState(item.title)
  const locked = jobs.has(item.id)
  async function change(fields: EventData) {
    await save('threads', { ...item, ...fields })
    if (fields.archived && current === item.id) nav('chat')
    popup()
  }
  function download() {
    const lines = item.messages.map(
      (m: Row) =>
        '## ' +
        (m.role === 'user' ? tr('You', 'Bạn') : 'Codey · ' + m.model) +
        '\n\n' +
        m.content +
        (m.error ? '\n\n> ' + m.error : ''),
    )
    const a = document.createElement('a')
    a.href = URL.createObjectURL(
      new Blob(['# ' + item.title + '\n\n' + lines.join('\n\n')], { type: 'text/markdown' }),
    )
    a.download = item.title.replace(/[\\/:*?"<>|]/g, '-') + '.md'
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 1500)
  }
  return (
    <Dialog title={tr('Conversation', 'Cuộc trò chuyện')} close={() => popup()}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          change({ title: title.trim() })
        }}
      >
        <label>
          {tr('Conversation title', 'Tên cuộc trò chuyện')}
          <div className="actions">
            <input
              required
              autoFocus
              maxLength={100}
              disabled={locked}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
            <button disabled={locked || !title.trim()} className="secondary">
              <Check />
              {tr('Save', 'Lưu')}
            </button>
          </div>
        </label>
      </form>
      {!!data.projects.length && (
        <label>
          {tr('Move to project', 'Chuyển đến dự án')}
          <select
            disabled={locked}
            value={item.projectId || ''}
            onChange={(e) => change({ projectId: e.target.value, root: '' })}
          >
            <option value="">{tr('Outside projects', 'Ngoài dự án')}</option>
            {data.projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {locked && (
        <p>
          {tr(
            'Wait for the active run to finish before editing.',
            'Đợi lượt chạy kết thúc để chỉnh sửa cuộc chat.',
          )}
        </p>
      )}
      <div className="results log">
        <button disabled={locked} onClick={() => change({ pinned: !item.pinned, archived: false })}>
          {item.pinned ? <PinOff /> : <Pin />}
          {item.pinned ? tr('Unpin', 'Bỏ ghim') : tr('Pin chat', 'Ghim chat')}
        </button>
        <button
          disabled={locked || !item.messages.length}
          onClick={() => fork(item, item.messages.length - 1)}
        >
          <GitFork />
          {tr('Branch chat', 'Tạo nhánh mới')}
        </button>
        <button onClick={download}>
          <Download />
          {tr('Export Markdown', 'Xuất Markdown')}
        </button>
        <button disabled={locked} onClick={() => change({ archived: !item.archived, pinned: false })}>
          <Archive />
          {item.archived ? tr('Restore', 'Khôi phục') : tr('Archive', 'Lưu trữ')}
        </button>
        <button disabled={locked} className="danger" onClick={() => popup('delete', item, 'threads')}>
          <Trash2 />
          {tr('Delete chat', 'Xóa chat')}
        </button>
      </div>
    </Dialog>
  )
}
export function ArchiveDialog() {
  const { data, popup, save, nav } = useApp()
  const archived = data.threads.filter((t) => t.archived)
  return (
    <Dialog title={tr('Archived chats', 'Chat đã lưu trữ')} close={() => popup()}>
      <div className="results log">
        {!archived.length && (
          <p>{tr('No archived chats yet.', 'Chưa có cuộc chat nào được lưu trữ.')}</p>
        )}
        {archived.map((t) => (
          <button
            key={t.id}
            title={tr('Restore chat', 'Khôi phục chat')}
            onClick={async () => {
              await save('threads', { ...t, archived: false })
              nav('chat', t.id)
            }}
          >
            <ArchiveRestore />
            <span className="ellipsis">{t.title}</span>
          </button>
        ))}
      </div>
    </Dialog>
  )
}
export function ShortcutDialog() {
  const { popup } = useApp()
  return (
    <Dialog title={tr('Keyboard shortcuts', 'Phím tắt')} close={() => popup()}>
      {Object.entries({
        'Ctrl I': tr('New chat', 'Chat mới'),
        'Ctrl K': tr('Search', 'Tìm kiếm'),
        'Ctrl J': tr('Add task', 'Thêm việc'),
        'Ctrl B': tr('Toggle sidebar', 'Ẩn hoặc hiện thanh bên'),
        'Ctrl P': tr('Find in folder', 'Tìm trong thư mục'),
        'Ctrl ,': tr('Settings', 'Cài đặt'),
        'Ctrl /': tr('Shortcuts', 'Phím tắt'),
        'Shift Enter': tr('New line', 'Xuống dòng'),
        '/': tr('Quick commands', 'Lệnh nhanh'),
        '@': tr('Mention file from folder', 'Chọn tệp từ thư mục'),
      }).map(([key, label]) => (
        <div className="row" key={key}>
          {label}
          <kbd>{key}</kbd>
        </div>
      ))}
    </Dialog>
  )
}
export function RunStrip({ active }: { active: string }) {
  const { jobs, nav, data } = useApp()
  const background = Array.from(jobs.entries()).filter(([id]) => id !== active)
  if (!background.length) return null
  return (
    <div className="run-strip">
      {background.map(([id, j]) => (
        <button key={id} onClick={() => (id === scriptJob ? nav('tools') : nav('chat', id))}>
          <Bot mini state={jobMood(j)} />
          <span className="ellipsis">{data.threads.find((t) => t.id === id)?.title || 'Code Mode'}</span>
          <small>{j.approval ? tr('Needs approval', 'Chờ duyệt') : tr('Running', 'Đang chạy')}</small>
          <ArrowUpRight />
        </button>
      ))}
    </div>
  )
}
export function Queue({
  items,
  paused,
  remove,
  resume,
}: {
  items: Envelope[]
  paused: boolean
  remove: (id: string) => void
  resume: () => void
}) {
  const { busy, data } = useApp()
  return (
    <div className="message-queue">
      <div className="flex">
        <small>
          {busy && !paused ? tr('Queued', 'Đang xếp hàng') : tr('Paused', 'Đã tạm dừng')} ·{' '}
          {items.length}
        </small>
        {!busy && (
          <button onClick={resume} className="link">
            {tr('Resume queue', 'Tiếp tục hàng đợi')}
          </button>
        )}
      </div>
      {items.map((item) => (
        <div key={item.id} className="flex">
          <span className="ellipsis">{item.input}</span>
          <small className="ellipsis" title={item.root}>
            {item.account
              ? data.accounts.find((a) => a.id === item.account)?.name ||
                tr('Account removed', 'Đã gỡ tài khoản')
              : tr('Local', 'Cục bộ')}
            {item.model ? ' · ' + item.model : ''}
          </small>
          <button
            className="icon"
            title={tr('Remove from queue', 'Bỏ khỏi hàng đợi')}
            onClick={() => remove(item.id)}
          >
            <X />
          </button>
        </div>
      ))}
    </div>
  )
}

export function Diff({ value }: { value: EventData }) {
  const [full, setFull] = useState(false)
  return (
    <div className="diff">
      <div className="diff-header">
        <strong className="ellipsis" title={value.path}>
          {value.path}
        </strong>
        <span className="added">+{value.added}</span>
        <span className="removed">−{value.removed}</span>
        {typeof value.after === 'string' && (
          <button onClick={() => setFull((v) => !v)} className="link">
            {full ? tr('Diff', 'So sánh') : tr('Whole file', 'Toàn tệp')}
          </button>
        )}
      </div>
      {full ? (
        <>
          <small>{tr('Before', 'Trước')}</small>
          <pre>{value.before}</pre>
          <small>{tr('After', 'Sau')}</small>
          <pre>{value.after}</pre>
        </>
      ) : (
        <div className="diff-code">
          {value.diff?.map((line: EventData, i: number) => (
            <div key={i} className={'diff-row ' + line.kind}>
              <i>{line.old}</i>
              <i>{line.new}</i>
              <b>{line.kind === 'remove' ? '−' : line.kind === 'add' ? '+' : ''}</b>
              <span>{line.text}</span>
            </div>
          ))}
        </div>
      )}
      {value.truncated && (
        <small>{tr('Diff preview was truncated.', 'Bản so sánh đã được rút gọn.')}</small>
      )}
    </div>
  )
}
function Changes() {
  const { root, current, toast, data } = useApp()
  const [list, setList] = useState<Row[]>([]),
    [detail, setDetail] = useState<Row>(),
    [error, setError] = useState(''),
    [confirm, setConfirm] = useState(false),
    [refresh, load] = useState(0)
  const [loading, setLoading] = useState(true)
  const session = { root, thread: current }
  const latest = data.threads.find((t) => t.id === current)?.messages.at(-1)?.changes?.length
  useEffect(() => {
    let active = true
    setError('')
    rpc('changes', session)
      .then((rows) => {
        if (active) setList(rows)
      })
      .catch((e) => setError(message(e)))
      .finally(() => setLoading(false))
    return () => {
      active = false
    }
  }, [refresh, root, latest, current])
  async function open(id: string, undo = false) {
    setError('')
    setConfirm(false)
    try {
      const value = await rpc(undo ? 'undo' : 'change', { ...session, id })
      setDetail(value)
      if (undo) {
        load((x) => x + 1)
        toast(tr('Undid ', 'Đã hoàn tác ') + value.path)
      }
    } catch (e) {
      setError(message(e))
      toast(message(e))
      if (undo) setDetail(undefined)
      load((x) => x + 1)
    }
  }
  return (
    <>
      {detail ? (
        <>
          <div className="flex">
            <button
              className="subtle"
              onClick={() => {
                setDetail(undefined)
                setConfirm(false)
              }}
            >
              <ArrowLeft />
              {tr('History', 'Lịch sử')}
            </button>
            {detail.undone ? (
              <small>{tr('Undone', 'Đã hoàn tác')}</small>
            ) : (
              <button disabled={!detail.canUndo} className="subtle" onClick={() => setConfirm(true)}>
                <RotateCcw />
                {tr('Undo', 'Hoàn tác')}
              </button>
            )}
          </div>
          {confirm && (
            <div className="confirm-undo">
              <p>
                {detail.created
                  ? tr('Delete the newly created file?', 'Xóa tệp vừa tạo?')
                  : tr('Restore content prior to this write?', 'Khôi phục nội dung trước lần ghi này?')}
              </p>
              <div className="actions">
                <button className="secondary" onClick={() => setConfirm(false)}>
                  {tr('Cancel', 'Hủy')}
                </button>
                <button className="primary" onClick={() => open(detail.id, true)}>
                  {tr('Confirm undo', 'Xác nhận hoàn tác')}
                </button>
              </div>
            </div>
          )}
          {!detail.undone && !detail.canUndo && (
            <p className="warning">
              {detail.reason ||
                tr(
                  'File has changed. Cannot overwrite the current version.',
                  'Tệp đã thay đổi. Không thể ghi đè bản hiện tại.',
                )}
            </p>
          )}
          <Diff value={detail} />
        </>
      ) : (
        <>
          <div className="flex">
            <strong>{tr('File write history', 'Lịch sử ghi tệp')}</strong>
            <button className="icon" title={tr('Reload', 'Tải lại')} onClick={() => load((x) => x + 1)}>
              <RefreshCw />
            </button>
          </div>
          {list.map((row) => (
            <button className="change-row" key={row.id} onClick={() => open(row.id)}>
              <span className="stack grow">
                <span className="ellipsis">{row.path}</span>
                <small>
                  {new Date(row.updated).toLocaleString(uiLocale())}{' '}
                  {row.thread === current && current ? tr('· This chat', '· Chat này') : ''}
                </small>
              </span>
              {row.undone ? (
                <small>{tr('Undone', 'Đã hoàn tác')}</small>
              ) : (
                <>
                  <span className="added">+{row.added}</span>
                  <span className="removed">−{row.removed}</span>
                </>
              )}
              <ChevronRight />
            </button>
          ))}
          {!loading && !list.length && (
            <p>
              {tr(
                'No files written by the Agent in this folder yet.',
                'Chưa có tệp nào do Agent ghi trong thư mục này.',
              )}
            </p>
          )}
        </>
      )}
      {error && <div className="error">{error}</div>}
    </>
  )
}
const normalize = (s: string) => s.replaceAll('\\', '/')
function Files({ files }: { files: Attachment[] }) {
  const { root, current, attach, toast, panel } = useApp()
  const [path, setPath] = useState(''),
    [query, setQuery] = useState(''),
    [result, setResult] = useState<EventData>(),
    [file, setFile] = useState<EventData>(),
    [error, setError] = useState(''),
    [refresh, reload] = useState(0)
  const session = { root, thread: current }
  useEffect(() => {
    let active = true
    setError('')
    setResult(undefined)
    const q = query.trim()
    const timer = setTimeout(
      () =>
        rpc('workspace', {
          ...session,
          tool: q ? 'search_files' : 'list_files',
          args: { path: path || '.', query: q },
        })
          .then((r) => {
            if (active) setResult(r)
          })
          .catch((e) => {
            if (active) setError(message(e))
          }),
      q ? 300 : 0,
    )
    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [path, query, root, current, refresh])
  async function open(v: EventData) {
    if (v.type === 'directory') {
      setQuery('')
      setPath(normalize(v.path))
      return
    }
    try {
      setError('')
      setFile(
        await rpc('workspace', {
          ...session,
          tool: 'read_file',
          args: { path: v.path, max_lines: 1000, start_line: Math.max(1, (v.line || 1) - 8) },
        }),
      )
    } catch (e) {
      setError(message(e))
    }
  }
  function add() {
    if (!file) return
    if (files.length >= 6) {
      toast(tr('You can attach up to 6 files per turn.', 'Chỉ đính kèm tối đa 6 tệp mỗi lượt.'))
      return
    }
    const name =
      file.path +
      (file.truncated || file.start_line !== 1
        ? ` · ${tr('lines', 'dòng')} ${file.start_line}–${file.end_line}`
        : '')
    attach([...files.filter((f) => f.name !== name), { name, text: file.content }])
    toast(tr('Attached ', 'Đã đính kèm ') + file.path)
    if (innerWidth < 1100) panel()
    document.getElementById('message')?.focus()
  }
  const entries: EventData[] =
    result?.matches ||
    result?.entries?.sort(
      (a: Row, b: Row) => a.type.localeCompare(b.type) || a.path.localeCompare(b.path),
    ) ||
    []
  return file ? (
    <>
      <div className="flex">
        <button className="subtle" onClick={() => setFile(undefined)}>
          <ArrowLeft />
          {tr('Back', 'Quay lại')}
        </button>
        <button className="secondary" onClick={add}>
          <Paperclip />
          {file.truncated || file.start_line !== 1
            ? tr('Attach excerpt', 'Đính kèm đoạn này')
            : tr('Attach', 'Đính kèm')}
        </button>
      </div>
      <div className="file-path">{file.path}</div>
      <pre className="file-preview">
        {file.content.split('\n').map((line: string, i: number) => (
          <div key={i}>
            <i>{file.start_line + i}</i>
            {line}
          </div>
        ))}
      </pre>
      {file.truncated && <small>{tr('Preview truncated.', 'Bản xem trước đã rút gọn.')}</small>}
    </>
  ) : (
    <>
      <div className="flex">
        <button
          className="subtle ellipsis"
          title={path || root}
          disabled={!path}
          onClick={() => {
            setQuery('')
            setPath(path.split('/').slice(0, -1).join('/'))
          }}
        >
          <ArrowUp />
          <span className="ellipsis">{path || dirName(root)}</span>
        </button>
        <button
          className="icon"
          title={tr('Reload folder', 'Tải lại thư mục')}
          onClick={() => reload((n) => n + 1)}
        >
          <RefreshCw />
        </button>
      </div>
      <input
        autoFocus
        type="search"
        placeholder={tr('Search inside files…', 'Tìm nội dung trong tệp…')}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className="file-list">
        {entries.map((v, i) => (
          <button className="file-entry" title={v.path} key={i} onClick={() => open(v)}>
            {v.type === 'directory' ? <Folder className="accent" /> : <FileText />}
            <span className="stack grow">
              <span className="ellipsis">{v.line ? v.path + ' · ' + v.line : dirName(v.path)}</span>
              {v.line && <small className="ellipsis">{v.text}</small>}
            </span>
            {v.type === 'directory' && <ChevronRight />}
          </button>
        ))}
      </div>
      {result?.truncated && (
        <small>
          {tr(
            'List truncated. Open a subfolder to narrow results.',
            'Danh sách đã rút gọn. Chọn thư mục nhỏ hơn để thu hẹp kết quả.',
          )}
        </small>
      )}
      {!entries.length && !error && (
        <p>{result ? tr('No results.', 'Không có kết quả.') : tr('Loading…', 'Đang tải…')}</p>
      )}
      {error && <p className="error">{error}</p>}
    </>
  )
}
function GitPanel() {
  const { root, current, compose, panel } = useApp()
  const [status, setStatus] = useState<EventData>()
  const [diff, setDiff] = useState('')
  const [staged, setStaged] = useState(false)
  const [selected, setSelected] = useState('')
  const [error, setError] = useState('')
  const [tick, setTick] = useState(0)
  const session = { root, thread: current }

  useEffect(() => {
    let active = true
    setError('')
    setStatus(undefined)
    setDiff('')
    setSelected('')
    rpc('workspace', { ...session, tool: 'git_status', args: {} })
      .then((res) => {
        if (active) setStatus(res)
      })
      .catch((e) => {
        if (active) {
          setStatus(undefined)
          setError(message(e))
        }
      })
    return () => {
      active = false
    }
  }, [root, current, tick])

  useEffect(() => {
    setDiff('')
    if (!status) return
    setError('')
    let active = true
    rpc('workspace', {
      ...session,
      tool: 'git_diff',
      args: { staged, ...(selected ? { path: selected } : {}) },
    })
      .then((res) => {
        if (active) setDiff(res.stdout || '')
      })
      .catch((e) => {
        if (active) setError(message(e))
      })
    return () => {
      active = false
    }
  }, [status, staged, selected])

  const files: { code: string; path: string }[] = status?.files || []
  return (
    <>
      <div className="flex">
        <strong className="git-branch ellipsis">
          <GitBranch size={15} />
          {status?.branch || 'Git'}
        </strong>
        <button
          className="icon"
          title={tr('Reload Git', 'Tải lại Git')}
          onClick={() => setTick((x) => x + 1)}
        >
          <RefreshCw size={15} />
        </button>
      </div>
      {error && <p className="error">{error}</p>}
      {status && (
        <>
          <div className="seg-control git-toggle">
            <button type="button" className={!staged ? 'on' : ''} onClick={() => setStaged(false)}>
              {tr('Unstaged', 'Chưa stage')}
            </button>
            <button type="button" className={staged ? 'on' : ''} onClick={() => setStaged(true)}>
              {tr('Staged', 'Đã stage')}
            </button>
          </div>
          {!!files.length && (
            <div className="git-files">
              <button
                type="button"
                className={'file-entry ' + (!selected ? 'on' : '')}
                onClick={() => setSelected('')}
              >
                <GitCompareArrows size={14} />
                <span className="grow">
                  {tr('All', 'Tất cả')} ({files.length})
                </span>
              </button>
              {files.map((f) => (
                <button
                  type="button"
                  key={f.path}
                  className={'file-entry ' + (selected === f.path ? 'on' : '')}
                  onClick={() => setSelected(f.path)}
                >
                  <code className="git-code">{f.code || 'M'}</code>
                  <span className="ellipsis grow">{f.path}</span>
                </button>
              ))}
            </div>
          )}
          {!files.length && (
            <p>{tr('Working tree is clean, no changes.', 'Thư mục làm việc sạch, chưa có thay đổi.')}</p>
          )}
          {diff ? (
            <>
              <button
                type="button"
                className="secondary git-review-btn"
                onClick={() => {
                  const snippet = diff.length > 16000 ? diff.slice(0, 16000) + '\n…' : diff
                  compose(
                    tr(
                      'Review this git diff for potential bugs and suggest concise improvements:\n\n```diff\n',
                      'Rà soát đoạn git diff sau, tìm lỗi tiềm ẩn và đề xuất cải thiện ngắn gọn:\n\n```diff\n',
                    ) +
                      snippet +
                      '\n```\n',
                    'plan',
                    true,
                  )
                  if (innerWidth < 1100) panel()
                }}
              >
                <Sparkles size={14} />
                {tr('Review diff with AI', 'Nhờ AI review diff')}
              </button>
              <pre className="git-diff-view">
                {diff.split('\n').map((line, i) => (
                  <div
                    key={i}
                    className={
                      line.startsWith('+') && !line.startsWith('+++')
                        ? 'add'
                        : line.startsWith('-') && !line.startsWith('---')
                          ? 'del'
                          : line.startsWith('@@')
                            ? 'hunk'
                            : ''
                    }
                  >
                    {line}
                  </div>
                ))}
              </pre>
            </>
          ) : (
            <small>
              {tr(
                `No diff in ${staged ? 'staged' : 'unstaged'}.`,
                `Không có diff ở mục ${staged ? 'đã stage' : 'chưa stage'}.`,
              )}
            </small>
          )}
        </>
      )}
    </>
  )
}

function GraphPanel() {
  const { root, current, toast } = useApp()
  const [overview, setOverview] = useState<EventData>()
  const [query, setQuery] = useState('')
  const [result, setResult] = useState<EventData>()
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)

  const load = (force = false, exportOut = false) => {
    setLoading(true)
    setError('')
    rpc(force ? 'graph_rebuild' : 'graph_overview', { root, thread: current, export: exportOut })
      .then((res) => {
        setOverview(res)
        if (exportOut) toast(tr('Exported graphify-out/graph.json', 'Đã xuất graphify-out/graph.json'))
      })
      .catch((e) => setError(message(e)))
      .finally(() => setLoading(false))
  }

  useEffect(() => {
    load(false)
  }, [root])

  return (
    <div className="graph-panel">
      <div className="flex">
        <strong>
          <Network size={15} /> Graphify
        </strong>
        <div className="actions">
          <button type="button" className="subtle" disabled={loading} onClick={() => load(true, true)}>
            {tr('Export', 'Xuất')}
          </button>
          <button
            type="button"
            className="icon"
            title={tr('Rebuild graph', 'Xây dựng lại đồ thị')}
            disabled={loading}
            onClick={() => load(true)}
          >
            <RefreshCw size={14} className={loading ? 'spin' : ''} />
          </button>
        </div>
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          if (!query.trim()) return
          rpc('graph_query', { root, thread: current, query: query.trim(), mode: 'bfs' })
            .then(setResult)
            .catch((err) => setError(message(err)))
        }}
      >
        <input
          type="search"
          placeholder={tr('Query nodes / functions / files…', 'Truy vấn nút / hàm / tệp trong đồ thị…')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </form>
      {error && <p className="error">{error}</p>}
      {overview && (
        <div className="graph-stats">
          <span>
            {overview.totalFiles} {tr('files', 'tệp')}
          </span>
          <span>
            {overview.totalNodes} {tr('nodes', 'nút')}
          </span>
          <span>
            {overview.totalEdges} {tr('edges', 'cạnh')}
          </span>
          <span className="role-pill">{overview.source}</span>
        </div>
      )}
      {result && (
        <div className="graph-section">
          <small>
            {tr(
              `Results for “${result.query}” · saved ~${result.estimated_tokens_saved || 0} tok`,
              `Kết quả cho “${result.query}” · tiết kiệm ~${result.estimated_tokens_saved || 0} tok`,
            )}
          </small>
          {(result.nodes || []).map((n: EventData) => (
            <div className="graph-node-row" key={n.id}>
              <code>{n.kind}</code>
              <span className="grow ellipsis">{n.label}</span>
              <small>
                {n.file}:{n.line}
              </small>
            </div>
          ))}
        </div>
      )}
      {(overview?.godNodes?.length ?? 0) > 0 && (
        <div className="graph-section">
          <small>{tr('God nodes (most connected)', 'God nodes (kết nối nhiều nhất)')}</small>
          {(overview?.godNodes || []).slice(0, 10).map((n: EventData) => (
            <button
              type="button"
              className="graph-node-row"
              key={n.id}
              onClick={() => {
                setQuery(n.label)
                void rpc('graph_query', { root, thread: current, query: n.label, mode: 'bfs' }).then(
                  setResult,
                )
              }}
            >
              <code>{n.degree}</code>
              <span className="grow ellipsis">{n.label}</span>
              <small className="ellipsis">{n.file}</small>
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

function MemoryPanel() {
  const { root, current, toast } = useApp()
  const [sub, setSub] = useState<'memory' | 'pad' | 'rules'>('memory')
  const [memories, setMemories] = useState<Row[]>([])
  const [key, setKey] = useState('')
  const [content, setContent] = useState('')
  const [pad, setPad] = useState('')
  const [rules, setRules] = useState('')
  const [ruleScope, setRuleScope] = useState<'workspace' | 'global'>('workspace')

  const loadMemories = () =>
    rpc('memory_list', { root, thread: current })
      .then((rows) => setMemories(rows || []))
      .catch(() => {})

  useEffect(() => {
    let active = true
    if (sub === 'memory') void loadMemories()
    if (sub === 'pad')
      void rpc('scratchpad_read', { root, thread: current, scope: 'thread' })
        .then((r) => {
          if (active) setPad(r?.content || '')
        })
        .catch(() => {})
    if (sub === 'rules')
      void rpc('rules_read', { root, thread: current })
        .then((r) => {
          if (active) setRules(ruleScope === 'global' ? r?.global || '' : r?.workspace || '')
        })
        .catch(() => {})
    return () => {
      active = false
    }
  }, [sub, root, current, ruleScope])

  return (
    <div className="memory-panel">
      <div className="seg-control">
        <button type="button" className={sub === 'memory' ? 'on' : ''} onClick={() => setSub('memory')}>
          {tr('Memory', 'Bộ nhớ')}
        </button>
        <button type="button" className={sub === 'pad' ? 'on' : ''} onClick={() => setSub('pad')}>
          Scratchpad
        </button>
        <button type="button" className={sub === 'rules' ? 'on' : ''} onClick={() => setSub('rules')}>
          Rules
        </button>
      </div>
      {sub === 'memory' && (
        <>
          <form
            className="memory-form"
            onSubmit={async (e) => {
              e.preventDefault()
              if (!key.trim() || !content.trim()) return
              await rpc('memory_save', {
                root,
                thread: current,
                item: {
                  key: key.trim(),
                  content: content.trim(),
                  scope: root ? 'workspace' : 'global',
                  category: 'fact',
                },
              })
              setKey('')
              setContent('')
              toast(tr('Memory saved', 'Đã lưu bộ nhớ'))
              void loadMemories()
            }}
          >
            <input
              placeholder={tr('Key (e.g. test_cmd)', 'Khóa (vd: test_cmd)')}
              value={key}
              onChange={(e) => setKey(e.target.value)}
            />
            <textarea
              rows={2}
              placeholder={tr('Cross-session memory content…', 'Nội dung ghi nhớ liên phiên…')}
              value={content}
              onChange={(e) => setContent(e.target.value)}
            />
            <button type="submit" className="secondary">
              <Plus size={13} /> {tr('Save memory', 'Lưu bộ nhớ')}
            </button>
          </form>
          <div className="memory-list">
            {memories.map((m) => (
              <div className="memory-row" key={m.id}>
                <div className="flex">
                  <strong>{m.key}</strong>
                  <span className="role-pill">{m.scope}</span>
                  <button
                    type="button"
                    className="icon"
                    title={tr('Delete', 'Xóa')}
                    onClick={async () => {
                      await rpc('memory_delete', { id: m.id })
                      void loadMemories()
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
                <small>{m.content}</small>
              </div>
            ))}
            {!memories.length && (
              <p className="muted">
                {tr('No cross-session memories yet.', 'Chưa có bộ nhớ liên phiên nào.')}
              </p>
            )}
          </div>
        </>
      )}
      {sub === 'pad' && (
        <div className="memory-form">
          <small>
            {tr(
              'Temporary working notes (persisted per chat).',
              'Ghi chú làm việc tạm thời (persist theo cuộc chat).',
            )}
          </small>
          <textarea
            rows={10}
            value={pad}
            onChange={(e) => setPad(e.target.value)}
            placeholder={tr(
              'Progress notes, hypotheses, temp IDs…',
              'Ghi chú tiến độ, giả thuyết, ID tạm…',
            )}
          />
          <button
            type="button"
            className="primary"
            onClick={async () => {
              await rpc('scratchpad_write', {
                root,
                thread: current,
                scope: 'thread',
                mode: 'replace',
                content: pad,
              })
              toast(tr('Scratchpad saved', 'Đã lưu Scratchpad'))
            }}
          >
            {tr('Save Scratchpad', 'Lưu Scratchpad')}
          </button>
        </div>
      )}
      {sub === 'rules' && (
        <div className="memory-form">
          <div className="seg-control">
            <button
              type="button"
              className={ruleScope === 'workspace' ? 'on' : ''}
              onClick={() => setRuleScope('workspace')}
            >
              AGENTS.md
            </button>
            <button
              type="button"
              className={ruleScope === 'global' ? 'on' : ''}
              onClick={() => setRuleScope('global')}
            >
              {tr('Global', 'Toàn cục')}
            </button>
          </div>
          <textarea
            rows={10}
            value={rules}
            onChange={(e) => setRules(e.target.value)}
            placeholder={tr('# Rules for Codey Agent…', '# Quy tắc cho Codey Agent…')}
          />
          <button
            type="button"
            className="primary"
            disabled={ruleScope === 'workspace' && !root}
            onClick={async () => {
              try {
                await rpc('rules_save', {
                  root,
                  thread: current,
                  scope: ruleScope,
                  name: 'AGENTS.md',
                  content: rules,
                })
                toast(tr('Rules saved', 'Đã lưu quy tắc'))
              } catch (e) {
                toast(message(e))
              }
            }}
          >
            {tr('Save rules', 'Lưu quy tắc')}
          </button>
        </div>
      )}
    </div>
  )
}

function Skills() {
  const { insertDraft, panel, root, current } = useApp()
  const [items, setItems] = useState<EventData[]>([])
  const [error, setError] = useState('')
  const [filter, setFilter] = useState('')
  useEffect(() => {
    rpc('skills', { root, thread: current })
      .then(setItems)
      .catch((e) => setError(message(e)))
  }, [root, current])
  const visible = items.filter((s) =>
    (s.id + ' ' + s.name + ' ' + s.vi).toLowerCase().includes(filter.toLowerCase().trim()),
  )
  return (
    <div className="skill-list">
      <input
        type="search"
        aria-label={tr('Search skills', 'Tìm kỹ năng')}
        placeholder={tr('Search skills', 'Tìm kỹ năng')}
        value={filter}
        onChange={(e) => setFilter(e.target.value)}
      />
      {error || (items.length > 0 && !visible.length && tr('No matches', 'Không có kết quả'))}
      {visible.map((s) => (
        <div className="skill-item" key={s.id}>
          <details>
            <summary>
              {tr(s.name, s.vi)} <code>{s.id}</code>
            </summary>
            <p>{s.steps}</p>
          </details>
          <button
            className="icon"
            title={tr('Use skill', 'Dùng kỹ năng') + ' · ' + s.id}
            onClick={() => {
              insertDraft('/skill ' + s.id + ' ')
              if (innerWidth <= 1100) panel()
            }}
          >
            <ArrowUpRight size={16} />
          </button>
        </div>
      ))}
    </div>
  )
}
function VaultPanel() {
  const { current, data, project, toast, browserThread } = useApp()
  const [entries, setEntries] = useState<Row[]>([])
  const [name, setName] = useState('')
  const [value, setValue] = useState('')
  const [note, setNote] = useState('')
  const [scope, setScope] = useState<'thread' | 'project'>('thread')
  const [saving, setSaving] = useState(false)
  const threadId = data.threads.some((t) => t.id === current) ? current : browserThread
  const projectId = project?.id || ''
  const load = () =>
    rpc('vault_list', { thread: threadId, projectId })
      .then((res) => setEntries(res?.entries || []))
      .catch((e) => toast(message(e)))
  useEffect(() => {
    let active = true
    rpc('vault_list', { thread: threadId, projectId })
      .then((res) => {
        if (active) setEntries(res?.entries || [])
      })
      .catch((e) => {
        if (active) toast(message(e))
      })
    return () => {
      active = false
    }
  }, [threadId, projectId])
  async function saveSecret(e: FormEvent) {
    e.preventDefault()
    if (!name.trim() || !value) {
      toast(tr('Enter a variable name and secret value.', 'Nhập tên biến và giá trị bí mật.'))
      return
    }
    const chosen = scope === 'project' && projectId ? 'project' : 'thread'
    if (chosen === 'thread' && !threadId) {
      toast(tr('Send a message first to start this chat.', 'Hãy gửi tin nhắn trước để bắt đầu chat.'))
      return
    }
    setSaving(true)
    try {
      await rpc('vault_save', {
        thread: threadId,
        projectId,
        item: { name: name.trim(), scope: chosen, value, note: note.trim() },
      })
      setName('')
      setValue('')
      setNote('')
      await load()
      toast(tr('Secret saved. Values stay hidden.', 'Đã lưu bí mật. Giá trị được giữ kín.'))
    } catch (err) {
      toast(message(err))
    } finally {
      setSaving(false)
    }
  }
  async function removeSecret(id: string) {
    try {
      await rpc('vault_delete', { thread: threadId, projectId, id })
      setEntries((items) => items.filter((item) => item.id !== id))
      toast(tr('Vault entry deleted', 'Đã xóa mục vault'))
    } catch (err) {
      toast(message(err))
    }
  }
  return (
    <div className="memory-panel vault-panel">
      <small className="muted">
        {tr(
          'Stored locally with OS encryption. Values are write-only: they are never shown here, sent to the AI, or written to logs. The agent can only inject names into command environment variables with vault_inject.',
          'Lưu cục bộ với mã hóa hệ điều hành. Giá trị chỉ ghi: không hiển thị ở đây, không gửi cho AI và không ghi vào log. Agent chỉ có thể inject tên biến vào biến môi trường của lệnh qua vault_inject.',
        )}
      </small>
      <form className="memory-form" onSubmit={saveSecret}>
        <input
          placeholder={tr('Variable name (e.g. API_KEY)', 'Tên biến (vd: API_KEY)')}
          value={name}
          onChange={(e) => setName(e.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
        <input
          type="password"
          placeholder={tr('Secret value (hidden)', 'Giá trị bí mật (ẩn)')}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          autoComplete="new-password"
          spellCheck={false}
        />
        <input
          placeholder={tr('Note (optional)', 'Ghi chú (tùy chọn)')}
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
        <div className="flex">
          <select
            aria-label={tr('Vault scope', 'Phạm vi vault')}
            value={scope}
            onChange={(e) => setScope(e.target.value as 'thread' | 'project')}
          >
            <option value="thread">{tr('This chat', 'Chat này')}</option>
            {projectId && <option value="project">{tr('Whole project', 'Cả dự án')}</option>}
          </select>
          <div className="grow" />
          <button type="submit" className="primary" disabled={saving}>
            <Plus size={13} /> {tr('Save secret', 'Lưu bí mật')}
          </button>
        </div>
      </form>
      <div className="memory-list">
        {entries.map((entry) => (
          <div className="memory-row" key={entry.id}>
            <div className="flex">
              <strong>{entry.name}</strong>
              <span className="role-pill">
                {entry.scope === 'project' ? tr('Project', 'Dự án') : tr('Chat', 'Chat')}
              </span>
              <div className="grow" />
              <button
                type="button"
                className="icon"
                title={tr('Delete', 'Xóa')}
                onClick={() => void removeSecret(entry.id)}
              >
                <Trash2 size={13} />
              </button>
            </div>
            <small>
              {entry.note ? entry.note + ' · ' : ''}
              {entry.updated ? new Date(entry.updated).toLocaleString(uiLocale()) : ''}
            </small>
          </div>
        ))}
        {!entries.length && (
          <p className="muted">
            {tr(
              'No vault secrets for this chat or project yet.',
              'Chưa có bí mật vault cho chat hoặc dự án này.',
            )}
          </p>
        )}
      </div>
    </div>
  )
}

export function Panel({ tab, files }: { tab: string; files: Attachment[] }) {
  const { panel, popup, ordered, root } = useApp()
  const needsRoot = tab === 'files' || tab === 'changes' || tab === 'git' || tab === 'graph'

  const [expanded, expand] = useState(false)
  const [width, resize] = useState(() => Number(localStorage.getItem('codey.dock.width')) || 0)
  const entries = [
    ['files', FolderOpen, tr('Files', 'Tệp')],
    ['graph', Network, tr('Graph', 'Đồ thị')],
    ['subagents', BotIcon, 'Subagents'],
    ['browser', Globe, 'Web'],
    ['skills', BookOpen, tr('Skills', 'Kỹ năng')],
    ['memory', Brain, tr('Memory', 'Bộ nhớ')],
    ['vault', KeyRound, tr('Vault', 'Két bí mật')],
    ['changes', GitCompareArrows, tr('Changes', 'Thay đổi')],
    ['git', GitBranch, 'Git'],
    ['tasks', SquareCheckBig, tr('Tasks', 'Việc')],
  ] as const
  function changeWidth(w: number) {
    const value = Math.max(352, Math.min(innerWidth - 460, Math.round(w)))
    resize(value)
    localStorage.setItem('codey.dock.width', String(value))
  }
  useEffect(() => {
    function escape(e: KeyboardEvent) {
      if (
        e.key !== 'Escape' ||
        e.defaultPrevented ||
        document.querySelector('dialog[open],:popover-open') ||
        (e.target as HTMLElement)?.closest('input,textarea,[contenteditable]')
      )
        return
      if (expanded) expand(false)
      else panel()
    }
    window.addEventListener('keydown', escape)
    return () => window.removeEventListener('keydown', escape)
  }, [expanded, panel])
  return (
    <div
      className={'work-panel tab-' + tab + (expanded ? ' expanded' : '')}
      style={
        {
          '--dock-width': width ? width + 'px' : tab === 'browser' ? '49vw' : '34vw',
        } as React.CSSProperties
      }
    >
      <div
        className="dock-grip"
        role="separator"
        aria-orientation="vertical"
        aria-label={tr('Resize panel', 'Đổi độ rộng bảng')}
        tabIndex={0}
        onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
        onPointerMove={(e) => {
          if (e.currentTarget.hasPointerCapture(e.pointerId)) changeWidth(innerWidth - e.clientX)
        }}
        onDoubleClick={() => {
          resize(0)
          localStorage.removeItem('codey.dock.width')
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
            e.preventDefault()
            changeWidth(e.currentTarget.parentElement!.offsetWidth + (e.key === 'ArrowLeft' ? 32 : -32))
          }
        }}
      />
      <div className="dock-heading">
        <strong>{entries.find(([id]) => id === tab)?.[2]}</strong>
        <div className="grow" />
        <button
          className="icon dock-expand"
          title={expanded ? tr('Restore panel', 'Thu nhỏ bảng') : tr('Expand panel', 'Phóng lớn bảng')}
          onClick={() => expand(!expanded)}
        >
          {expanded ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
        </button>
        <button className="icon" title={tr('Close panel', 'Đóng bảng')} onClick={() => panel()}>
          <X size={17} />
        </button>
      </div>
      <div className="panel-tabs">
        {entries.map(([id, Icon, label]) => (
          <button
            key={id}
            title={label}
            aria-label={label}
            aria-pressed={tab === id}
            className={tab === id ? 'on' : ''}
            onClick={() => panel(id)}
          >
            <Icon size={16} />
            <span>{label}</span>
          </button>
        ))}
      </div>
      <div className="panel-content" key={tab}>
        {tab === 'skills' ? (
          <Skills />
        ) : tab === 'tasks' ? (
          <>
            <div className="flex">
              <strong>{tr('Open tasks', 'Việc đang mở')}</strong>
              <button
                className="icon"
                title={tr('Add task', 'Thêm việc')}
                onClick={() => popup('task', newTask())}
              >
                <Plus />
              </button>
            </div>
            {ordered
              .filter((t) => !t.done && !t.archived)
              .map((t) => (
                <TaskRow key={t.id} task={t} compact />
              ))}
            {!ordered.some((t) => !t.done && !t.archived) && (
              <p>{tr('All tasks completed.', 'Đã xong mọi việc.')}</p>
            )}
          </>
        ) : tab === 'browser' ? (
          <BrowserPanel />
        ) : tab === 'subagents' ? (
          <SubagentsPanel />
        ) : tab === 'memory' ? (
          <MemoryPanel />
        ) : tab === 'vault' ? (
          <VaultPanel />
        ) : needsRoot && !root ? (
          <div className="folder-empty">
            <FolderOpen />
            <p>{tr('No folder selected.', 'Chưa chọn thư mục.')}</p>
            <button className="primary" onClick={() => popup('folder')}>
              {tr('Select folder', 'Chọn thư mục')}
            </button>
          </div>
        ) : tab === 'files' ? (
          <Files files={files} />
        ) : tab === 'graph' ? (
          <GraphPanel />
        ) : tab === 'git' ? (
          <GitPanel />
        ) : (
          <Changes />
        )}
      </div>
    </div>
  )
}
