import { useRef, useState, type ReactNode } from 'react'
import {
  Circle,
  CircleDot,
  CircleCheck,
  Check,
  Plus,
  CalendarDays,
  Flag,
  Trash2,
  ArrowUpRight,
  MessageSquarePlus,
  ArrowDownWideNarrow,
  ChevronDown,
  ChevronRight,
  Folder,
  List,
  ListChecks,
  Columns3,
  X,
} from 'lucide-react'
import { localDay, message, newTask, type Row, defaultTags, uid } from './api'
import { useApp, Dialog } from './state'
import { tr, uiLocale } from './i18n'
import './tasks.css'

const getPriorities = () => [tr('Low', 'Thấp'), tr('Medium', 'Vừa'), tr('High', 'Cao')]
const colors = ['#80c6fd', '#ffbf69', '#fc827e']
const getStages = () => [
  { status: 'todo' as const, title: tr('To do', 'Cần làm'), Icon: Circle },
  { status: 'doing' as const, title: tr('In progress', 'Đang làm'), Icon: CircleDot },
  { status: 'done' as const, title: tr('Done', 'Đã xong'), Icon: CircleCheck },
]
type Status = 'todo' | 'doing' | 'done'
type Subtask = { id: string; title: string; done: boolean }
const sortKeys = ['priority', 'due', 'updated', 'title'] as const
const sortLabel = (k: string) => {
  switch (k) {
    case 'due':
    case 'Hạn gần nhất':
      return tr('Due soonest', 'Hạn gần nhất')
    case 'updated':
    case 'Mới cập nhật':
      return tr('Recently updated', 'Mới cập nhật')
    case 'title':
    case 'Tên A–Z':
      return tr('Title A–Z', 'Tên A–Z')
    default:
      return tr('Priority', 'Ưu tiên')
  }
}
const normalizeSort = (v?: string) => {
  if (v === 'due' || v === 'Hạn gần nhất') return 'due'
  if (v === 'updated' || v === 'Mới cập nhật') return 'updated'
  if (v === 'title' || v === 'Tên A–Z') return 'title'
  return 'priority'
}

// Older tasks only stored done. Always update both fields on state transitions.
function statusOf(t: Row): Status {
  if (t.done ?? t.status === 'done') return 'done'
  return t.status === 'doing' ? 'doing' : 'todo'
}
function withStatus(t: Row, status: Status): Row {
  return { ...t, status, done: status === 'done' }
}
function subtasks(t: Row): Subtask[] {
  return Array.isArray(t.subtasks) ? t.subtasks : []
}

export const tagColor = (s: string) => {
  const known = ['Codey', 'Personal', 'Explore', 'Cá nhân', 'Khám phá']
  const idx = known.indexOf(s)
  return ['#b5a1ff', '#78caed', '#f1b272', '#6fcab7', '#ee8cad'][
    idx >= 0 ? (idx >= 3 ? idx - 2 : idx) : (s.charCodeAt(0) || 0) % 5
  ]
}
function due(s: string) {
  return !s
    ? ''
    : s === localDay()
      ? tr('Today', 'Hôm nay')
      : s === localDay(1)
        ? tr('Tomorrow', 'Ngày mai')
        : s === localDay(-1)
          ? tr('Yesterday', 'Hôm qua')
          : s
              .split('-')
              .reverse()
              .slice(0, s.startsWith(localDay().slice(0, 4)) ? 2 : 3)
              .join('/')
}
function TaskDetails({ task: t, compact = false }: { task: Row; compact?: boolean }) {
  const steps = subtasks(t)
  const complete = steps.filter((s) => s.done).length
  const priority = colors[t.priority] ?? colors[1]
  const priorities = getPriorities()
  return (
    <>
      {steps.length > 0 && (
        <span
          className="task-steps"
          title={tr(
            `${complete} / ${steps.length} subtasks done`,
            complete + ' / ' + steps.length + ' việc con đã xong',
          )}
        >
          <ListChecks size={15} />
          {complete}/{steps.length}
        </span>
      )}
      {!!t.tag && (
        <span className="tag" title={t.tag}>
          <i style={{ background: tagColor(t.tag) }} />
          <span className="ellipsis">{t.tag}</span>
        </span>
      )}
      {(!compact || t.date < localDay()) && t.date && (
        <span
          className={'date ' + (t.date < localDay() && !t.done ? 'danger' : '')}
          title={t.date + (t.dueTime ? ' ' + t.dueTime : '')}
        >
          <CalendarDays />
          {due(t.date)}
          {t.dueTime ? ' ' + t.dueTime : ''}
        </span>
      )}
      {t.recurrence && (
        <span className="role-pill" title={tr('Repeats: ', 'Lặp lại: ') + t.recurrence}>
          ↻
        </span>
      )}
      {Array.isArray(t.dependsOn) && t.dependsOn.length > 0 && !t.done && (
        <span
          className="role-pill"
          title={tr(
            `Depends on ${t.dependsOn.length} tasks`,
            'Phụ thuộc ' + t.dependsOn.length + ' việc',
          )}
        >
          ⛓ {t.dependsOn.length}
        </span>
      )}
      <span className="flag" title={tr('Priority ', 'Ưu tiên ') + priorities[t.priority]}>
        <Flag size={15} color={priority} fill={priority + '33'} />
      </span>
    </>
  )
}

