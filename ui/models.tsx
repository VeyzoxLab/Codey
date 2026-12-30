import { useState, useLayoutEffect, useRef, useEffect } from 'react'
import {
  Cpu,
  Plus,
  Terminal,
  RefreshCw,
  ChevronDown,
  Check,
  Search,
  Settings2,
  ArrowLeft,
  ArrowRightLeft,
  ArrowRight,
} from 'lucide-react'
import { useApp } from './state'
import { labelOf, message, type Row } from './api'
import { tr } from './i18n'
import { Logo } from './logos'
import {
  EffortControl,
  effortMap,
  loadCatalog,
  modelInfo,
  selectedEffort,
  type ModelInfo,
} from './effort'

// The menu stays inside the composer for dismissal/focus, but renders in the
// top layer so a short viewport, panel or scrolling transcript cannot clip it.
export function ModelButton({
  open,
  toggle,
  close,
}: {
  open: boolean
  toggle: () => void
  close: () => void
}) {
  const { account, data, routing } = useApp()
  const trigger = useRef<HTMLButtonElement>(null)
  return (
    <div className="anchor model-anchor">
      <button
        ref={trigger}
        className="model trigger"
        aria-expanded={open}
        title={account ? account.name + ' · ' + account.model : tr('Select model', 'Chọn mô hình')}
        onClick={toggle}
      >
        <span className="ellipsis">
          {routing?.kind === 'orchestrator'
            ? 'Orchestrator'
            : routing?.kind === 'delegate'
              ? routing.name
              : account
                ? labelOf(account)
                : data.accounts.length
                  ? tr('Local', 'Cục bộ')
                  : tr('Select model', 'Chọn model')}
        </span>
        <ChevronDown size={13} />
      </button>
      {open && <ModelMenu anchor={trigger} close={close} />}
    </div>
  )
}

