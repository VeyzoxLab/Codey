import { useEffect, useRef, useState } from 'react'
import {
  Check,
  ChevronRight,
  CheckCircle2,
  CircleAlert,
  Copy,
  ExternalLink,
  KeyRound,
  LogIn,
  LogOut,
  Pencil,
  Plus,
  PlugZap,
  RefreshCw,
  Search,
  ShieldCheck,
  Smartphone,
  Trash2,
  Globe,
  X,
} from 'lucide-react'
import {
  uid,
  rpc,
  authorize,
  providers,
  providerMeta,
  providerName,
  message,
  newTask,
  type Row,
  type EventData,
  type ProviderGroup,
} from './api'
import { tr, uiLocale } from './i18n'
import { Dialog, useApp, Switch } from './state'
import { Logo } from './logos'
import {
  loadCatalog,
  effortLabel,
  effortMap,
  modelInfo,
  selectedEffort,
  EffortControl,
  type ModelInfo,
} from './effort'
import './accounts.css'

type CheckResult = {
  updated: number
  time: string
  models?: string[]
  catalog?: ModelInfo[]
  signedIn?: boolean
  error?: string
}

type CodexInfo = {
  available: boolean
  version: string
  source: string
  error?: string
}

type AuthStep = {
  stage: 'browser' | 'device'
  url?: string
  code?: string
}

// Keep discovery results for the current session only. Editing the URL or
// credentials invalidates the previous check, even when the ID stays the same.
const checks = new Map<string, CheckResult>()
const checkTime = () => new Date().toLocaleTimeString(uiLocale(), { hour: '2-digit', minute: '2-digit' })
function lastCheck(a?: Row) {
  if (!a) return
  const check = checks.get(a.id)
  return check?.updated === a.updated ? check : undefined
}

async function catalogCheck(account: Row) {
  const catalog = await loadCatalog(account)
  const models = catalog.map((m) => m.id)
  if (account.provider === 'codex' && !models.includes('auto')) models.unshift('auto')
  return { time: checkTime(), updated: account.updated || 0, models, catalog }
}

function suggestModel(provider: string, list: string[]) {
  const preferred = providers[provider]?.[1] || ''
  if (preferred && list.includes(preferred)) return preferred
  // Model lists often also include rerankers, embeddings or image generators.
  // Keep all entries available for manual selection, but favour text models.
  const chat = list.filter(
    (id) =>
      !/embed|moderation|rerank|whisper|transcrib|dall-e|image|audio|realtime|speech|tts|video|music|veo-|imagen-|ocr/i.test(
        id,
      ),
  )
  const stable = chat.filter((id) => !/preview|experimental|(?:19|20)\d\d[-_]\d\d/i.test(id))
  const candidates = stable.length ? stable : chat
  const family =
    /^(?:[^/]+\/)?(gpt-[4-9]|claude-sonnet|gemini-.*flash|llama|qwen|mistral|deepseek|grok|sonar|command)/i
  return candidates.find((v) => family.test(v)) || candidates[0] || ''
}

const oauthNames: Record<string, string> = {
  codex: 'ChatGPT',
  openrouter: 'OpenRouter',
  google: 'Google',
}
const oauthLogo = (p: string) => (p === 'codex' ? 'chatgpt' : p)

function ConnectionNote({
  result,
  model,
  provider,
}: {
  result?: CheckResult
  model: string
  provider: string
}) {
  if (!result) return null
  const { error, models, signedIn, time } = result
  const found = models?.includes(model) || (provider === 'codex' && model === 'auto')
  const status = error ? 'failed' : signedIn || (models?.length && found) ? 'ok' : 'notice'
  let text = error
  if (!text && signedIn !== undefined)
    text =
      (signedIn ? tr('Signed in to ', 'Đã đăng nhập ') : tr('Not signed in to ', 'Chưa đăng nhập ')) +
      (oauthNames[provider] || provider)
  if (!text && models) {
    text = !models.length
      ? tr('Model list is empty. Enter a model ID.', 'Danh sách trống. Nhập ID mô hình.')
      : !found && model
        ? tr(`${model} was not found in the list.`, 'Không tìm thấy ' + model + ' trong danh sách.')
        : tr(`${models.length} models`, models.length + ' mô hình')
  }
  return (
    <div className={'connection-note ' + status} role="status">
      {status === 'ok' ? <CheckCircle2 size={15} /> : <CircleAlert size={15} />}
      <span className="grow">{text}</span>
      <time>{time}</time>
    </div>
  )
}

const isLocalProvider = (p: string) => !!providerMeta[p]?.local
const isOAuthAccount = (a?: Row) => !!a && (a.provider === 'codex' || a.auth === 'oauth')

function openExternal(url: string, toast: (s: string) => void) {
  void rpc('open_link', { url }).catch((e) => toast(message(e)))
}

function ProviderTile({ provider, size = 20 }: { provider: string; size?: number }) {
  return (
    <span aria-hidden className="provider-logo" key={provider}>
      <Logo provider={oauthLogo(provider)} size={size} />
    </span>
  )
}

const getSections = (): { id: ProviderGroup; title: string }[] => [
  { id: 'oauth', title: tr('Sign in', 'Đăng nhập') },
  { id: 'local', title: tr('Local', 'Trên máy') },
  { id: 'api', title: tr('API Key', 'Khóa API') },
]
const providerId = (id: string) => (id === 'openrouter' ? 'openrouter:oauth' : id)
const oauthTitles: Record<string, string> = {
  codex: 'Login with ChatGPT',
  google: 'Google',
  openrouter: 'OpenRouter',
}
const getOAuthSubtitles = (): Record<string, string> => ({
  codex: 'Codex CLI',
  google: 'Gemini · OAuth Desktop',
  openrouter: tr('OAuth or API key', 'OAuth hoặc khóa API'),
})