function StagePicker({ task }: { task: Row }) {
  const { save } = useApp()
  const stages = getStages()
  const { Icon, status, title } = stages.find((s) => s.status === statusOf(task))!
  return (
    <label
      className={'task-select task-stage ' + status}
      title={tr('Change status · ', 'Đổi trạng thái · ') + title}
    >
      <Icon size={15} />
      <span>{title}</span>
      <ChevronDown size={12} />
      <select
        aria-label={tr('Status for ', 'Trạng thái của ') + task.title}
        value={status}
        onChange={(e) => save('tasks', withStatus(task, e.target.value as Status))}
      >
        {stages.map((s) => (
          <option key={s.status} value={s.status}>
            {s.title}
          </option>
        ))}
      </select>
    </label>
  )
}

export function TaskRow({ task: t, compact = false }: { task: Row; compact?: boolean }) {
  const { save, popup } = useApp()
  const status = statusOf(t)
  const done = status === 'done'
  return (
    <div className={'task-row ' + (done ? 'complete ' : '') + (compact ? 'compact' : '')}>
      <button
        role="checkbox"
        aria-checked={done}
        className="checkbox"
        title={done ? tr('Reopen', 'Mở lại') : tr('Complete', 'Hoàn thành')}
        aria-label={t.title}
        onClick={() => save('tasks', withStatus(t, done ? 'todo' : 'done'))}
      >
        <span>{done && <Check strokeWidth={3} />}</span>
      </button>
      <button className="task-body" onClick={() => popup('task', t)}>
        <span className="task-title ellipsis" title={t.title}>
          {t.title}
        </span>
        {compact && status === 'doing' && (
          <CircleDot size={14} className="doing-mark" aria-label={tr('In progress', 'Đang làm')} />
        )}
        <TaskDetails task={t} compact={compact} />
      </button>
      {!compact && <StagePicker task={t} />}
    </div>
  )
}
export function Today() {
  const { project, ordered, nav, popup, save, toast } = useApp()
  const [title, setTitle] = useState('')
  const [saving, setSaving] = useState(false)
  const due = project
    ? ordered.filter((t) => !t.archived)
    : ordered.filter(
        (t) => !t.archived && t.date && t.date <= localDay() && (!t.done || t.date === localDay()),
      )
  const left = due.filter((t) => !t.done).length
  return (
    <section className="today" data-complete={!!due.length && left === 0}>
      <div className="flex today-head">
        <button className="heading-link" onClick={() => nav('tasks')}>
          {due.length ? (
            <span className="day-progress" aria-hidden>
              <svg viewBox="0 0 24 24" width="20" height="20" fill="none" strokeWidth="2.5">
                <circle cx="12" cy="12" r="9" stroke="var(--border)" />
                <circle
                  cx="12"
                  cy="12"
                  r="9"
                  stroke="currentColor"
                  strokeLinecap="round"
                  pathLength="100"
                  strokeDasharray="100"
                  strokeDashoffset={due.length ? (left / due.length) * 100 : 100}
                />
              </svg>
            </span>
          ) : (
            <CalendarDays size={17} />
          )}
          {project ? tr('To-do', 'Việc cần làm') : tr('Today', 'Việc hôm nay')}
          {!!due.length && (
            <span className="count">
              {due.length - left}/{due.length}
            </span>
          )}
        </button>
        <div className="actions">
          <button className="subtle" onClick={() => nav('tasks')}>
            {tr('View all', 'Xem tất cả')}
            <ChevronRight size={14} />
          </button>
          {!!due.length && (
            <>
              <span className="sep" />
              <button
                className="icon"
                title={tr('Add task', 'Thêm việc')}
                onClick={() => popup('task', newTask())}
              >
                <Plus size={18} />
              </button>
            </>
          )}
        </div>
      </div>
      <div className="today-list">
        {due.slice(0, 3).map((t) => (
          <TaskRow key={t.id} task={t} compact />
        ))}
        {(!due.length || project) && (
          <form
            className="quick-todo"
            onSubmit={async (e) => {
              e.preventDefault()
              if (!title.trim() || saving) return
              setSaving(true)
              try {
                await save('tasks', newTask(title.trim()))
                setTitle('')
              } catch (e) {
                toast(message(e))
              } finally {
                setSaving(false)
              }
            }}
          >
            <Plus size={17} />
            <input
              aria-label={tr("Quick add today's task", 'Thêm nhanh việc hôm nay')}
              maxLength={240}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              disabled={saving}
              placeholder={
                project
                  ? tr('Add a task', 'Thêm việc')
                  : tr('Add a task for today', 'Thêm việc cho hôm nay')
              }
            />
            <button
              type="submit"
              className="icon"
              title={tr('Save task', 'Lưu việc')}
              disabled={!title.trim() || saving}
            >
              <Check size={16} />
            </button>
          </form>
        )}
      </div>
    </section>
  )
}
function TaskBoard({ tasks, add }: { tasks: Row[]; add: (status: Status) => void }) {
  const { popup, save, toast } = useApp()
  const [dragged, setDragged] = useState('')
  const [target, setTarget] = useState<Status>()
  function endDrag() {
    setDragged('')
    setTarget(undefined)
  }
  const stages = getStages()
  return (
    <div className="task-board">
      {stages.map(({ status, title, Icon }) => {
        const group = tasks.filter((task) => statusOf(task) === status)
        return (
          <section
            key={status}
            aria-label={title}
            data-status={status}
            className={'task-lane ' + status + (target === status ? ' is-target' : '')}
            onDragOver={(e) => {
              if (!dragged) return
              e.preventDefault()
              e.dataTransfer.dropEffect = 'move'
              setTarget(status)
            }}
            onDragLeave={(e) => {
              if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) {
                setTarget(undefined)
              }
            }}
            onDrop={async (e) => {
              if (!dragged) return
              e.preventDefault()
              const task = tasks.find((t) => t.id === dragged)
              endDrag()
              if (!task || statusOf(task) === status) return
              await save('tasks', withStatus(task, status))
              toast(tr(`Moved to “${title}”`, 'Đã chuyển sang “' + title + '”'))
            }}
          >
            <div className="flex lane-head">
              <h2>
                <Icon size={16} />
                {title}
                <span className="count">{group.length}</span>
              </h2>
              <button
                className="icon"
                title={tr('Add to ', 'Thêm vào ') + title}
                onClick={() => add(status)}
              >
                <Plus size={16} />
              </button>
            </div>
            {group.map((t) => (
              <article
                className={'task-card' + (t.id === dragged ? ' is-moving' : '')}
                draggable
                key={t.id}
                onDragStart={(e) => {
                  e.dataTransfer.effectAllowed = 'move'
                  e.dataTransfer.setData('application/x-codey-task', t.id)
                  setDragged(t.id)
                }}
                onDragEnd={endDrag}
              >
                <StagePicker task={t} />
                <button className="task-card-open" onClick={() => popup('task', t)}>
                  <span className="task-title">{t.title}</span>
                  {t.note && <span className="task-excerpt">{t.note}</span>}
                  <span className="task-card-info">
                    <TaskDetails task={t} />
                  </span>
                </button>
              </article>
            ))}
            {!group.length && (
              <button className="task-lane-add" onClick={() => add(status)}>
                <Plus size={15} />
                {tr('Add task', 'Thêm việc')}
              </button>
            )}
          </section>
        )
      })}
    </div>
  )
}

