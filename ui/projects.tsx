import { useState } from 'react'
import {
  Folder,
  FolderOpen,
  FolderPlus,
  Ellipsis,
  MessageSquare,
  Pin,
  LoaderCircle,
  CircleDot,
  SquareCheckBig,
  SquarePen,
  Trash2,
} from 'lucide-react'
import { message, rpc, type Row } from './api'
import { Dialog, useApp } from './state'
import { tr } from './i18n'
import './projects.css'

function conversations(rows: Row[], id: string) {
  return rows
    .filter((t) => t.projectId === id && !t.archived)
    .sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned))
}

function ChatLink({ item }: { item: Row }) {
  const { current, page, jobs, unread, nav, popup } = useApp()
  const job = jobs.get(item.id)
  return (
    <div className={'recent ' + (page === 'chat' && item.id === current ? 'selected' : '')}>
      <button title={item.title} onClick={() => nav('chat', item.id)}>
        {job?.approval ? (
          <CircleDot className="warning" />
        ) : job ? (
          <LoaderCircle className="spin accent" />
        ) : unread.has(item.id) ? (
          <CircleDot className="accent" />
        ) : item.pinned ? (
          <Pin />
        ) : (
          <MessageSquare />
        )}
        <span className="ellipsis">{item.title}</span>
      </button>
      <button
        className="icon"
        title={tr('Chat options', 'Tùy chọn chat')}
        onClick={() => popup('thread', item)}
      >
        <Ellipsis />
      </button>
    </div>
  )
}

export function ProjectList() {
  const { data, project, nav, popup, page, jobs, unread } = useApp()
  return (
    <section className="project-list">
      <div className="side-title">
        <span>{tr('Projects', 'Dự án')}</span>
        <button className="icon" title={tr('New project', 'Tạo dự án')} onClick={() => popup('project')}>
          <FolderPlus />
        </button>
      </div>
      <nav>
        {!data.projects.length && (
          <button onClick={() => popup('project')}>
            <FolderPlus />
            {tr('Create project', 'Tạo dự án')}
          </button>
        )}
        {data.projects.map((p) => {
          const active = project?.id === p.id
          const chats = conversations(data.threads, p.id)
          const open = data.projectTasks.filter(
            (t) => t.projectId === p.id && !t.done && !t.archived,
          ).length
          return (
            <div key={p.id}>
              <div className={'recent ' + (active ? 'selected' : '')}>
                <button title={p.name} onClick={() => nav('chat', p.id)}>
                  {active ? <FolderOpen /> : <Folder />}
                  <span className="ellipsis">{p.name}</span>
                  {!active && chats.some((t) => jobs.has(t.id) || unread.has(t.id)) && (
                    <CircleDot className="accent" />
                  )}
                </button>
                <button
                  className="icon"
                  title={tr('Project settings', 'Cài đặt dự án')}
                  onClick={() => popup('project', p)}
                >
                  <Ellipsis />
                </button>
              </div>
              {active && (
                <nav className="project-children">
                  <button onClick={() => nav('chat', p.id)}>
                    <SquarePen />
                    {tr('New project chat', 'Chat mới trong dự án')}
                  </button>
                  <button
                    className={page === 'tasks' ? 'selected' : ''}
                    onClick={() => nav('tasks', '', p.id)}
                  >
                    <SquareCheckBig />
                    <span>{tr('To-do', 'Việc cần làm')}</span>
                    <span className="number">{open}</span>
                  </button>
                  {chats.map((t) => (
                    <ChatLink key={t.id} item={t} />
                  ))}
                </nav>
              )}
            </div>
          )
        })}
      </nav>
    </section>
  )
}

