import { useState, useEffect } from 'react'
import { RefreshCw } from 'lucide-react'
import { Dialog, useApp } from './state'
import { tr } from './i18n'
import { Logo } from './logos'
import { message, type Row } from './api'
import {
  loadCatalog,
  modelInfo,
  selectedEffort,
  effortMap,
  EffortControl,
  type ModelInfo,
} from './effort'
import type { Choice, Routing } from './runs'
import './routing.css'

function pick(a?: Row, model = a?.model || ''): Choice {
  return { account: a?.id || '', model, effort: selectedEffort(effortMap(a), model) }
}

function RolePicker({
  label,
  hint,
  value,
  change,
}: {
  label: string
  hint: string
  value: Choice
  change: (v: Choice) => void
}) {
  const { data } = useApp()
  const account = data.accounts.find((a) => a.id === value.account)
  const [models, setModels] = useState<ModelInfo[]>([])
  const [status, setStatus] = useState('loading')
  const [refresh, reload] = useState(0)
  useEffect(() => {
    let active = true
    setStatus('loading')
    setModels([])
    if (account)
      void loadCatalog(account)
        .then((list) => {
          if (active) {
            setModels(list)
            setStatus('ok')
          }
        })
        .catch(() => {
          if (active) setStatus('error')
        })
    return () => {
      active = false
    }
  }, [account, refresh])
  const ids = [
    ...new Set<string>(
      [
        account?.model,
        ...models.map((m) => m.id),
        ...data.threads.filter((t) => t.account === account?.id).map((t) => t.model),
        value.model,
      ].filter(Boolean),
    ),
  ]
  const info = account && modelInfo(models, account.provider, value.model)
  return (
    <section className="route-role" aria-label={label}>
      <div>
        <strong>{label}</strong>
        <p>{hint}</p>
      </div>
      <div className="route-controls">
        <div className="route-select">
          {account && <Logo provider={account.provider} size={16} />}
          <select
            aria-label={label + ' · ' + tr('Account', 'Tài khoản')}
            value={account?.id || ''}
            onChange={(e) => change(pick(data.accounts.find((a) => a.id === e.target.value)))}
          >
            {!account && (
              <option disabled value="">
                {tr('Choose account', 'Chọn tài khoản')}
              </option>
            )}
            {data.accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name} · {a.provider}
              </option>
            ))}
          </select>
        </div>
        {account && (
          <>
            <div className="route-select">
              <select
                aria-label={label}
                title={value.model}
                value={value.model}
                onChange={(e) => change(pick(account, e.target.value))}
              >
                {!value.model && (
                  <option value="" disabled>
                    {tr('Choose model', 'Chọn model')}
                  </option>
                )}
                {ids.map((id) => (
                  <option value={id} key={id}>
                    {id}
                  </option>
                ))}
              </select>
              <button
                type="button"
                title={tr('Reload models', 'Tải lại model')}
                className="icon"
                disabled={status === 'loading'}
                onClick={() => reload(refresh + 1)}
              >
                <RefreshCw size={14} className={status === 'loading' ? 'spin' : ''} />
              </button>
            </div>
            {status === 'error' && (
              <small>
                {tr(
                  'Catalog unavailable. Showing saved models.',
                  'Chưa tải được danh sách. Đang hiển thị model đã lưu.',
                )}
              </small>
            )}
            {status !== 'loading' && (
              <EffortControl
                provider={account.provider}
                info={info}
                value={selectedEffort({ [value.model]: value.effort || '' }, value.model, info)}
                onChange={(effort) => change({ ...value, effort })}
              />
            )}
          </>
        )}
      </div>
    </section>
  )
}