export function Accounts() {
  const { account, data, popup, select, toast } = useApp()
  const [busy, setBusy] = useState<Record<string, string>>({})
  const [search, setSearch] = useState('')
  const [filter, setFilter] = useState<ProviderGroup | ''>('')
  async function check(a: Row, logout = false) {
    if (busy[a.id]) return
    setBusy((current) => ({ ...current, [a.id]: logout ? 'logout' : 'check' }))
    try {
      let result: CheckResult = { updated: a.updated, time: '' }
      if (logout) {
        await rpc('logout', { id: a.id })
        result.signedIn = false
        toast(tr('Signed out of ', 'Đã đăng xuất ') + a.name)
      } else if (a.provider === 'codex') {
        result.signedIn = await rpc('login_status', { id: a.id })
      } else {
        result = await catalogCheck(a)
      }
      checks.set(a.id, { ...result, time: checkTime() })
    } catch (e) {
      checks.set(a.id, { updated: a.updated, error: message(e), time: checkTime() })
    } finally {
      setBusy((current) => ({ ...current, [a.id]: '' }))
    }
  }

  const sections = getSections()
  const oauthSubtitles = getOAuthSubtitles()
  const q = search.trim().toLocaleLowerCase()
  const groups = sections
    .map((group) => ({
      ...group,
      ids: Object.keys(providers).filter((id) => {
        if (providerMeta[id]?.group !== group.id || (filter && filter !== group.id)) return false
        const haystack = [id, providerName(id), providerMeta[id]?.keywords].join(' ').toLocaleLowerCase()
        return !q || haystack.includes(q)
      }),
    }))
    .filter((g) => g.ids.length)
  return (
    <div className="page accounts">
      <div className="flex accounts-header">
        <h1>{tr('Models', 'Mô hình')}</h1>
        <button className="primary" onClick={() => popup('account')}>
          <Plus size={16} />
          {tr('Add account', 'Thêm tài khoản')}
        </button>
      </div>
      {!!data.accounts.length && (
        <section className="saved-accounts" aria-label={tr('Saved accounts', 'Tài khoản đã lưu')}>
          {data.accounts.map((a) => {
            const active = account?.id === a.id
            const result = lastCheck(a)
            const pending = !!busy[a.id]
            const codex = a.provider === 'codex'
            const oauth = isOAuthAccount(a)
            const retired = a.provider === 'githubmodels'
            const useModel = active ? account?.model : a.model
            const effort = selectedEffort(
              effortMap(a),
              useModel,
              modelInfo(result?.catalog, a.provider, useModel),
            )
            return (
              <article className="account-item" key={a.id} data-selected={active}>
                <div className="row">
                  <button
                    className="grow start"
                    aria-pressed={active}
                    disabled={retired}
                    title={tr('Select ', 'Chọn ') + a.name}
                    onClick={() => select(a.id)}
                  >
                    <ProviderTile provider={a.provider} size={21} />
                    <span className="stack">
                      <strong>
                        <span className="ellipsis">{a.name}</span>
                        {oauth && <span className="oauth-badge">OAuth</span>}
                        {active && (
                          <CheckCircle2
                            aria-label={tr('Active', 'Đang dùng')}
                            className="accent"
                            size={16}
                          />
                        )}
                      </strong>
                      <small className="ellipsis">
                        {retired
                          ? tr('GitHub Models has been retired', 'GitHub Models đã ngừng dịch vụ')
                          : codex && (!useModel || useModel === 'auto')
                            ? tr('Auto', 'Tự động')
                            : useModel}
                        {effort && ' · ' + effortLabel(effort)}
                      </small>
                    </span>
                  </button>
                  <div className="actions">
                    {oauth && (
                      <button
                        className="secondary"
                        disabled={pending}
                        onClick={() => popup('account', a, 'reconnect')}
                      >
                        <LogIn size={15} />
                        {result?.signedIn === false
                          ? tr('Sign in', 'Đăng nhập')
                          : tr('Reconnect', 'Kết nối lại')}
                      </button>
                    )}
                    {!retired && (
                      <button
                        className="icon"
                        title={tr('Test connection for ', 'Kiểm tra kết nối ') + a.name}
                        disabled={pending}
                        onClick={() => check(a)}
                      >
                        <RefreshCw className={busy[a.id] === 'check' ? 'spin' : ''} size={16} />
                      </button>
                    )}
                    {codex && result?.signedIn !== false && (
                      <button
                        className="icon"
                        disabled={pending}
                        title={tr('Sign out of ChatGPT', 'Đăng xuất ChatGPT')}
                        onClick={() => check(a, true)}
                      >
                        <LogOut size={16} />
                      </button>
                    )}
                    {!retired && (
                      <button
                        className="icon"
                        disabled={pending}
                        title={tr('Edit account', 'Sửa tài khoản')}
                        onClick={() => popup('account', a)}
                      >
                        <Pencil size={16} />
                      </button>
                    )}
                    <button
                      title={tr('Delete account', 'Xóa tài khoản')}
                      disabled={pending}
                      className="icon remove-account"
                      onClick={() => popup('delete', a, 'accounts')}
                    >
                      <Trash2 size={16} />
                    </button>
                  </div>
                </div>
                {pending ? (
                  <small role="status">
                    {busy[a.id] === 'logout'
                      ? tr('Signing out…', 'Đang đăng xuất…')
                      : tr('Checking…', 'Đang kiểm tra…')}
                  </small>
                ) : (
                  <ConnectionNote result={result} model={useModel} provider={a.provider} />
                )}
              </article>
            )
          })}
        </section>
      )}

      <div className="provider-directory-head">
        <div
          className="provider-filters"
          role="group"
          aria-label={tr('Connection type', 'Loại kết nối')}
        >
          {[{ id: '' as const, title: tr('All', 'Tất cả') }, ...sections].map(({ id, title }) => (
            <button key={id} aria-pressed={filter === id} onClick={() => setFilter(id)}>
              {title}
            </button>
          ))}
        </div>
        <div className="provider-search">
          <Search size={15} />
          <input
            type="search"
            aria-label={tr('Search providers', 'Tìm nhà cung cấp')}
            placeholder={tr('Search providers', 'Tìm nhà cung cấp')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          {search && (
            <button
              type="button"
              className="icon"
              title={tr('Clear search', 'Xóa tìm kiếm')}
              onClick={() => setSearch('')}
            >
              <X size={14} />
            </button>
          )}
        </div>
      </div>

      {groups.map(({ id: group, title, ids }) => (
        <section key={group} className={'provider-group ' + group} aria-label={title}>
          {group !== 'oauth' && !filter && <h3>{title}</h3>}
          <div className="provider-list">
            {ids.map((id) => (
              <button
                key={id}
                aria-label={oauthTitles[id] || providerName(id)}
                onClick={() => popup('account', undefined, providerId(id))}
              >
                <ProviderTile provider={id} size={group === 'oauth' ? 24 : 20} />
                <span className="stack grow">
                  <strong>{oauthTitles[id] || providerName(id)}</strong>
                  {oauthSubtitles[id] && <small>{oauthSubtitles[id]}</small>}
                </span>
                {group === 'oauth' ? (
                  <ChevronRight size={16} className="add-mark" />
                ) : (
                  <Plus size={16} className="add-mark" />
                )}
              </button>
            ))}
          </div>
        </section>
      ))}
      {!groups.length && (
        <div className="empty" role="status">
          {tr('No providers found', 'Không tìm thấy nhà cung cấp')}
        </div>
      )}
    </div>
  )
}

function defaultName(p: string, rows: Row[]) {
  const base = providers[p]?.[0] || p
  const used = new Set(rows.map((a) => a.name))
  if (!used.has(base)) return base
  let number = 2
  while (used.has(base + ' ' + number)) number++
  return base + ' ' + number
}

function parseInitial(initial: string): { provider: string; preferOAuth: boolean } {
  if (initial === 'openrouter:oauth') return { provider: 'openrouter', preferOAuth: true }
  return {
    provider: providers[initial] ? initial : 'codex',
    preferOAuth: initial === 'codex' || initial === 'google',
  }
}

export function AccountDialog({ item, initial = 'codex' }: { item?: Row; initial?: string }) {
  const { data, save, put, popup, select, toast } = useApp()
  const parsed = parseInitial(initial)
  const [p, setP] = useState<string>(item?.provider || parsed.provider)
  const [authMode, setAuthMode] = useState<'oauth' | 'apikey'>(() => {
    if (item?.provider === 'openrouter') return item.auth === 'oauth' ? 'oauth' : 'apikey'
    if (p === 'openrouter') return parsed.preferOAuth ? 'oauth' : 'apikey'
    if (p === 'codex' || p === 'google') return 'oauth'
    return 'apikey'
  })
  const [device, setDevice] = useState(false)
  const [name, setName] = useState<string>(item?.name || defaultName(p, data.accounts))
  const [model, setModel] = useState<string>(item?.model || providers[p]?.[1] || '')
  const [base, setBase] = useState<string>(item?.base || '')
  const [key, setKey] = useState('')
  const [efforts, setEfforts] = useState(() => effortMap(item))
  const [maxTokens, setMaxTokens] = useState<string>(item?.maxTokens ? String(item.maxTokens) : '')
  const [project, setProject] = useState<string>(item?.project || '')
  const [clientId, setClientId] = useState('')
  const [clientSecret, setClientSecret] = useState('')
  const [error, setError] = useState('')
  const [result, setResult] = useState<CheckResult | undefined>(() => lastCheck(item))
  const [pending, setPending] = useState('')
  const [authStep, setAuthStep] = useState<AuthStep>()
  const [saved, setSaved] = useState(item)
  const [custom, setCustom] = useState(false)
  const [modelEdited, setModelEdited] = useState(false)
  const [codexInfo, setCodexInfo] = useState<CodexInfo>()
  const authAbort = useRef<AbortController | null>(null)
  const open = useRef(true)

  useEffect(() => {
    open.current = true
    return () => {
      open.current = false
      authAbort.current?.abort()
    }
  }, [])

  useEffect(() => {
    if (p !== 'codex') return
    let active = true
    rpc('codex_info')
      .then((info: CodexInfo) => {
        if (active) setCodexInfo(info)
      })
      .catch(() => {})
    return () => {
      active = false
    }
  }, [p])

  const codex = p === 'codex'
  const google = p === 'google'
  const local = isLocalProvider(p)
  const compatible = p === 'compatible'
  const isOpenRouterOAuth = p === 'openrouter' && authMode === 'oauth'
  const isOAuthFlow = codex || google || isOpenRouterOAuth
  const hasGoogleReauth =
    google &&
    !!saved &&
    (!!clientId.trim() || !!clientSecret.trim() || project.trim() !== (saved.project || ''))
  const models = hasGoogleReauth ? [] : result?.models || []
  const listMode = models.length > 0 && !custom && (!model || models.includes(model))
  const modelId = model.trim() || (codex ? 'auto' : '')
  const info = modelInfo(hasGoogleReauth ? undefined : result?.catalog, p, modelId)
  const changedBase = !isOAuthFlow && !!saved && base.trim() !== (saved.base || '')
  const keyRequired =
    !isOAuthFlow && ((!saved?.hasKey && !local && !compatible) || !!(saved?.hasKey && changedBase))
  const parsedMaxTokens = maxTokens.trim() ? Number(maxTokens.trim()) : undefined

  // Only discover saved credentials. Never send a new key or address while the user is typing.
  const autoLoad =
    initial !== 'reconnect' &&
    !result?.catalog &&
    result?.signedIn !== false &&
    !result?.error &&
    !key &&
    !changedBase &&
    !hasGoogleReauth &&
    !pending &&
    !error &&
    saved
  useEffect(() => {
    if (!autoLoad) return
    let current = true
    catalogCheck(autoLoad)
      .then((check) => {
        if (!current) return
        checks.set(autoLoad.id, check)
        setResult(check)
      })
      .catch((e) => {
        if (current) setResult({ updated: autoLoad.updated, time: checkTime(), error: message(e) })
      })
    return () => {
      current = false
    }
  }, [autoLoad])

  function preferences(catalog = result?.catalog) {
    return Object.fromEntries(
      Object.entries(efforts).filter(([id]) => selectedEffort(efforts, id, modelInfo(catalog, p, id))),
    )
  }

  const values = (chosen = model, catalog = result?.catalog): Row => {
    const out: Row = {
      id: saved?.id || uid(),
      provider: p,
      name: name.trim(),
      model: chosen.trim(),
      base: isOAuthFlow ? '' : base.trim(),
      effortByModel: preferences(catalog),
      ...(parsedMaxTokens
        ? { maxTokens: Math.min(131072, Math.max(64, Math.round(parsedMaxTokens))) }
        : {}),
    }
    if (isOAuthFlow) {
      out.auth = 'oauth'
      if (google) out.project = project.trim() || saved?.project || ''
    } else if (key.trim()) {
      out.key = key.trim()
    }
    return out
  }

  function resetCheck() {
    setError('')
    setResult(undefined)
    setCustom(false)
    setEfforts({})
  }

  function validate() {
    if (
      parsedMaxTokens !== undefined &&
      (!Number.isFinite(parsedMaxTokens) || parsedMaxTokens < 64 || parsedMaxTokens > 131072)
    ) {
      throw new Error(
        tr(
          'Max tokens must be between 64 and 131072.',
          'Giới hạn token phải nằm trong khoảng 64 đến 131072.',
        ),
      )
    }
    if (isOAuthFlow) {
      if (
        google &&
        (!saved || clientId.trim() || clientSecret.trim() || project.trim() !== (saved.project || ''))
      ) {
        if (!clientId.trim().endsWith('.apps.googleusercontent.com')) {
          throw new Error(
            tr(
              'Enter a Google OAuth Client ID ending in .apps.googleusercontent.com.',
              'Nhập Google OAuth Client ID có đuôi .apps.googleusercontent.com.',
            ),
          )
        }
        if (!clientSecret.trim())
          throw new Error(
            tr('Enter the Desktop app Client Secret.', 'Nhập Client Secret của ứng dụng Desktop.'),
          )
        if (!project.trim())
          throw new Error(tr('Enter the Google Cloud Project ID.', 'Nhập Google Cloud Project ID.'))
      }
      return
    }
    if (keyRequired && !key.trim())
      throw new Error(
        changedBase
          ? tr('Re-enter the API key for the new URL.', 'Nhập lại khóa cho URL mới.')
          : tr('Enter the API key for this account.', 'Nhập khóa API của tài khoản này.'),
      )
    if (compatible && !base.trim())
      throw new Error(tr('Enter the compatible API base URL.', 'Nhập URL gốc của API tương thích.'))
    if (base.trim()) {
      let url: URL
      try {
        url = new URL(base.trim())
      } catch {
        throw new Error(tr('Invalid base URL.', 'URL gốc không hợp lệ.'))
      }
      const loopback =
        url.hostname === 'localhost' ||
        url.hostname === '[::1]' ||
        /^127\.\d+\.\d+\.\d+$/.test(url.hostname)
      if (
        (url.protocol !== 'https:' && !(url.protocol === 'http:' && loopback)) ||
        url.username ||
        url.password ||
        url.search ||
        url.hash
      ) {
        throw new Error(
          tr(
            'Use an HTTPS URL or local HTTP URL. Put the API key in its own field.',
            'Dùng URL HTTPS hoặc HTTP trên máy này. Hãy nhập khóa API vào ô riêng.',
          ),
        )
      }
    }
  }

  async function discover() {
    validate()
    setPending('models')
    setError('')
    setResult(undefined)
    const check = await catalogCheck({ ...values(), id: changedBase ? '' : saved?.id || '' })
    const list = check.models
    const selected =
      !model.trim() || (!saved && !modelEdited && !list.includes(model))
        ? suggestModel(p, list)
        : model.trim()
    setResult(check)
    setModel(selected)
    setCustom(!!selected && !list.includes(selected))
    return { selected, check }
  }

  async function runOAuth(chosenModel: string) {
    authAbort.current?.abort()
    const controller = new AbortController()
    authAbort.current = controller
    setError('')
    setPending('auth')
    setAuthStep({ stage: codex && device ? 'device' : 'browser' })
    const itemPayload: EventData = {
      ...(saved?.id ? { id: saved.id } : {}),
      provider: p,
      name: name.trim(),
      model: chosenModel || (codex ? 'auto' : providers[p]?.[1] || ''),
      effortByModel: preferences(),
      ...(parsedMaxTokens
        ? { maxTokens: Math.min(131072, Math.max(64, Math.round(parsedMaxTokens))) }
        : {}),
    }
    const payload: EventData = { item: itemPayload }
    if (codex) payload.device = device
    if (google) {
      payload.google = {
        clientId: clientId.trim(),
        clientSecret: clientSecret.trim(),
        project: project.trim(),
      }
    }
    try {
      let created: Row | undefined
      await authorize(payload, controller.signal, (ev) => {
        if (ev.event === 'auth') {
          setAuthStep({ stage: ev.stage, url: ev.url, code: ev.code })
        }
        if (ev.event === 'account' && ev.item) {
          created = ev.item
        }
      })
      if (!created)
        throw new Error(
          tr(
            'Did not receive account info after sign-in.',
            'Chưa nhận được thông tin tài khoản sau khi đăng nhập.',
          ),
        )
      put('accounts', created)
      setSaved(created)
      checks.set(created.id, {
        updated: created.updated,
        signedIn: true,
        time: checkTime(),
      })
      if (open.current) {
        select(created.id)
        popup()
        toast(tr('Connected ', 'Đã kết nối ') + created.name)
      } else {
        toast(tr('Saved ', 'Đã lưu ') + created.name)
      }
    } catch (e) {
      if ((e as Error).name === 'AbortError') {
        if (open.current) setError(tr('Sign-in cancelled.', 'Đã hủy đăng nhập.'))
      } else if (open.current) {
        setError(message(e))
      } else {
        toast(message(e))
      }
    } finally {
      if (authAbort.current === controller) authAbort.current = null
      if (open.current) {
        setPending('')
        setAuthStep(undefined)
      }
    }
  }

  const baseField = (
    <label>
      {tr('Base URL', 'URL gốc')}
      <input
        type="url"
        value={base}
        required={compatible}
        onChange={(e) => {
          setBase(e.target.value)
          resetCheck()
        }}
        placeholder={providers[p]?.[2] || ''}
        spellCheck={false}
      />
    </label>
  )
  const canKeepKey = !!saved?.hasKey && !changedBase
  const submitLabel = () => {
    if (pending === 'auth') return tr('Waiting for sign-in…', 'Đang chờ đăng nhập…')
    if (isOAuthFlow && (!saved || hasGoogleReauth)) {
      if (codex) return device ? tr('Get device code', 'Lấy mã thiết bị') : 'Login with ChatGPT'
      if (google) return tr('Sign in with Google', 'Đăng nhập bằng Google')
      return tr('Sign in with OpenRouter', 'Đăng nhập bằng OpenRouter')
    }
    if (!isOAuthFlow && !model.trim()) return tr('Discover model & save', 'Tìm mô hình và lưu')
    return tr('Save account', 'Lưu tài khoản')
  }

  return (
    <Dialog
      title={
        item
          ? tr('Edit account', 'Sửa tài khoản')
          : codex
            ? tr('Sign in with ChatGPT', 'Đăng nhập với ChatGPT')
            : tr('Add account', 'Thêm tài khoản')
      }
      close={() => {
        authAbort.current?.abort()
        popup()
      }}
    >
      <form
        className="account-form"
        onSubmit={async (e) => {
          e.preventDefault()
          setError('')
          try {
            validate()
            if (isOAuthFlow && (!saved || hasGoogleReauth)) {
              await runOAuth(model.trim())
              return
            }
            let chosen = model.trim(),
              checked = result
            if (!isOAuthFlow && !chosen) {
              const { selected, check } = await discover()
              if (!open.current) return
              if (!selected)
                throw new Error(
                  tr(
                    'Enter a chat model ID to save this account.',
                    'Nhập ID của mô hình trò chuyện để lưu tài khoản.',
                  ),
                )
              chosen = selected
              checked = check
            }
            setPending('save')
            const savedAccount = await save(
              'accounts',
              values(chosen || (codex ? 'auto' : ''), checked?.catalog),
            )
            setSaved(savedAccount)
            if (checked) checks.set(savedAccount.id, { ...checked, updated: savedAccount.updated })
            if (open.current) {
              select(savedAccount.id)
              popup()
              toast(tr('Selected ', 'Đã chọn ') + savedAccount.name)
            } else toast(tr('Saved ', 'Đã lưu ') + savedAccount.name)
          } catch (e) {
            if (open.current) setError(message(e))
            else toast(message(e))
          } finally {
            if (pending !== 'auth') setPending('')
          }
        }}
      >
        <fieldset disabled={!!pending}>
          <label>
            {tr('Provider', 'Nhà cung cấp')}
            <div className="provider-select-row">
              <ProviderTile provider={p} size={17} />
              <select
                value={p}
                disabled={!!saved}
                onChange={(e) => {
                  const v = e.target.value
                  setP(v)
                  setAuthMode(v === 'openrouter' || v === 'codex' || v === 'google' ? 'oauth' : 'apikey')
                  setName(defaultName(v, data.accounts))
                  setModel(providers[v]?.[1] || '')
                  setModelEdited(false)
                  setBase('')
                  setKey('')
                  setMaxTokens('')
                  setProject('')
                  setClientId('')
                  setClientSecret('')
                  resetCheck()
                }}
              >
                {Object.keys(providers).map((id) => (
                  <option value={id} key={id}>
                    {providerName(id)}
                  </option>
                ))}
              </select>
            </div>
          </label>

          {p === 'openrouter' && !saved && (
            <div
              className="seg-control"
              role="tablist"
              aria-label={tr('OpenRouter connection method', 'Cách kết nối OpenRouter')}
            >
              <button
                type="button"
                role="tab"
                aria-selected={authMode === 'oauth'}
                className={authMode === 'oauth' ? 'on' : ''}
                onClick={() => {
                  setAuthMode('oauth')
                  resetCheck()
                }}
              >
                <Globe size={15} />
                {tr('OAuth Sign-in', 'Đăng nhập OAuth')}
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={authMode === 'apikey'}
                className={authMode === 'apikey' ? 'on' : ''}
                onClick={() => {
                  setAuthMode('apikey')
                  resetCheck()
                }}
              >
                <KeyRound size={15} />
                {tr('API Key', 'Khóa API')}
              </button>
            </div>
          )}

          <label>
            {tr('Account name', 'Tên tài khoản')}
            <input
              required
              maxLength={64}
              value={name}
              placeholder={tr('e.g. Work', 'Ví dụ · Công việc')}
              onChange={(e) => setName(e.target.value)}
            />
          </label>

          {codex && (
            <>
              {codexInfo && (
                <div className={'cli-status ' + (codexInfo.available ? 'ok' : 'missing')}>
                  {codexInfo.available ? <CheckCircle2 size={14} /> : <CircleAlert size={14} />}
                  <span className="grow">
                    {codexInfo.available
                      ? `Codex CLI ${codexInfo.version}`
                      : codexInfo.error || tr('Codex CLI not found.', 'Chưa tìm thấy Codex CLI.')}
                  </span>
                  {!codexInfo.available && (
                    <button
                      type="button"
                      className="link"
                      onClick={() => openExternal('https://developers.openai.com/codex/cli/', toast)}
                    >
                      {tr('Install', 'Cài đặt')}
                      <ExternalLink size={13} />
                    </button>
                  )}
                </div>
              )}
              <div
                className="seg-control"
                role="tablist"
                aria-label={tr('ChatGPT login method', 'Phương thức đăng nhập ChatGPT')}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={!device}
                  className={!device ? 'on' : ''}
                  onClick={() => setDevice(false)}
                >
                  <Globe size={15} />
                  {tr('Browser', 'Trình duyệt')}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={device}
                  className={device ? 'on' : ''}
                  onClick={() => setDevice(true)}
                >
                  <Smartphone size={15} />
                  {tr('Device code', 'Mã thiết bị')}
                </button>
              </div>
            </>
          )}

          {google && (
            <>
              {saved ? (
                <div className="oauth-saved-note">
                  <ShieldCheck size={16} />
                  <span>
                    {tr('Google OAuth linked · Project ', 'Đã liên kết Google OAuth · Dự án ')}
                    <code>{saved.project || project}</code>
                  </span>
                </div>
              ) : null}
              <details open={!saved}>
                <summary>
                  {saved
                    ? tr('Reconnect Google OAuth', 'Kết nối lại Google OAuth')
                    : tr('Google Desktop App Credentials', 'Thông tin ứng dụng Google Desktop')}
                </summary>
                <div className="details-fields">
                  <label>
                    Google Cloud Project ID
                    <input
                      value={project}
                      required={!saved}
                      spellCheck={false}
                      placeholder="my-gemini-project"
                      onChange={(e) => setProject(e.target.value)}
                    />
                  </label>
                  <label>
                    OAuth Client ID
                    <input
                      value={clientId}
                      required={!saved}
                      spellCheck={false}
                      placeholder="123456-abc.apps.googleusercontent.com"
                      onChange={(e) => setClientId(e.target.value)}
                    />
                  </label>
                  <label>
                    OAuth Client Secret
                    <input
                      type="password"
                      autoComplete="new-password"
                      value={clientSecret}
                      required={!saved}
                      placeholder={tr('Paste Client Secret', 'Dán Client Secret')}
                      onChange={(e) => setClientSecret(e.target.value)}
                    />
                  </label>
                  <div className="helper-links">
                    <button
                      type="button"
                      className="link"
                      onClick={() =>
                        openExternal('https://console.cloud.google.com/auth/clients', toast)
                      }
                    >
                      {tr('Create Client ID', 'Tạo Client ID')}
                      <ExternalLink size={12} />
                    </button>
                    <button
                      type="button"
                      className="link"
                      onClick={() => openExternal('https://ai.google.dev/gemini-api/docs/oauth', toast)}
                    >
                      {tr('Gemini OAuth docs', 'Tài liệu OAuth Gemini')}
                      <ExternalLink size={12} />
                    </button>
                  </div>
                </div>
              </details>
            </>
          )}

          {isOpenRouterOAuth && saved && (
            <div className="oauth-saved-note">
              <ShieldCheck size={16} />
              <span>{tr('Connected to OpenRouter', 'Đã kết nối OpenRouter')}</span>
            </div>
          )}

          {!isOAuthFlow && (
            <>
              {(local || compatible) && baseField}
              <label>
                {tr('API Key', 'Khóa API')}
                <input
                  type="password"
                  autoComplete="new-password"
                  required={keyRequired}
                  value={key}
                  onChange={(e) => {
                    setKey(e.target.value)
                    resetCheck()
                  }}
                  placeholder={
                    canKeepKey
                      ? tr('Leave blank to keep current key', 'Để trống để giữ khóa hiện tại')
                      : keyRequired
                        ? tr('Paste API key', 'Dán khóa API')
                        : tr('Optional', 'Không bắt buộc')
                  }
                />
              </label>
              {!local && !compatible && (
                <details open={!!item?.base}>
                  <summary>{tr('Custom base URL', 'Tùy chỉnh URL gốc')}</summary>
                  <div className="details-fields">
                    {baseField}
                    <small>
                      {tr(
                        'Only use servers you trust. This server receives your API key and chat content.',
                        'Chỉ dùng máy chủ bạn tin cậy. Máy chủ này sẽ nhận khóa API và nội dung chat.',
                      )}
                    </small>
                  </div>
                </details>
              )}
            </>
          )}

          <div className="account-model">
            <div className="flex">
              <label htmlFor="model-id">{tr('Model', 'Mô hình')}</label>
              {!!models.length && (
                <button
                  className="link"
                  type="button"
                  onClick={() => {
                    if (!listMode && !models.includes(model)) setModel('')
                    setCustom(listMode)
                  }}
                >
                  {listMode
                    ? tr('Enter ID manually', 'Nhập ID thủ công')
                    : tr('Pick from list', 'Chọn từ danh sách')}
                </button>
              )}
            </div>
            <div className="actions">
              {listMode ? (
                <select
                  id="model-id"
                  aria-label={tr('Available models', 'Mô hình khả dụng')}
                  value={model}
                  onChange={(e) => {
                    setModel(e.target.value)
                    setModelEdited(true)
                  }}
                >
                  <option value="" disabled>
                    {tr('Select model', 'Chọn mô hình')}
                  </option>
                  {models.map((v) => (
                    <option key={v} value={v}>
                      {v}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id="model-id"
                  value={model}
                  list="account-models"
                  spellCheck={false}
                  onChange={(e) => {
                    setModel(e.target.value)
                    setCustom(true)
                    setModelEdited(true)
                  }}
                  placeholder={
                    codex ? 'auto' : tr('ID or leave blank to auto-pick', 'ID hoặc để trống để tự chọn')
                  }
                  maxLength={512}
                />
              )}
              {(!isOAuthFlow || saved) && (
                <button
                  type="button"
                  className="secondary"
                  title={tr('Load model list', 'Tải danh sách mô hình')}
                  disabled={!!autoLoad || hasGoogleReauth}
                  onClick={async () => {
                    try {
                      await discover()
                    } catch (e) {
                      setError(message(e))
                    } finally {
                      setPending('')
                    }
                  }}
                >
                  <RefreshCw className={autoLoad || pending === 'models' ? 'spin' : ''} />
                  {autoLoad || pending === 'models'
                    ? tr('Loading', 'Đang tải')
                    : tr('Load models', 'Tải model')}
                </button>
              )}
            </div>
            <datalist id="account-models">
              {models.map((v) => (
                <option key={v} value={v} />
              ))}
            </datalist>
            {!error && !hasGoogleReauth && <ConnectionNote result={result} model={model} provider={p} />}
          </div>

          {modelId && (
            <EffortControl
              key={modelId}
              provider={p}
              info={info}
              value={selectedEffort(efforts, modelId, info)}
              onChange={(value) => setEfforts((prev) => ({ ...prev, [modelId]: value }))}
            />
          )}

          {!codex && (
            <details open={!!item?.maxTokens}>
              <summary>{tr('Advanced options', 'Tùy chọn nâng cao')}</summary>
              <div className="details-fields">
                <label>
                  {tr('Max output tokens', 'Giới hạn token trả lời (Max Tokens)')}
                  <input
                    type="number"
                    min={64}
                    max={131072}
                    placeholder={tr('Model default', 'Mặc định của mô hình')}
                    value={maxTokens}
                    onChange={(e) => setMaxTokens(e.target.value)}
                  />
                </label>
              </div>
            </details>
          )}
        </fieldset>

        {pending === 'auth' && authStep && (
          <div className="oauth-progress" role="status">
            {authStep.stage === 'device' ? (
              <>
                <div className="flex">
                  <strong>{tr('Enter device code on OpenAI', 'Nhập mã thiết bị trên OpenAI')}</strong>
                  <RefreshCw size={14} className="spin accent" />
                </div>
                {authStep.code ? (
                  <div className="device-code-box">
                    <code className="device-code">{authStep.code}</code>
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => {
                        void navigator.clipboard.writeText(authStep.code!)
                        toast(tr('Device code copied', 'Đã sao chép mã thiết bị'))
                      }}
                    >
                      <Copy size={14} />
                      {tr('Copy', 'Sao chép')}
                    </button>
                  </div>
                ) : (
                  <small>
                    {tr('Generating device code from Codex CLI…', 'Đang tạo mã thiết bị từ Codex CLI…')}
                  </small>
                )}
                <div className="actions">
                  <button
                    type="button"
                    className="secondary"
                    onClick={() =>
                      openExternal(authStep.url || 'https://auth.openai.com/codex/device', toast)
                    }
                  >
                    <ExternalLink size={14} />
                    {tr('Open verification page', 'Mở trang xác nhận')}
                  </button>
                  <button type="button" className="subtle" onClick={() => authAbort.current?.abort()}>
                    {tr('Cancel sign-in', 'Hủy đăng nhập')}
                  </button>
                </div>
              </>
            ) : (
              <>
                <div className="flex">
                  <strong>
                    {tr('Complete sign-in in your browser', 'Hoàn tất đăng nhập trong trình duyệt')}
                  </strong>
                  <RefreshCw size={14} className="spin accent" />
                </div>
                <div className="actions">
                  {authStep.url && (
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => openExternal(authStep.url!, toast)}
                    >
                      <ExternalLink size={14} />
                      {tr('Reopen login page', 'Mở lại trang đăng nhập')}
                    </button>
                  )}
                  <button type="button" className="subtle" onClick={() => authAbort.current?.abort()}>
                    {tr('Cancel sign-in', 'Hủy đăng nhập')}
                  </button>
                </div>
              </>
            )}
          </div>
        )}

        {isOpenRouterOAuth && !saved && !pending && (
          <div className="login-hint">
            <ShieldCheck size={17} />
            <span className="grow">
              <button
                type="button"
                className="link"
                onClick={() => openExternal('https://openrouter.ai/settings/keys', toast)}
              >
                {tr('Manage keys', 'Quản lý khóa')}
              </button>
            </span>
          </div>
        )}

        {codex && saved && !pending && (
          <div className="reauth-bar">
            <button type="button" className="secondary" onClick={() => runOAuth(model.trim())}>
              <LogIn size={15} />
              {device ? tr('Device code', 'Mã thiết bị') : tr('Sign in again', 'Đăng nhập lại')}
            </button>
          </div>
        )}

        {isOpenRouterOAuth && saved && !pending && (
          <div className="reauth-bar">
            <button type="button" className="secondary" onClick={() => runOAuth(model.trim())}>
              <LogIn size={15} />
              {tr('Reconnect', 'Kết nối lại')}
            </button>
          </div>
        )}

        {error && (
          <div className="error" role="alert">
            {error}
          </div>
        )}
        <div className="end">
          <button
            type="button"
            className="secondary"
            onClick={() => {
              authAbort.current?.abort()
              popup()
            }}
          >
            {tr('Close', 'Đóng')}
          </button>
          <button disabled={!!pending || !name.trim()} className="primary">
            {isOAuthFlow && (!saved || hasGoogleReauth) && pending !== 'auth' && (
              <Logo provider={oauthLogo(p)} size={16} />
            )}
            {submitLabel()}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

const getApps = () => ({
  github: {
    name: 'GitHub',
    logo: 'github',
    hint: tr('Read and import issues from a repository.', 'Đọc và nhập issue từ một kho mã.'),
  },
  linear: {
    name: 'Linear',
    logo: 'linear',
    hint: tr('Import issues assigned to you.', 'Nhập issue đang giao cho bạn.'),
  },
  mcp: {
    name: 'MCP · HTTP',
    logo: 'mcp',
    hint: tr('Use a Streamable HTTP server.', 'Dùng máy chủ Streamable HTTP.'),
  },
  stdio: {
    name: 'MCP · stdio',
    logo: 'stdio',
    hint: tr('Run a local MCP server process.', 'Chạy chương trình MCP trên máy.'),
  },
})
type AppType = ReturnType<typeof getApps> extends infer T ? keyof T : never

export function Apps() {
  const { data, popup, save } = useApp()
  const apps = getApps()
  return (
    <div className="page">
      <h1>{tr('Connections', 'Kết nối ứng dụng')}</h1>

      {!!data.apps.length && <h3>{tr('Connected', 'Đã kết nối')}</h3>}
      {data.apps.map((a) => {
        const meta = apps[a.type as AppType]
        return (
          <div key={a.id} className="row">
            <button className="start grow" onClick={() => popup('issues', a)}>
              <span className="tile">
                <Logo provider={meta?.logo || a.type} size={20} />
              </span>
              <div className="stack">
                <strong>{a.name}</strong>
                <small>
                  {a.tools
                    ? a.tools.length +
                      ' ' +
                      tr('tools', 'công cụ') +
                      (a.resources?.length
                        ? ' · ' + a.resources.length + ' ' + tr('resources', 'tài nguyên')
                        : '') +
                      ' · ' +
                      (meta?.name || a.type)
                    : tr('View and import issues', 'Xem và nhập issue')}
                </small>
              </div>
              <ChevronRight />
            </button>
            <Switch
              on={a.enabled}
              title={tr('Allow Agent to use', 'Cho Agent sử dụng')}
              toggle={() => save('apps', { ...a, enabled: !a.enabled })}
            />
            <button
              className="icon"
              title={tr('Disconnect', 'Gỡ kết nối')}
              onClick={() => popup('delete', a, 'apps')}
            >
              <Trash2 />
            </button>
          </div>
        )
      })}
      <h3>{tr('Add connection', 'Thêm kết nối')}</h3>
      {Object.entries(apps).map(([id, { name, logo, hint }]) => (
        <button key={id} className="row full" onClick={() => popup('app', undefined, id)}>
          <span className="tile">
            <Logo provider={logo} size={20} />
          </span>
          <span className="stack grow">
            <strong>{name}</strong>
            <small>{hint}</small>
          </span>
          <Plus />
        </button>
      ))}
    </div>
  )
}

export function ConnectDialog({ type }: { type: string }) {
  const { put, popup, toast } = useApp()
  const [pending, setPending] = useState(false),
    [error, setError] = useState('')
  const [oauth, setOauth] = useState(false)
  const info = getApps()[type as AppType]
  return (
    <Dialog title={tr('Connect ', 'Kết nối ') + info.name} close={() => popup()}>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          setError('')
          setPending(true)
          try {
            const item: any = {
              ...Object.fromEntries(new FormData(e.currentTarget)),
              id: uid(),
              type,
              enabled: true,
            }
            if (type === 'stdio')
              item.args = item.args
                .split('\n')
                .map((a: string) => a.trim())
                .filter(Boolean)
            if (type === 'mcp' && oauth) {
              item.auth = 'oauth'
              delete item.key
            }
            const a = await rpc('connect', { item })
            put('apps', a)
            popup()
            toast(tr('Connected ', 'Đã kết nối ') + a.name)
          } catch (e) {
            setError(message(e))
          } finally {
            setPending(false)
          }
        }}
      >
        <div className="oauth-saved-note">
          <Logo provider={info.logo} size={20} />
          <span>{info.hint}</span>
        </div>
        <label>
          {tr('Connection name', 'Tên kết nối')}
          <input name="name" defaultValue={info.name} required />
        </label>
        {type === 'github' && (
          <label>
            {tr('Repository', 'Kho mã')}
            <input name="repo" placeholder="owner/repository" required />
          </label>
        )}
        {type === 'mcp' && (
          <>
            <label>
              {tr('Server URL', 'URL máy chủ')}
              <input type="url" name="url" placeholder="https://example.org/mcp" required />
            </label>
            <label className="check-row">
              <input type="checkbox" checked={oauth} onChange={(e) => setOauth(e.target.checked)} />
              <span>{tr('Sign in with browser (OAuth)', 'Đăng nhập bằng trình duyệt (OAuth)')}</span>
            </label>
          </>
        )}
        {type === 'stdio' ? (
          <>
            <label>
              {tr('Executable', 'Tệp thực thi')}
              <input name="command" placeholder="node" required />
            </label>
            <label>
              {tr('Arguments (one per line)', 'Tham số, mỗi dòng một giá trị')}
              <textarea name="args" rows={3} placeholder="C:\MCP\server.js" />
            </label>
            <small className="warning">
              {tr(
                'This runs a program with your user permissions. Only use trusted sources. Arguments are stored as plain text — do not put secrets here.',
                'Kết nối sẽ chạy chương trình với quyền của bạn. Chỉ chọn nguồn tin cậy. Tham số được lưu dưới dạng văn bản, không nhập khóa ở đây.',
              )}
            </small>
          </>
        ) : (
          !(type === 'mcp' && oauth) && (
            <label>
              {type === 'mcp' ? 'Bearer token' : tr('Access token', 'Khóa truy cập')}
              <input
                type="password"
                name="key"
                required={type === 'linear'}
                placeholder={type === 'linear' ? 'Linear API key' : tr('Optional', 'Không bắt buộc')}
                autoComplete="new-password"
              />
            </label>
          )
        )}
        {error && <div className="error">{error}</div>}
        <div className="end">
          <button className="primary" disabled={pending}>
            <PlugZap />
            {pending
              ? tr('Connecting…', 'Đang kết nối…')
              : type === 'mcp' && oauth
                ? tr('Sign in & connect', 'Đăng nhập & kết nối')
                : tr('Test and connect', 'Kiểm tra và kết nối')}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

export function AppInfo({ item }: { item: Row }) {
  const { popup, save, toast, data, put } = useApp()
  const [issues, setIssues] = useState<Row[]>(),
    [info, setInfo] = useState<Row>(item),
    [error, setError] = useState('')
  const isMcp = info.type === 'mcp' || info.type === 'stdio'
  return (
    <Dialog title={info.name} close={() => popup()}>
      {isMcp ? (
        <div className="log">
          <div className="actions">
            <button
              type="button"
              className="secondary"
              onClick={async () => {
                try {
                  setError('')
                  const updated = await rpc('refresh_app', { id: info.id })
                  setInfo(updated)
                  put('apps', updated)
                  toast(tr('Connection refreshed', 'Đã làm mới kết nối'))
                } catch (e) {
                  setError(message(e))
                }
              }}
            >
              <RefreshCw />
              {tr('Refresh tools', 'Làm mới công cụ')}
            </button>
          </div>
          {error && <p className="error">{error}</p>}
          {!info.tools?.length && (
            <small>{tr('Server did not advertise any tools.', 'Máy chủ chưa cung cấp công cụ.')}</small>
          )}
          {info.tools?.map((t: Row) => (
            <details key={t.name}>
              <summary>{t.name}</summary>
              <p>{t.description}</p>
              <pre>{JSON.stringify(t.inputSchema, null, 2)}</pre>
            </details>
          ))}
          {!!info.resources?.length && (
            <details>
              <summary>
                {tr('Resources', 'Tài nguyên')} ({info.resources.length})
              </summary>
              <pre>{info.resources.map((r: Row) => `${r.name || ''} · ${r.uri}`).join('\n')}</pre>
            </details>
          )}
          {!!info.prompts?.length && (
            <details>
              <summary>
                {tr('Prompts', 'Mẫu lời nhắc')} ({info.prompts.length})
              </summary>
              <pre>
                {info.prompts
                  .map((p: Row) => `${p.name}${p.description ? ' — ' + p.description : ''}`)
                  .join('\n')}
              </pre>
            </details>
          )}
        </div>
      ) : (
        <>
          <button
            className="secondary"
            onClick={async () => {
              try {
                setError('')
                setIssues(await rpc('issues', { id: info.id }))
              } catch (e) {
                setError(message(e))
              }
            }}
          >
            <RefreshCw />
            {tr('Load issues', 'Tải issue')}
          </button>
          {error && <p className="error">{error}</p>}
          {issues && !issues.length && <small>{tr('No issues found.', 'Không có issue.')}</small>}
          {issues?.map((v) => {
            const added = data.tasks.some((t) => t.note === v.url)
            return (
              <div className="row" key={v.url}>
                <span className="grow">
                  {v.ref} · {v.title}
                </span>
                <button
                  disabled={added}
                  className="icon"
                  title={tr('Import to tasks', 'Nhập vào việc cần làm')}
                  onClick={async () => {
                    await save('tasks', { ...newTask(v.title, info.name), note: v.url })
                    toast(tr('Issue imported', 'Đã nhập issue'))
                  }}
                >
                  {added ? <Check /> : <Plus />}
                </button>
              </div>
            )
          })}
        </>
      )}
    </Dialog>
  )
}