function ModelMenu({
  anchor,
  close,
}: {
  anchor: React.RefObject<HTMLButtonElement | null>
  close: () => void
}) {
  const { account, data, select, nav, popup, save, toast, routing } = useApp()
  const planner =
    routing?.kind === 'orchestrator' ? routing.planner : data.settings.orchestration?.planner
  const [pickAccount, setPickAccount] = useState(!account)
  const [targetId, setTarget] = useState(account?.id || '')
  const target = data.accounts.find((a) => a.id === targetId)
  const [models, setModels] = useState<ModelInfo[]>([])
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const [query, setQuery] = useState('')
  const [index, setIndex] = useState(0)
  const [refresh, setRefresh] = useState(0)
  const menu = useRef<HTMLDivElement>(null)
  const filter = useRef<HTMLInputElement>(null)
  const switcher = pickAccount || !target
  useLayoutEffect(() => {
    const el = menu.current!
    el.showPopover()
    const layout = () => {
      const rect = anchor.current!.getBoundingClientRect()
      const above = rect.top > innerHeight - rect.bottom
      const space = above ? rect.top : innerHeight - rect.bottom
      const height = Math.min(442, Math.max(310, space - 22), innerHeight - 24)
      const width = Math.min(344, innerWidth - 24)
      el.style.setProperty('width', width + 'px')
      el.style.setProperty('max-height', height + 'px')
      el.style.left = Math.min(innerWidth - width - 12, Math.max(12, rect.left - 18)) + 'px'
      el.style.top = above ? 'auto' : Math.min(innerHeight - height - 12, rect.bottom + 9) + 'px'
      el.style.bottom = above
        ? Math.min(innerHeight - height - 12, innerHeight - rect.top + 9) + 'px'
        : 'auto'
      el.style.transformOrigin = above ? 'bottom left' : 'top left'
    }
    layout()
    window.addEventListener('resize', layout)
    return () => {
      window.removeEventListener('resize', layout)
      if (el.isConnected) el.hidePopover()
    }
  }, [anchor])
  useEffect(() => {
    if (switcher || !target) {
      menu.current
        ?.querySelector<HTMLButtonElement>('.account-choice button, .model-heading + button')
        ?.focus({ preventScroll: true })
      return
    }
    let ignore = false
    filter.current?.focus({ preventScroll: true })
    setError('')
    setModels([])
    setLoading(true)
    loadCatalog(target)
      .then((ids) => {
        if (!ignore) setModels(ids)
      })
      .catch((e) => {
        if (!ignore) setError(message(e))
      })
      .finally(() => {
        if (!ignore) setLoading(false)
      })
    return () => {
      ignore = true
    }
  }, [targetId, target?.base, switcher, refresh])
  const needle = query.trim()
  const current = targetId === account?.id ? account?.model : undefined
  const selected: string = current || target?.model || ''
  const info = target && modelInfo(models, target.provider, selected)
  const preferences = effortMap(target)
  const value = selectedEffort(preferences, selected, info)
  async function changeEffort(level: string) {
    if (!target || !selected || saving) return
    setSaving(true)
    try {
      const next: Record<string, string> = { ...preferences, [selected]: level }
      if (!level) delete next[selected]
      await save('accounts', { ...target, effort: undefined, effortByModel: next })
    } catch (e) {
      toast(message(e))
    } finally {
      setSaving(false)
    }
  }
  const known: string[] = [
    ...new Set(
      [
        current,
        target?.model,
        target?.provider === 'codex' ? 'auto' : null,
        ...data.threads.filter((t) => t.account === targetId).map((t) => t.model),
        ...models.map((m) => m.id),
      ].filter(Boolean),
    ),
  ]
  const choices = known.filter((id) => id.toLowerCase().includes(needle.toLowerCase()))
  const manual =
    !!needle &&
    !known.includes(needle) &&
    (target?.provider !== 'codex' || /^[a-zA-Z0-9._-]+$/.test(needle)) &&
    !/^-|[\x00-\x1f\x7f]/.test(needle) &&
    new TextEncoder().encode(needle).length <= (target?.provider === 'codex' ? 200 : 512)
  if (manual) choices.push(needle)
  const active = Math.min(choices.length - 1, index)
  const choose = (a?: Row, id?: string) => {
    select(a?.id || '', id || a?.model)
    close()
  }
  const chooseAccount = (a: Row) => {
    setModels([])
    setLoading(true)
    setTarget(a.id)
    setQuery('')
    setIndex(0)
    setPickAccount(false)
  }
  return (
    <div
      className="pop model-pop"
      ref={menu}
      popover="manual"
      role="dialog"
      aria-label={tr('Select model', 'Chọn mô hình')}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.stopPropagation()
          close()
        }
        if (e.key === 'Tab') {
          const items = Array.from(
            menu.current!.querySelectorAll<HTMLElement>('input, button:not(:disabled)'),
          )
          if (e.shiftKey && document.activeElement === items[0]) {
            e.preventDefault()
            items.at(-1)?.focus()
          } else if (!e.shiftKey && document.activeElement === items.at(-1)) {
            e.preventDefault()
            items[0]?.focus()
          }
        }
      }}
    >
      {switcher ? (
        <>
          <div className="model-heading">
            {account && (
              <button
                className="mini-action"
                title={tr('Back', 'Quay lại')}
                onClick={() => setPickAccount(false)}
              >
                <ArrowLeft />
              </button>
            )}
            <strong>{tr('Accounts', 'Tài khoản')}</strong>
            <button
              className="mini-action"
              title={tr('Manage models', 'Quản lý mô hình')}
              onClick={() => nav('accounts')}
            >
              <Settings2 />
            </button>
          </div>
          {data.accounts.map((a) => (
            <div className="account-choice" key={a.id}>
              <button onClick={() => choose(a)} title={a.name + ' · ' + labelOf(a)}>
                <Logo provider={a.provider} size={18} />
                <span className="stack grow">
                  <span className="ellipsis">{a.name}</span>
                  <small className="ellipsis">{labelOf(a)}</small>
                </span>
                {a.id === account?.id && <Check />}
              </button>
              <button
                className="mini-action"
                title={tr('Select model · ', 'Chọn model · ') + a.name}
                onClick={() => chooseAccount(a)}
              >
                <Cpu />
              </button>
            </div>
          ))}
          {!data.accounts.length && (
            <button
              onClick={() => {
                close()
                popup('account', undefined, 'codex')
              }}
            >
              <Logo provider="chatgpt" size={18} />
              Login with ChatGPT
            </button>
          )}
          <button
            onClick={() => {
              close()
              popup('account')
            }}
          >
            <Plus />
            {tr('Add account', 'Thêm tài khoản')}
          </button>
        </>
      ) : (
        <>
          <div className="model-heading">
            <button
              className="switch-account"
              title={tr('Switch account', 'Đổi tài khoản')}
              onClick={() => setPickAccount(true)}
            >
              <Logo provider={target.provider} size={17} />
              <strong className="ellipsis">{target.name}</strong>
              <ArrowRightLeft size={14} />
            </button>
            <button
              className="mini-action"
              title={tr('Reload models', 'Tải lại model')}
              disabled={loading}
              onClick={() => setRefresh((v) => v + 1)}
            >
              <RefreshCw className={loading ? 'spin' : ''} />
            </button>
            <button
              className="mini-action"
              title={tr('Manage models', 'Quản lý mô hình')}
              onClick={() => nav('accounts')}
            >
              <Settings2 />
            </button>
          </div>
          <div className="model-search">
            <Search size={16} />
            <input
              type="text"
              aria-label={tr('Search or enter model ID', 'Tìm hoặc nhập ID model')}
              ref={filter}
              placeholder={tr('Search or enter model ID', 'Tìm hoặc nhập ID model')}
              value={query}
              onChange={(e) => {
                setQuery(e.target.value)
                setIndex(0)
              }}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || !choices.length) return
                if (e.key === 'Enter') {
                  e.preventDefault()
                  choose(target, choices[active])
                }
                if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
                  e.preventDefault()
                  const next =
                    (active + (e.key === 'ArrowUp' ? -1 : 1) + choices.length) % choices.length
                  setIndex(next)
                  menu.current?.querySelectorAll('.model-id')[next]?.scrollIntoView({ block: 'nearest' })
                }
              }}
            />
          </div>
          <div className="model-choices" aria-busy={loading}>
            {choices.map((id, i) => (
              <button
                key={id}
                className={'model-id ' + (active === i ? 'focused' : '')}
                title={id}
                aria-pressed={current === id}
                onClick={() => choose(target, id)}
              >
                {id === needle && manual && <ArrowRight size={14} />}
                <span className="ellipsis grow">
                  {id === needle && manual
                    ? tr('Use ', 'Dùng ') + id
                    : id === 'auto'
                      ? tr('Auto', 'Tự động')
                      : id}
                </span>
                {id === target.model && <small>{tr('Default', 'Mặc định')}</small>}
                {current === id && <Check size={16} />}
              </button>
            ))}
            {!choices.length && !loading && (
              <small>{tr('No matching models', 'Không có model phù hợp')}</small>
            )}
            {error && (
              <small className="model-error" title={error}>
                {tr(
                  'Could not load catalog. You can enter a model ID.',
                  'Chưa tải được danh sách. Có thể nhập ID.',
                )}
              </small>
            )}
          </div>
          {!loading && selected && (
            <EffortControl
              key={JSON.stringify([targetId, selected, value])}
              model={selected}
              provider={target.provider}
              info={info}
              value={value}
              disabled={saving}
              onChange={changeEffort}
            />
          )}
        </>
      )}
      <div className="line" />
      {!!data.accounts.length && (
        <>
          <button
            onClick={() => {
              close()
              popup('orchestrator')
            }}
          >
            <Settings2 />
            Orchestrator
            <small className="grow ellipsis">
              {planner?.model} {planner?.effort}
            </small>
            {routing?.kind === 'orchestrator' ? <Check /> : <ArrowRight />}
          </button>
          <button
            onClick={() => {
              close()
              popup('delegate')
            }}
          >
            <Plus />
            {tr('Create subagent', 'Tạo subagent')}
          </button>
        </>
      )}
      <button onClick={() => choose()}>
        <Terminal />
        {tr('Local command', 'Lệnh cục bộ')}
        <small className="grow">/todo · /today</small>
        {!account && <Check />}
      </button>
    </div>
  )
}