export function RoutingDialog({ delegate }: { delegate: boolean }) {
  const { account, data, page, routing, selectRoute, popup, settings, mode } = useApp()
  const defaults = (routing?.kind === 'orchestrator' ? routing : data.settings.orchestration) as
    Routing | undefined
  const current = delegate ? (routing?.kind === 'delegate' ? routing : undefined) : defaults
  const [planner, setPlanner] = useState<Choice>(current?.planner || pick(account || data.accounts[0]))
  const [executor, setExecutor] = useState<Choice>(
    current?.executor || pick(account || data.accounts[0]),
  )
  const [name, rename] = useState(current?.name || '')
  const [canWrite, allow] = useState(!!current?.canWrite && mode !== 'plan')
  const [saveDefault, setDefault] = useState(page !== 'chat')
  const [error, fail] = useState('')
  const [saving, setSaving] = useState(false)
  const valid = (choice: Choice) => choice.model && data.accounts.some((a) => a.id === choice.account)
  const disabled = data.settings.disabled?.includes(delegate ? 'invoke_subagent' : 'run_orchestrator')
  const close = () => popup()
  async function submit() {
    setSaving(true)
    const route: Routing = delegate
      ? { kind: 'delegate', name: name.trim(), planner, canWrite }
      : { kind: 'orchestrator', planner, executor }
    try {
      if (!delegate && saveDefault) await settings({ orchestration: route })
      if (!delegate && page !== 'chat') close()
      else selectRoute(route)
    } catch (e) {
      fail(message(e))
      setSaving(false)
    }
  }
  return (
    <Dialog
      wide
      title={
        delegate
          ? tr('Create subagent', 'Tạo subagent')
          : tr('Orchestrator settings', 'Cài đặt Orchestrator')
      }
      close={close}
    >
      {!data.accounts.length ? (
        <button className="secondary" onClick={() => popup('account')}>
          {tr('Add account', 'Thêm tài khoản')}
        </button>
      ) : (
        <form
          className="routing"
          onSubmit={(e) => {
            e.preventDefault()
            void submit()
          }}
        >
          {delegate ? (
            <label>
              {tr('Name', 'Tên')}
              <input
                autoFocus
                maxLength={80}
                required
                value={name}
                onChange={(e) => rename(e.target.value)}
              />
            </label>
          ) : (
            <p>
              {tr(
                'Both models receive this conversation, including attachments. Choose accounts you trust with this project.',
                'Cả hai model sẽ nhận cuộc trò chuyện và tệp đính kèm. Hãy chọn tài khoản bạn tin cậy cho dự án này.',
              )}
            </p>
          )}
          <div className="route-roles">
            <RolePicker
              label={
                delegate
                  ? tr('Subagent model', 'Model của subagent')
                  : tr('Orchestrator model', 'Model điều phối')
              }
              hint={
                delegate
                  ? tr(
                      'Assign the next message to this agent. It receives the conversation history.',
                      'Tin nhắn tiếp theo sẽ giao việc cho agent này kèm lịch sử trò chuyện.',
                    )
                  : tr(
                      'Plans the work, may delegate helper subagents, reviews changes and replies to you.',
                      'Lập kế hoạch, có thể giao việc cho subagent helper, duyệt thay đổi và trả lời bạn.',
                    )
              }
              value={planner}
              change={setPlanner}
            />
            {!delegate && (
              <RolePicker
                label={tr('Executor model', 'Model thực thi')}
                hint={tr(
                  'Follows the plan, may delegate helper subagents, edits files and runs checks within your permissions.',
                  'Làm theo kế hoạch, có thể giao việc cho subagent helper, sửa tệp và chạy kiểm thử trong phạm vi quyền bạn cấp.',
                )}
                value={executor}
                change={setExecutor}
              />
            )}
          </div>
          {delegate && mode !== 'plan' && (
            <label className="route-check">
              <input type="checkbox" checked={canWrite} onChange={(e) => allow(e.target.checked)} />
              {tr(
                'Allow edits and commands under the current approval policy',
                'Cho phép sửa tệp và chạy lệnh theo chính sách duyệt hiện tại',
              )}
            </label>
          )}
          {!delegate && page === 'chat' && (
            <label className="route-check">
              <input
                type="checkbox"
                checked={saveDefault}
                onChange={(e) => setDefault(e.target.checked)}
              />
              {tr(
                'Save this pair as the default for Orchestrator',
                'Lưu cặp model mặc định cho Orchestrator',
              )}
            </label>
          )}
          {mode === 'plan' && page === 'chat' && (
            <small>
              {tr(
                'Plan mode keeps all agents read-only.',
                'Trong chế độ lập kế hoạch, mọi agent chỉ được đọc.',
              )}
            </small>
          )}
          {disabled && (
            <p className="warning">
              {tr(
                'Enable this tool in Tools to continue.',
                'Hãy bật tính năng này trong Công cụ để tiếp tục.',
              )}
            </p>
          )}
          {error && <p role="alert">{error}</p>}
          <div className="end">
            <button type="button" className="secondary" onClick={close}>
              {tr('Cancel', 'Hủy')}
            </button>
            <button
              className="primary"
              disabled={
                disabled || saving || !valid(planner) || (delegate ? !name.trim() : !valid(executor))
              }
            >
              {delegate
                ? tr('Create subagent', 'Tạo subagent')
                : page === 'chat'
                  ? tr('Use in this chat', 'Dùng trong chat này')
                  : tr('Save defaults', 'Lưu mặc định')}
            </button>
          </div>
        </form>
      )}
    </Dialog>
  )
}
