import { useEffect, useState, useCallback } from 'react'
import { Bot, Check, LoaderCircle, Play, RefreshCw, RotateCcw, Square, X } from 'lucide-react'
import { useApp } from './state'
import { message, rpc, type EventData, type Row } from './api'
import { tr } from './i18n'

function statusText(status: string): string {
  switch (status) {
    case 'ok':
      return tr('Done', 'Hoàn tất')
    case 'running':
      return tr('Running', 'Đang chạy')
    case 'truncated':
      return tr('Truncated · Resume', 'Bị cắt · Tiếp tục')
    case 'budget_reached':
      return tr('Budget reached · Resume', 'Hết ngân sách · Tiếp tục')
    case 'timeout':
      return tr('Timed out · Resume', 'Quá hạn · Tiếp tục')
    case 'cancelled':
      return tr('Cancelled', 'Đã hủy')
    case 'error':
      return tr('Error', 'Lỗi')
    default:
      return status
  }
}

export function SubagentsPanel() {
  const { current, root, data, resumeSubagent, nav, busy, toast, panel, popup } = useApp()
  const [allThreads, setAllThreads] = useState(false)
  const [runs, setRuns] = useState<Row[]>([])
  const [selected, setSelected] = useState<Row>()
  const [error, setError] = useState('')

  const thread = data.threads.find((t) => t.id === current)
  const liveRuns: EventData[] =
    thread?.messages?.flatMap((m: EventData) => m.subagents || []).filter((s: EventData) => s.running) ||
    []

  const load = useCallback(async () => {
    try {
      const list = await rpc('subagent_list', { thread: allThreads ? '' : current })
      setRuns(list || [])
      setError('')
    } catch (e) {
      setError(message(e))
    }
  }, [allThreads, current])

  useEffect(() => {
    setSelected(undefined)
  }, [current])
  useEffect(() => {
    void load()
    const timer = window.setInterval(() => void load(), liveRuns.length ? 2000 : 8000)
    return () => clearInterval(timer)
  }, [load, liveRuns.length])

  async function openTranscript(id: string) {
    try {
      setSelected(await rpc('subagent_transcript', { id }))
    } catch (e) {
      toast(message(e))
    }
  }

  return (
    <div className="subagents-panel">
      <div className="flex">
        <strong>
          <Bot size={15} /> Subagents
        </strong>
        <div className="actions">
          <button type="button" className="subtle" onClick={() => setAllThreads((v) => !v)}>
            {allThreads ? tr('This chat', 'Chat này') : tr('All', 'Tất cả')}
          </button>
          <button
            type="button"
            className="icon"
            title={tr('Refresh', 'Làm mới')}
            onClick={() => void load()}
          >
            <RefreshCw size={14} />
          </button>
        </div>
      </div>

      <button type="button" className="secondary" onClick={() => popup('delegate')}>
        {tr('Create subagent', 'Tạo subagent')}
      </button>
      {error && <p className="error">{error}</p>}

      {liveRuns.map((sa) => (
        <div className="sa-panel-card running" key={sa.id}>
          <div className="flex">
            <LoaderCircle size={14} className="spin accent" />
            <strong className="ellipsis grow">{sa.name}</strong>
            <span className="status-pill running">{tr('Running', 'Đang chạy')}</span>
          </div>
          <small className="ellipsis">
            {sa.role} · {sa.stage || tr('Processing…', 'Đang xử lý…')}
          </small>
          <div className="sa-actions">
            <span className="role-pill">
              {sa.readOnly ? tr('Read-only', 'Chỉ đọc') : tr('Can edit', 'Có thể sửa')}
            </span>
            <button
              type="button"
              className="secondary"
              onClick={async () => {
                await rpc('cancel_subagent', { id: sa.id })
                toast(tr('Stop requested for ', 'Đã gửi yêu cầu dừng ') + sa.name)
              }}
            >
              <Square size={12} /> {tr('Stop', 'Dừng')}
            </button>
          </div>
        </div>
      ))}

      {selected ? (
        <div className="sa-transcript">
          <div className="flex">
            <strong>{selected.name} · Transcript</strong>
            <button type="button" className="subtle" onClick={() => setSelected(undefined)}>
              {tr('Close', 'Đóng')}
            </button>
          </div>
          <small>
            {selected.role} · {selected.model} · {selected.rounds}/{selected.maxRounds || '?'}{' '}
            {tr('rounds', 'vòng')} · {selected.tools}/{selected.maxTools || '?'} tools
            {selected.usage?.totalTokens ? ` · ${selected.usage.totalTokens} tok` : ''}
          </small>
          <div className="sa-log-timeline">
            {(selected.transcript || []).map((entry: EventData, i: number) => (
              <div className="sa-log-entry" key={i}>
                {entry.kind === 'tool' ? (
                  <>
                    <div className="flex">
                      {entry.ok ? (
                        <Check size={12} className="ok-text" />
                      ) : (
                        <X size={12} className="err-text" />
                      )}
                      <code>{entry.tool}</code>
                      <small>{entry.ms}ms</small>
                    </div>
                    <pre>{entry.args}</pre>
                    {entry.summary && <pre className="muted">{entry.summary}</pre>}
                  </>
                ) : (
                  <>
                    <small>
                      {tr('Round', 'Lượt')} {entry.round}
                    </small>
                    <pre>{entry.text}</pre>
                  </>
                )}
              </div>
            ))}
            {!(selected.transcript || []).length && (
              <small>{tr('No detailed logs.', 'Không có log chi tiết.')}</small>
            )}
          </div>
        </div>
      ) : (
        <div className="sa-list">
          {runs.map((r) => (
            <div className={'sa-panel-card ' + (r.ok ? 'ok' : r.canResume ? 'warn' : 'err')} key={r.id}>
              <div className="flex">
                <strong className="ellipsis grow">{r.name || r.agent}</strong>
                <span className={'status-pill ' + (r.ok ? 'ok' : r.canResume ? 'warn' : 'err')}>
                  {statusText(r.status)}
                </span>
              </div>
              <small className="ellipsis">
                {r.role} · {r.rounds}/{r.maxRounds || '?'} {tr('rounds', 'vòng')} · {r.tools}/
                {r.maxTools || '?'} tools
                {r.ms ? ` · ${(r.ms / 1000).toFixed(1)}s` : ''}
              </small>
              <div className="sa-actions">
                <button type="button" className="subtle" onClick={() => void openTranscript(r.id)}>
                  Transcript
                </button>
                {r.threadId !== current
                  ? data.threads.some((t) => t.id === r.threadId) && (
                      <button className="subtle" type="button" onClick={() => nav('chat', r.threadId)}>
                        {tr('Open chat', 'Mở chat')}
                      </button>
                    )
                  : r.canResume && (
                      <button
                        type="button"
                        className="subtle"
                        disabled={busy || data.settings.disabled?.includes('invoke_subagent')}
                        title={r.model}
                        onClick={() => {
                          resumeSubagent(r)
                          if (innerWidth < 1100) panel()
                        }}
                      >
                        <Play size={12} /> {tr('Resume', 'Tiếp tục')}
                      </button>
                    )}
                {r.threadId === current && r.editsMade > 0 && root && !busy && (
                  <button
                    type="button"
                    className="subtle"
                    onClick={async () => {
                      try {
                        const res = await rpc('subagent_rollback', { id: r.id, root, thread: current })
                        if (res.errors?.length) {
                          setError(
                            tr(
                              `Could not undo ${res.errors.length} edit(s)`,
                              `Không thể hoàn tác ${res.errors.length} thay đổi`,
                            ) +
                              ' — ' +
                              res.errors[0].error,
                          )
                          return
                        }
                        toast(
                          tr(
                            `Rolled back ${res.rolledBack?.length || 0} file(s)`,
                            `Đã hoàn tác ${res.rolledBack?.length || 0} tệp`,
                          ),
                        )
                      } catch (e) {
                        toast(message(e))
                      }
                    }}
                  >
                    <RotateCcw size={12} /> {tr('Undo', 'Hoàn tác')}
                  </button>
                )}
              </div>
            </div>
          ))}
          {!runs.length && !liveRuns.length && (
            <p className="muted">
              {tr(
                'No subagents have run in this scope yet.',
                'Chưa có Subagent nào được chạy trong phạm vi này.',
              )}
            </p>
          )}
        </div>
      )}
    </div>
  )
}
