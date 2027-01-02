import { useEffect, useState, useCallback, useRef } from 'react'
import {
  Activity,
  Clock,
  RefreshCw,
  Trash2,
  Play,
  Square,
  Plus,
  Download,
  Terminal,
  CheckCircle2,
  XCircle,
  Search,
  Sparkles,
} from 'lucide-react'
import { useApp, Switch } from './state'
import { message, rpc, type UsageRange, type UsageStats, type Row } from './api'
import { tr, uiLocale } from './i18n'

function fmtNum(n: number) {
  if (!n) return '0'
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(2) + 'M'
  if (n >= 1_000) return (n / 1_000).toFixed(1) + 'K'
  return String(n)
}
function fmtCost(usd: number) {
  if (!usd) return '$0.00'
  if (usd < 0.01) return '$' + usd.toFixed(4)
  return '$' + usd.toFixed(3)
}
function fmtBytes(b: number) {
  if (!b) return '0 B'
  if (b >= 1_048_576) return (b / 1_048_576).toFixed(1) + ' MB'
  if (b >= 1024) return (b / 1024).toFixed(1) + ' KB'
  return b + ' B'
}

type Rates = Record<'input' | 'cached' | 'output', number>
type Pricing = Record<string, Record<string, Rates>>
function ModelPricing() {
  const { data, settings, toast } = useApp()
  const pricing: Pricing = data.settings.modelPricing ?? {}
  const [busy, setBusy] = useState(false)
  async function update(provider: string, model: string, rates?: Rates) {
    const models = { ...(Object.hasOwn(pricing, provider) ? pricing[provider] : {}), [model]: rates }
    const next = { ...pricing, [provider]: models }
    if (!rates) delete models[model]
    if (!Object.keys(models).length) delete next[provider]
    setBusy(true)
    try {
      await settings({ modelPricing: next })
      toast(tr('Pricing updated', 'Đã cập nhật đơn giá'))
    } catch (e) {
      toast(message(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <details className="settings-card">
      <summary>{tr('Custom model pricing', 'Đơn giá model tùy chỉnh')}</summary>
      <p>
        {tr(
          'USD per million tokens for future calls. Use exact provider and model IDs.',
          'USD trên một triệu token cho các lượt gọi sau. Nhập chính xác ID provider và model.',
        )}
      </p>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          const f = new FormData(e.currentTarget)
          const provider = String(f.get('provider')).trim(),
            model = String(f.get('model')).trim()
          if (!provider || !model) return
          void update(provider, model, {
            input: Number(f.get('input')),
            cached: Number(f.get('cached')),
            output: Number(f.get('output')),
          })
        }}
      >
        <div className="flex" style={{ flexWrap: 'wrap' }}>
          {['provider', 'model'].map((k) => (
            <label key={k}>
              {k} <input name={k} required maxLength={256} />
            </label>
          ))}
          {['input', 'cached', 'output'].map((k) => (
            <label key={k}>
              {k} <input name={k} type="number" min="0" max="1000000" step="any" required />
            </label>
          ))}
          <button className="secondary" disabled={busy}>
            {tr('Save rate', 'Lưu đơn giá')}
          </button>
        </div>
      </form>
      {Object.entries(pricing).flatMap(([provider, models]) =>
        Object.entries(models).map(([model, rates]) => (
          <p key={JSON.stringify([provider, model])}>
            {provider} / {model} · input {rates.input} · cached {rates.cached} · output {rates.output}{' '}
            <button className="secondary" disabled={busy} onClick={() => void update(provider, model)}>
              {tr('Remove', 'Xóa')}
            </button>
          </p>
        )),
      )}
    </details>
  )
}

export function Monitor() {
  const { root, toast } = useApp()
  const [tab, setTab] = useState<'usage' | 'audit' | 'jobs'>('usage')
  const [range, setRange] = useState<UsageRange>('week')
  const [stats, setStats] = useState<UsageStats>()
  const [jobs, setJobs] = useState<Row[]>([])
  const [schedules, setSchedules] = useState<Row[]>([])
  const [auditQuery, setAuditQuery] = useState('')
  const [selectedJob, setSelectedJob] = useState<Row>()
  const [schedName, setSchedName] = useState('')
  const [schedKind, setSchedKind] = useState<'command' | 'verify' | 'agent_prompt'>('verify')
  const [schedTarget, setSchedTarget] = useState('')
  const [schedInterval, setSchedInterval] = useState(60)
  const [loading, setLoading] = useState(false)

  const generation = useRef(0)
  const loadUsage = useCallback(async () => {
    const request = ++generation.current
    setLoading(true)
    try {
      const res = await rpc('usage_stats', { range })
      if (generation.current === request) setStats(res)
    } catch (e) {
      toast(message(e))
    } finally {
      if (generation.current === request) setLoading(false)
    }
  }, [range, toast])

  const loadJobs = useCallback(async () => {
    try {
      const [j, s] = await Promise.all([rpc('jobs_list'), rpc('schedules_list')])
      setJobs(j || [])
      setSchedules(s || [])
    } catch (e) {
      toast(message(e))
    }
  }, [toast])

  useEffect(() => {
    void loadUsage()
  }, [loadUsage])

  useEffect(() => {
    if (tab !== 'jobs') return
    void loadJobs()
    const timer = window.setInterval(() => void loadJobs(), 3000)
    return () => clearInterval(timer)
  }, [tab, loadJobs])

  const totals: Partial<UsageStats['totals']> = stats?.totals || {}
  const byModel = stats?.byModel || []
  const byTool = stats?.byTool || []
  const byThread = stats?.byThread || []
  const daily = stats?.daily || []
  const recentTools = (stats?.recentTools || []).filter((r) => {
    const q = auditQuery.trim().toLowerCase()
    if (!q) return true
    return (
      String(r.tool).toLowerCase().includes(q) ||
      String(r.argsPreview).toLowerCase().includes(q) ||
      String(r.error).toLowerCase().includes(q)
    )
  })
  const maxModelTokens = Math.max(1, ...byModel.map((m) => (m.inputTokens || 0) + (m.outputTokens || 0)))

  function exportJson() {
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(stats || {}, null, 2)], { type: 'application/json' }),
    )
    const a = document.createElement('a')
    a.href = url
    a.download = `codey-usage-${range}.json`
    a.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  async function addSchedule(e: React.FormEvent) {
    e.preventDefault()
    if (!schedName.trim() || (!schedTarget.trim() && schedKind !== 'verify')) return
    try {
      await rpc('schedule_save', {
        root,
        item: {
          name: schedName.trim(),
          kind: schedKind,
          target: schedTarget.trim() || (schedKind === 'verify' ? 'npm run build' : ''),
          interval_minutes: Number(schedInterval) || 60,
          enabled: true,
        },
      })
      setSchedName('')
      setSchedTarget('')
      toast(tr('Schedule created', 'Đã tạo lịch chạy mới'))
      void loadJobs()
    } catch (err) {
      toast(message(err))
    }
  }

  return (
    <div className="page monitor-page">
      <div className="flex monitor-head">
        <h1>
          <Activity size={20} />
          {tr('Monitor & Usage', 'Giám sát & Mức sử dụng')}
        </h1>
        <div className="actions">
          <button
            type="button"
            className="secondary"
            onClick={() => void (tab === 'jobs' ? loadJobs() : loadUsage())}
          >
            <RefreshCw size={14} className={loading ? 'spin' : ''} />
            {tr('Refresh', 'Làm mới')}
          </button>
          {tab === 'usage' && (
            <>
              <button
                type="button"
                className="secondary"
                disabled={loading || !stats}
                onClick={exportJson}
              >
                <Download size={14} />
                {tr('Export JSON', 'Xuất JSON')}
              </button>
              <button
                type="button"
                className="secondary"
                onClick={async () => {
                  await rpc('usage_clear')
                  toast(tr('Usage stats cleared', 'Đã xóa dữ liệu thống kê'))
                  void loadUsage()
                }}
              >
                <Trash2 size={14} />
                {tr('Clear logs', 'Xóa log')}
              </button>
            </>
          )}
        </div>
      </div>

      <div className="monitor-tabs">
        <button className={tab === 'usage' ? 'on' : ''} onClick={() => setTab('usage')}>
          <Activity size={14} />
          {tr('Usage', 'Mức sử dụng')}
        </button>
        <button className={tab === 'audit' ? 'on' : ''} onClick={() => setTab('audit')}>
          <Terminal size={14} />
          {tr('Tool Audit', 'Nhật ký công cụ')}
        </button>
        <button className={tab === 'jobs' ? 'on' : ''} onClick={() => setTab('jobs')}>
          <Clock size={14} />
          {tr('Jobs & Schedules', 'Job nền & Lịch chạy')}
        </button>
        <div className="grow" />
        {tab !== 'jobs' && (
          <div className="seg-control">
            {(
              [
                ['day', '24h'],
                ['week', tr('7 days', '7 ngày')],
                ['month', tr('30 days', '30 ngày')],
                ['all', tr('All', 'Tất cả')],
              ] as const
            ).map(([k, lbl]) => (
              <button
                key={k}
                className={range === k ? 'on' : ''}
                onClick={() => {
                  if (k !== range) {
                    setStats(undefined)
                    setRange(k)
                  }
                }}
              >
                {lbl}
              </button>
            ))}
          </div>
        )}
      </div>

      {tab === 'usage' && (
        <>
          <ModelPricing />
          <div className="kpi-grid">
            <div className="kpi-card">
              <small>{tr('Total tokens used', 'Tổng token đã dùng')}</small>
              <strong>{fmtNum(totals.totalTokens || 0)}</strong>
              <span>
                {tr('In', 'Vào')} {fmtNum(totals.inputTokens || 0)} · {tr('Out', 'Ra')}{' '}
                {fmtNum(totals.outputTokens || 0)}
              </span>
            </div>
            <div className="kpi-card">
              <small>{tr('Estimated cost', 'Chi phí ước tính')}</small>
              <strong>{fmtCost(totals.estCostUsd || 0)}</strong>
              <span>
                Cache {fmtNum(totals.cachedTokens || 0)} · {tr('Reasoning', 'Suy luận')}{' '}
                {fmtNum(totals.reasoningTokens || 0)}
                {!!totals.estimatedCalls && ` · ${tr('Estimated', 'Ước tính')} ${totals.estimatedCalls}`}
              </span>
            </div>
            <div className="kpi-card">
              <small>{tr('Model & Tool calls', 'Lượt gọi Model & Tool')}</small>
              <strong>
                {totals.calls || 0} / {totals.toolCalls || 0}
              </strong>
              <span>
                {tr('Current RPM', 'RPM hiện tại')}: {stats?.rpmRecent || 0} · Tool OK{' '}
                {totals.toolCalls ? Math.round(((totals.toolOk || 0) / totals.toolCalls) * 100) : 100}%
              </span>
            </div>
            <div className="kpi-card accent">
              <small>
                <Sparkles size={12} /> {tr('Saved by Graphify', 'Tiết kiệm bởi Graphify')}
              </small>
              <strong>{fmtNum(totals.tokensSaved || 0)}</strong>
            </div>
          </div>

          <section className="settings-card">
            <h3>{tr('Breakdown by Model', 'Phân bổ theo Mô hình')}</h3>
            {!byModel.length ? (
              <p className="muted">
                {tr(
                  'No model calls in this time range.',
                  'Chưa có lượt gọi mô hình nào trong khoảng thời gian này.',
                )}
              </p>
            ) : (
              <div className="monitor-bars">
                {byModel.map((m) => {
                  const total = (m.inputTokens || 0) + (m.outputTokens || 0)
                  const pct = Math.max(4, Math.round((total / maxModelTokens) * 100))
                  return (
                    <div className="bar-row" key={m.provider + ':' + m.model}>
                      <div className="flex">
                        <strong className="ellipsis">
                          {m.model} <small>({m.provider})</small>
                        </strong>
                        <span>
                          {fmtNum(total)} tok · {fmtCost(m.estCostUsd || 0)} · {m.calls}{' '}
                          {tr('calls', 'lượt')}
                        </span>
                      </div>
                      <div className="bar-track">
                        <div className="bar-fill" style={{ width: pct + '%' }} />
                      </div>
                    </div>
                  )
                })}
              </div>
            )}
          </section>

          <section className="settings-card">
            <h3>{tr('Breakdown by Tool', 'Thống kê theo Công cụ')}</h3>
            {!byTool.length ? (
              <p className="muted">{tr('No tool calls yet.', 'Chưa có lệnh gọi công cụ nào.')}</p>
            ) : (
              <div className="monitor-table-wrap">
                <table className="monitor-table">
                  <thead>
                    <tr>
                      <th>{tr('Tool', 'Công cụ')}</th>
                      <th>{tr('Calls', 'Số lần')}</th>
                      <th>{tr('OK Rate', 'Tỉ lệ OK')}</th>
                      <th>{tr('Avg (ms)', 'TB (ms)')}</th>
                      <th>{tr('Output', 'Dữ liệu ra')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {byTool.map((t) => (
                      <tr key={t.tool}>
                        <td>
                          <code>{t.tool}</code>
                        </td>
                        <td>{t.calls}</td>
                        <td>{t.calls ? Math.round((t.ok / t.calls) * 100) : 0}%</td>
                        <td>{t.calls ? Math.round(t.durationMs / t.calls) : 0}</td>
                        <td>{fmtBytes(t.bytesOut || 0)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="settings-card">
            <h3>{tr('Daily Usage', 'Mức sử dụng theo ngày')}</h3>
            {!daily.length ? (
              <p className="muted">
                {tr(
                  'No daily usage in this time range.',
                  'Chưa có dữ liệu theo ngày trong khoảng thời gian này.',
                )}
              </p>
            ) : (
              <div className="monitor-table-wrap">
                <table className="monitor-table">
                  <thead>
                    <tr>
                      <th>{tr('Day', 'Ngày')}</th>
                      <th>{tr('Calls', 'Lượt gọi')}</th>
                      <th>{tr('Tokens', 'Token')}</th>
                      <th>{tr('Cost', 'Chi phí')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {daily.map((d) => (
                      <tr key={d.day}>
                        <td>{d.day}</td>
                        <td>{d.calls}</td>
                        <td>{fmtNum(d.tokens || 0)}</td>
                        <td>{fmtCost(d.estCostUsd || 0)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="settings-card">
            <h3>{tr('Usage by Chat', 'Mức sử dụng theo chat')}</h3>
            {!byThread.length ? (
              <p className="muted">{tr('No chat usage yet.', 'Chưa có mức sử dụng theo chat.')}</p>
            ) : (
              <div className="monitor-table-wrap">
                <table className="monitor-table">
                  <thead>
                    <tr>
                      <th>{tr('Chat', 'Chat')}</th>
                      <th>{tr('Calls', 'Lượt gọi')}</th>
                      <th>{tr('Tokens', 'Token')}</th>
                      <th>{tr('Cost', 'Chi phí')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {byThread.map((t) => (
                      <tr key={t.threadId}>
                        <td>
                          <code>{String(t.threadId || '').slice(0, 8)}</code>
                        </td>
                        <td>{t.calls}</td>
                        <td>{fmtNum((t.inputTokens || 0) + (t.outputTokens || 0))}</td>
                        <td>{fmtCost(t.estCostUsd || 0)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}

      {tab === 'audit' && (
        <section className="settings-card">
          <div className="flex">
            <h3>
              {tr('Tool Call Log', 'Nhật ký gọi công cụ')} ({recentTools.length})
            </h3>
            <div className="audit-search">
              <Search size={14} />
              <input
                type="search"
                placeholder={tr('Filter by tool, args, error…', 'Lọc theo tên tool, tham số, lỗi…')}
                value={auditQuery}
                onChange={(e) => setAuditQuery(e.target.value)}
              />
            </div>
          </div>
          {!recentTools.length ? (
            <p className="muted">
              {tr('No tool audit entries yet.', 'Chưa có bản ghi nhật ký công cụ.')}
            </p>
          ) : (
            <div className="audit-list">
              {recentTools.map((r) => (
                <details className="audit-item" key={r.id}>
                  <summary>
                    {r.ok ? (
                      <CheckCircle2 size={14} className="ok-text" />
                    ) : (
                      <XCircle size={14} className="err-text" />
                    )}
                    <code>{r.tool}</code>
                    {r.subagentId && <span className="role-pill">subagent</span>}
                    <span className="role-pill">{r.approval || 'auto'}</span>
                    <small className="grow ellipsis">{r.argsPreview}</small>
                    <small>
                      {r.durationMs}ms · {fmtBytes(r.bytesOut || 0)} ·{' '}
                      {new Date(r.ts).toLocaleTimeString(uiLocale())}
                    </small>
                  </summary>
                  <div className="audit-detail">
                    <pre>{r.argsPreview}</pre>
                    {r.artifactId && (
                      <small>
                        Artifact: <code>{r.artifactId}</code>
                      </small>
                    )}
                    {r.error && <div className="error">{r.error}</div>}
                  </div>
                </details>
              ))}
            </div>
          )}
        </section>
      )}

      {tab === 'jobs' && (
        <>
          <section className="settings-card">
            <div className="flex">
              <h3>
                {tr('Background Jobs', 'Job chạy nền')} ({jobs.length})
              </h3>
            </div>
            {!jobs.length ? (
              <p className="muted">
                {tr(
                  'No running or recent background jobs.',
                  'Chưa có job nền nào đang chạy hoặc gần đây.',
                )}
              </p>
            ) : (
              <div className="job-list">
                {jobs.map((j) => (
                  <div className="job-row" key={j.id}>
                    <div className="stack grow">
                      <div className="flex">
                        <strong className="ellipsis">{j.label}</strong>
                        <span
                          className={
                            'status-pill ' +
                            (j.status === 'done' ? 'ok' : j.status === 'running' ? 'running' : 'err')
                          }
                        >
                          {j.status}
                        </span>
                      </div>
                      <small className="ellipsis">
                        <code>{j.command}</code> · {(j.elapsedMs / 1000).toFixed(1)}s
                        {j.exitCode != null ? ` · exit ${j.exitCode}` : ''}
                      </small>
                    </div>
                    <button
                      type="button"
                      className="secondary"
                      onClick={async () =>
                        setSelectedJob(await rpc('job_read', { id: j.id, tail_lines: 120 }))
                      }
                    >
                      Log
                    </button>
                    {j.status === 'running' && (
                      <button
                        type="button"
                        className="secondary"
                        onClick={async () => {
                          await rpc('job_stop', { id: j.id })
                          toast(tr('Stop signal sent', 'Đã gửi lệnh dừng job'))
                          void loadJobs()
                        }}
                      >
                        <Square size={13} />
                        {tr('Stop', 'Dừng')}
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )}
            {selectedJob && (
              <div className="job-log-box">
                <div className="flex">
                  <strong>Log: {selectedJob.label}</strong>
                  <button type="button" className="subtle" onClick={() => setSelectedJob(undefined)}>
                    {tr('Close', 'Đóng')}
                  </button>
                </div>
                <pre>{selectedJob.tail || tr('(no output yet)', '(chưa có đầu ra)')}</pre>
              </div>
            )}
          </section>

          <section className="settings-card">
            <h3>{tr('Recurring Schedules (Scheduler)', 'Lịch chạy định kỳ (Scheduler)')}</h3>
            <form className="schedule-form" onSubmit={(e) => void addSchedule(e)}>
              <input
                placeholder={tr(
                  'Schedule name (e.g. Hourly build check)',
                  'Tên lịch (vd: Kiểm tra build hàng giờ)',
                )}
                value={schedName}
                onChange={(e) => setSchedName(e.target.value)}
                required
              />
              <select value={schedKind} onChange={(e) => setSchedKind(e.target.value as any)}>
                <option value="verify">Verify</option>
                <option value="command">Command</option>
                <option value="agent_prompt">{tr('Reminder', 'Nhắc việc')}</option>
              </select>
              <input
                placeholder={tr('Shell command or prompt text…', 'Lệnh shell hoặc nội dung nhắc…')}
                value={schedTarget}
                onChange={(e) => setSchedTarget(e.target.value)}
              />
              <input
                type="number"
                min={1}
                max={10080}
                value={schedInterval}
                onChange={(e) => setSchedInterval(Number(e.target.value))}
                title={tr('Interval (minutes)', 'Khoảng lặp (phút)')}
              />
              <button type="submit" className="primary">
                <Plus size={14} />
                {tr('Add', 'Thêm')}
              </button>
            </form>
            {!schedules.length ? (
              <p className="muted">
                {tr('No recurring schedules yet.', 'Chưa có lịch chạy tự động nào.')}
              </p>
            ) : (
              <div className="job-list">
                {schedules.map((sc) => (
                  <div className="job-row" key={sc.id}>
                    <div className="stack grow">
                      <strong className="ellipsis">
                        {sc.name} <span className="role-pill">{sc.kind}</span>
                      </strong>
                      <small className="ellipsis">
                        <code>{sc.target}</code> ·{' '}
                        {tr(
                          `every ${sc.intervalMinutes} min · ${sc.runCount || 0} runs`,
                          `mỗi ${sc.intervalMinutes} phút · đã chạy ${sc.runCount || 0} lần`,
                        )}
                        {sc.lastStatus && sc.lastStatus !== 'idle'
                          ? ` · ${tr('last', 'gần nhất')}: ${sc.lastStatus}`
                          : ''}
                      </small>
                    </div>
                    <Switch
                      title={tr('Enable schedule ', 'Bật lịch ') + sc.name}
                      on={sc.enabled !== false}
                      toggle={async () => {
                        await rpc('schedule_save', {
                          root,
                          item: {
                            ...sc,
                            enabled: sc.enabled === false,
                            interval_minutes: sc.intervalMinutes,
                          },
                        })
                        void loadJobs()
                      }}
                    />
                    <button
                      type="button"
                      className="secondary"
                      title={tr('Run now', 'Chạy ngay')}
                      onClick={async () => {
                        await rpc('schedule_run_now', { id: sc.id })
                        toast(tr('Triggered ', 'Đã kích hoạt ') + sc.name)
                        void loadJobs()
                      }}
                    >
                      <Play size={13} />
                    </button>
                    <button
                      type="button"
                      className="icon"
                      title={tr('Delete schedule', 'Xóa lịch')}
                      onClick={async () => {
                        await rpc('schedule_delete', { id: sc.id })
                        void loadJobs()
                      }}
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </>
      )}
    </div>
  )
}