function TaskSelect({
  label,
  value,
  options,
  format,
  onChange,
  children,
}: {
  label: string
  value: string
  options: string[]
  format?: (v: string) => string
  onChange: (s: string) => void
  children: ReactNode
}) {
  const show = (v: string) => (format ? format(v) : v || tr('All tags', 'Tất cả nhãn'))
  return (
    <label className="task-select" title={label}>
      {children}
      <span className="ellipsis">{show(value)}</span>
      <ChevronDown size={13} />
      <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map((opt) => (
          <option key={opt} value={opt}>
            {show(opt)}
          </option>
        ))}
      </select>
    </label>
  )
}

export function TaskPage() {
  const { data, ordered, tag, popup, nav, compose, settings, busy } = useApp()
  const priorities = getPriorities()
  const board = data.settings.taskView === 'board'
  const sort = normalizeSort(data.settings.taskSort)
  const [listFilter, setListFilter] = useState('open')
  const [boardFilter, setBoardFilter] = useState('all')
  const filter = board ? boardFilter : listFilter
  const filterKeys = board
    ? ['all', 'today', 'upcoming', 'nodate', 'archived']
    : ['open', 'today', 'upcoming', 'done', 'archived', 'all']
  const filterLabel = (f: string) => {
    switch (f) {
      case 'open':
        return tr('Open', 'Mở')
      case 'today':
        return tr('Today', 'Hôm nay')
      case 'upcoming':
        return tr('Upcoming', 'Sắp tới')
      case 'nodate':
        return tr('No date', 'Chưa có hạn')
      case 'done':
        return tr('Done', 'Đã xong')
      case 'archived':
        return tr('Archived', 'Đã lưu trữ')
      default:
        return tr('All', 'Tất cả')
    }
  }
  const projects = [...new Set<string>([tag, ...ordered.map((t) => t.tag)].filter(Boolean))].sort(
    (a, b) => a.localeCompare(b, uiLocale()),
  )
  const items = ordered.filter(
    (t) => (!tag || t.tag === tag) && (filter === 'archived' ? !!t.archived : !t.archived),
  )
  const done = items.filter((t) => t.done).length
  const today = localDay()
  const visible = items.filter((t) => {
    if (filter === 'archived') return !!t.archived
    if (filter === 'all') return true
    if (filter === 'done') return t.done
    if (!board && t.done) return false
    if (filter === 'today') return t.date && t.date <= today
    if (filter === 'upcoming') return t.date > today
    if (filter === 'nodate') return !t.date
    return true
  })
  if (sort === 'updated') visible.sort((a, b) => (b.updated || 0) - (a.updated || 0))
  if (sort === 'due') {
    visible.sort((a, b) =>
      a.date && b.date ? a.date.localeCompare(b.date) : Number(!!b.date) - Number(!!a.date),
    )
  }
  if (sort === 'title') visible.sort((a, b) => a.title.localeCompare(b.title, uiLocale()))
  const open = visible.filter((t) => !t.done)
  function add(status: Status = 'todo') {
    const t = newTask('', tag)
    if (filter === 'upcoming') t.date = localDay(1)
    if (filter === 'nodate') t.date = ''
    if (filter === 'done') setListFilter('open')
    popup('task', withStatus(t, status))
  }
  return (
    <div className={'page tasks-page' + (board ? ' board-view' : '')}>
      <div className="flex tasks-head">
        <h1 className="ellipsis" title={tag}>
          {tag || tr('Tasks', 'Việc cần làm')}
        </h1>
        <div className="view-toggle" role="group" aria-label={tr('View mode', 'Kiểu hiển thị')}>
          <button
            aria-pressed={!board}
            title={tr('List', 'Danh sách')}
            aria-label={tr('List', 'Danh sách')}
            onClick={() => settings({ taskView: 'list' })}
          >
            <List size={16} />
            <span>{tr('List', 'Danh sách')}</span>
          </button>
          <button
            aria-pressed={board}
            title={tr('Board', 'Bảng')}
            aria-label={tr('Board', 'Bảng')}
            onClick={() => settings({ taskView: 'board' })}
          >
            <Columns3 size={16} />
            <span>{tr('Board', 'Bảng')}</span>
          </button>
        </div>
        <button className="primary" onClick={() => add()}>
          <Plus />
          {tr('Add task', 'Thêm việc')}
        </button>
      </div>
      <div className="meta">
        <span>
          {done} / {items.length} {tr('completed', 'đã hoàn thành')}
        </span>
        {tag && (
          <button className="link" onClick={() => nav('tasks')}>
            {tr('All tags', 'Tất cả nhãn')}
          </button>
        )}
      </div>
      <div className="progress">
        <div style={{ width: (100 * done) / Math.max(1, items.length) + '%' }} />
      </div>
      <div className="tasks-tools">
        <div className="filters">
          {filterKeys.map((f) => (
            <button
              className={filter === f ? 'selected' : ''}
              aria-pressed={filter === f}
              onClick={() => (board ? setBoardFilter(f) : setListFilter(f))}
              key={f}
            >
              {filterLabel(f)}
            </button>
          ))}
        </div>
        <div className="tasks-organize">
          <TaskSelect
            label={tr('Filter by tag', 'Lọc theo nhãn')}
            value={tag}
            options={['', ...projects]}
            onChange={(v) => nav('tasks', v)}
          >
            <Folder size={15} style={tag ? { color: tagColor(tag) } : undefined} />
          </TaskSelect>
          <TaskSelect
            label={tr('Sort by', 'Sắp xếp theo')}
            value={sort}
            options={[...sortKeys]}
            format={sortLabel}
            onChange={(v) => settings({ taskSort: v })}
          >
            <ArrowDownWideNarrow size={15} />
          </TaskSelect>
        </div>
      </div>
      {board ? (
        <TaskBoard tasks={visible} add={add} />
      ) : visible.length ? (
        visible.map((t) => <TaskRow key={t.id} task={t} />)
      ) : (
        <div className="empty">
          <CircleCheck />
          {tr('No tasks in this view.', 'Không có việc trong mục này.')}
        </div>
      )}
      <div className="flex foot">
        <button className="inline-add" onClick={() => add()}>
          <Plus />
          {tr('Add task', 'Thêm việc')}
        </button>
        {!!open.length && (
          <button
            className="subtle"
            disabled={busy}
            onClick={() =>
              compose(
                tr(
                  'Plan out these tasks by priority.\n',
                  'Lập kế hoạch cho các việc sau theo mức độ ưu tiên.\n',
                ) +
                  open
                    .map(
                      (t) =>
                        '- ' + t.title + ' · ' + priorities[t.priority] + (t.date ? ' · ' + t.date : ''),
                    )
                    .join('\n'),
                'plan',
              )
            }
          >
            {tr('Create plan', 'Lập kế hoạch')}
            <ArrowUpRight />
          </button>
        )}
      </div>
    </div>
  )
}