export function ProjectChats({ project }: { project: Row }) {
  const { data } = useApp()
  const chats = conversations(data.threads, project.id)
  return (
    <section className="project-chats">
      <h3>
        {tr('Chats', 'Đoạn chat')} <small>{chats.length}</small>
      </h3>
      <nav>
        {chats.map((t) => (
          <ChatLink key={t.id} item={t} />
        ))}
      </nav>
      {!chats.length && (
        <p>
          {tr(
            'Send a message above to start the first chat in this project.',
            'Gửi tin nhắn ở trên để bắt đầu đoạn chat đầu tiên của dự án.',
          )}
        </p>
      )}
    </section>
  )
}

export function ProjectDialog({ item }: { item?: Row }) {
  const { save, remove, popup, nav, jobs, data } = useApp()
  const [name, setName] = useState<string>(item?.name || '')
  const [root, setRoot] = useState<string>(item?.root || '')
  const [error, setError] = useState('')
  const [pending, setPending] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const locked = !!item && data.threads.some((t) => t.projectId === item.id && jobs.has(t.id))
  return (
    <Dialog
      title={item ? tr('Project settings', 'Cài đặt dự án') : tr('New project', 'Tạo dự án')}
      close={() => !pending && popup()}
    >
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          if (locked || pending || !name.trim()) return
          setPending(true)
          try {
            if (deleting && item) await remove('projects', item)
            else {
              const saved = await save('projects', {
                id: item?.id || '',
                name: name.trim(),
                root: root.trim(),
              })
              if (!item) nav('chat', saved.id)
            }
            popup()
          } catch (e) {
            setError(message(e))
            setPending(false)
          }
        }}
      >
        <label>
          {tr('Project name', 'Tên dự án')}
          <input
            autoFocus
            required
            maxLength={80}
            value={name}
            disabled={deleting}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label>
          {tr('Workspace folder (optional)', 'Thư mục làm việc (tùy chọn)')}
          <div className="actions">
            <input
              placeholder="C:\Projects\MyApp"
              disabled={deleting}
              value={root}
              onChange={(e) => setRoot(e.target.value)}
            />
            <button
              className="secondary"
              title={tr('Browse folder', 'Duyệt thư mục')}
              type="button"
              disabled={deleting}
              onClick={async () => {
                const v = await rpc('folder')
                if (v) setRoot(v)
              }}
            >
              <FolderOpen />
            </button>
          </div>
        </label>
        <p>
          {tr(
            'All chats in this project share one local to-do list and workspace.',
            'Mọi đoạn chat trong dự án dùng chung một danh sách việc cục bộ và thư mục làm việc.',
          )}
        </p>
        {locked && (
          <p className="warning">
            {tr(
              'Stop active runs before changing this project.',
              'Dừng các lượt chạy trước khi thay đổi dự án.',
            )}
          </p>
        )}
        {deleting && (
          <p className="warning">
            {tr(
              'Delete this project, its to-do list, project draft and schedules? Chats will move to your history without a workspace. Files on disk will stay in place.',
              'Xóa dự án, danh sách việc, bản nháp của dự án và lịch chạy? Các đoạn chat sẽ chuyển về lịch sử và bỏ liên kết thư mục. Tệp trên máy vẫn được giữ nguyên.',
            )}
          </p>
        )}
        {error && <p className="error">{error}</p>}
        <div className="flex">
          {item && (
            <button
              type="button"
              className="subtle"
              disabled={pending || locked}
              onClick={() => setDeleting(!deleting)}
            >
              {deleting ? (
                tr('Cancel', 'Hủy')
              ) : (
                <>
                  <Trash2 />
                  {tr('Delete project', 'Xóa dự án')}
                </>
              )}
            </button>
          )}
          <button
            className={deleting ? 'delete primary' : 'primary'}
            disabled={locked || pending || !name.trim()}
          >
            {deleting
              ? tr('Confirm deletion', 'Xác nhận xóa')
              : item
                ? tr('Save', 'Lưu')
                : tr('Create project', 'Tạo dự án')}
          </button>
        </div>
      </form>
    </Dialog>
  )
}