function handoff(task: Row) {
  const priorities = getPriorities()
  const remaining = subtasks(task).filter((s) => !s.done)
  return [
    tr(`Help me complete the task “${task.title}”.`, 'Giúp tôi thực hiện việc “' + task.title + '”.'),
    [
      task.tag,
      task.date && tr('Due ', 'Hạn ') + task.date,
      tr('Priority ', 'Ưu tiên ') + priorities[task.priority].toLowerCase(),
    ]
      .filter(Boolean)
      .join(' · '),
    task.note,
    remaining.length
      ? tr('Remaining subtasks\n', 'Việc con chưa xong\n') +
        remaining.map((s) => '- [ ] ' + s.title).join('\n')
      : '',
    tr('Task ID ', 'Mã công việc ') + task.id,
  ]
    .filter(Boolean)
    .join('\n')
}

export function TaskDialog({ item }: { item: Row }) {
  const [t, set] = useState(item)
  const [step, setStep] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const { data, save, popup, compose, busy } = useApp()
  const exists = data.tasks.some((v) => v.id === t.id)
  const change = (key: string, value: unknown) => set({ ...t, [key]: value })
  const steps = subtasks(t)
  const append = () => [...steps, { id: uid(), title: step.trim(), done: false }]
  function addStep() {
    if (!step.trim()) return
    change('subtasks', append())
    setStep('')
    input.current?.focus()
  }
  function editStep(index: number, patch: Partial<Subtask>) {
    change(
      'subtasks',
      steps.map((s, i) => (i === index ? { ...s, ...patch } : s)),
    )
  }
  async function submit(assign = false) {
    if (!t.title.trim() || pending || (assign && busy)) return
    setPending(true)
    setError('')
    const updated = withStatus(
      {
        ...t,
        title: t.title.trim(),
        tag: t.tag?.trim() || '',
        subtasks: (step.trim() ? append() : steps)
          .map((s) => ({ ...s, title: s.title.trim() }))
          .filter((s) => s.title),
      },
      statusOf(t),
    )
    try {
      const saved = await save('tasks', updated)
      popup()
      if (assign) compose(handoff(saved), 'agent')
    } catch (e) {
      setError(message(e))
      setPending(false)
    }
  }
  const priorities = getPriorities()
  const stages = getStages()
  const tags = defaultTags()
  return (
    <Dialog
      title={exists ? tr('Task details', 'Chi tiết công việc') : tr('Add task', 'Thêm việc')}
      close={() => !pending && popup()}
    >
      <form
        className="task-form"
        onSubmit={(e) => {
          e.preventDefault()
          submit()
        }}
      >
        <label>
          {tr('Title', 'Tên công việc')}
          <input
            autoFocus
            maxLength={400}
            required
            value={t.title}
            onChange={(e) => change('title', e.target.value)}
            placeholder={tr('What needs to be done?', 'Bạn cần làm gì?')}
          />
        </label>
        <label>
          {tr('Notes', 'Ghi chú')}
          <textarea
            rows={2}
            value={t.note || ''}
            onChange={(e) => change('note', e.target.value)}
            placeholder={tr('Add details or links…', 'Thêm thông tin hoặc liên kết…')}
          />
        </label>
        <div className="columns">
          <label>
            {tr('Due date', 'Đến hạn')}
            <input type="date" value={t.date || ''} onChange={(e) => change('date', e.target.value)} />
          </label>
          <label>
            {tr('Due time', 'Giờ hạn')}
            <input
              type="time"
              aria-label={tr('Due time', 'Giờ đến hạn')}
              value={t.dueTime || ''}
              onChange={(e) => change('dueTime', e.target.value)}
            />
          </label>
          <label>
            {tr('Repeat', 'Lặp lại')}
            <select
              aria-label={tr('Recurrence', 'Chu kỳ lặp lại')}
              value={t.recurrence || ''}
              onChange={(e) => change('recurrence', e.target.value)}
            >
              <option value="">{tr('None', 'Không lặp')}</option>
              <option value="daily">{tr('Daily', 'Hàng ngày')}</option>
              <option value="weekdays">{tr('Weekdays', 'Ngày thường')}</option>
              <option value="weekly">{tr('Weekly', 'Hàng tuần')}</option>
              <option value="monthly">{tr('Monthly', 'Hàng tháng')}</option>
            </select>
          </label>
          <label>
            {tr('Priority', 'Ưu tiên')}
            <select value={t.priority} onChange={(e) => change('priority', +e.target.value)}>
              {priorities.map((p, i) => (
                <option key={i} value={i}>
                  {p}
                </option>
              ))}
            </select>
          </label>
          <label>
            {tr('Tag', 'Nhãn')}
            <input
              list="tags"
              value={t.tag || ''}
              maxLength={40}
              onChange={(e) => change('tag', e.target.value)}
              placeholder={tr('Select or create tag', 'Chọn hoặc tạo nhãn')}
            />
          </label>
          <datalist id="tags">
            {Array.from(new Set([...tags, ...data.tasks.map((t) => t.tag)]))
              .filter(Boolean)
              .map((v) => (
                <option value={v} key={v} />
              ))}
          </datalist>
          <label>
            {tr('Status', 'Trạng thái')}
            <select value={statusOf(t)} onChange={(e) => set(withStatus(t, e.target.value as Status))}>
              {stages.map((s) => (
                <option key={s.status} value={s.status}>
                  {s.title}
                </option>
              ))}
            </select>
          </label>
          <label>
            {tr('Order', 'Thứ tự')}
            <input
              type="number"
              aria-label={tr('Execution order', 'Thứ tự thực thi')}
              placeholder={tr('Auto', 'Tự động')}
              value={t.order ?? ''}
              onChange={(e) =>
                change('order', e.target.value === '' ? undefined : Number(e.target.value))
              }
            />
          </label>
          <label>
            {tr('Dependencies', 'Phụ thuộc')}
            <select
              aria-label={tr('Add dependency', 'Thêm phụ thuộc')}
              value=""
              onChange={(e) => {
                const dep = e.target.value
                if (!dep) return
                const cur: string[] = Array.isArray(t.dependsOn) ? t.dependsOn : []
                if (!cur.includes(dep)) change('dependsOn', [...cur, dep])
              }}
            >
              <option value="">{tr('Choose a blocking task…', 'Chọn việc cần xong trước…')}</option>
              {data.tasks
                .filter((x) => x.id !== t.id && !x.archived && !(t.dependsOn || []).includes(x.id))
                .slice(0, 60)
                .map((x) => (
                  <option key={x.id} value={x.id}>
                    {x.title.slice(0, 48)}
                  </option>
                ))}
            </select>
          </label>
        </div>
        {Array.isArray(t.dependsOn) && t.dependsOn.length > 0 && (
          <div className="dep-chips">
            {t.dependsOn.map((depId: string) => {
              const dt = data.tasks.find((x) => x.id === depId)
              return (
                <button
                  key={depId}
                  type="button"
                  className="dep-chip"
                  title={tr('Remove dependency', 'Gỡ phụ thuộc')}
                  onClick={() =>
                    change(
                      'dependsOn',
                      t.dependsOn.filter((id: string) => id !== depId),
                    )
                  }
                >
                  ⛓ {dt ? dt.title.slice(0, 28) : depId.slice(0, 8)} <X size={11} />
                </button>
              )
            })}
          </div>
        )}
        <section className="subtasks" aria-label={tr('Subtasks', 'Việc con')}>
          <div className="subtasks-head">
            {tr('Subtasks', 'Việc con')}
            {steps.length > 0 && (
              <small>
                {steps.filter((s) => s.done).length}/{steps.length}
              </small>
            )}
          </div>
          {steps.map((s, i) => (
            <div className={'subtask' + (s.done ? ' complete' : '')} key={s.id}>
              <button
                type="button"
                role="checkbox"
                aria-checked={s.done}
                aria-label={s.title || tr(`Subtask ${i + 1}`, 'Việc con ' + (i + 1))}
                className="checkbox"
                onClick={() => editStep(i, { done: !s.done })}
              >
                <span>{s.done && <Check strokeWidth={3} />}</span>
              </button>
              <input
                aria-label={tr(`Subtask ${i + 1} title`, 'Tên việc con ' + (i + 1))}
                maxLength={300}
                value={s.title}
                onChange={(e) => editStep(i, { title: e.target.value })}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
                    e.preventDefault()
                    input.current?.focus()
                  }
                }}
              />
              <button
                type="button"
                className="icon"
                title={tr('Delete subtask', 'Xóa việc con')}
                aria-label={tr(`Delete subtask ${i + 1}`, 'Xóa việc con ' + (i + 1))}
                onClick={() =>
                  change(
                    'subtasks',
                    steps.filter((_, j) => i !== j),
                  )
                }
              >
                <X size={14} />
              </button>
            </div>
          ))}
          <div className="subtask add-step">
            <input
              ref={input}
              value={step}
              onChange={(e) => setStep(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
                  e.preventDefault()
                  addStep()
                }
              }}
              maxLength={300}
              aria-label={tr('New subtask title', 'Tên việc con mới')}
              placeholder={tr('Add subtask…', 'Thêm việc con…')}
            />
            <button
              type="button"
              className="icon"
              title={tr('Add subtask', 'Thêm việc con')}
              disabled={!step.trim()}
              onClick={addStep}
            >
              <Plus size={16} />
            </button>
          </div>
        </section>
        {error && (
          <div className="error" role="alert">
            {error}
          </div>
        )}
        <div className="flex foot">
          <div className="actions">
            {exists && (
              <button
                type="button"
                title={tr('Delete task', 'Xóa việc')}
                className="icon danger"
                disabled={pending}
                onClick={() => popup('delete', t, 'tasks')}
              >
                <Trash2 />
              </button>
            )}
            {exists && (
              <button
                type="button"
                className="subtle"
                disabled={pending}
                onClick={() => change('archived', !t.archived)}
              >
                {t.archived ? tr('Unarchive', 'Bỏ lưu trữ') : tr('Archive', 'Lưu trữ')}
              </button>
            )}
            <button
              type="button"
              className="subtle"
              disabled={busy || pending || !t.title.trim()}
              title={tr(
                'Save task and draft a prompt for Agent',
                'Lưu công việc và soạn yêu cầu cho Agent',
              )}
              onClick={() => submit(true)}
            >
              <MessageSquarePlus />
              {tr('Send to Agent', 'Giao cho Agent')}
            </button>
          </div>
          <button className="primary" disabled={pending || !t.title.trim()}>
            {exists ? tr('Save changes', 'Lưu thay đổi') : tr('Add task', 'Thêm việc')}
          </button>
        </div>
      </form>
    </Dialog>
  )
}
