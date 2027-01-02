import { useEffect, useRef, useState } from 'react'
import {
  Check,
  CheckCircle2,
  CircleAlert,
  ChevronDown,
  Import,
  LogIn,
  LogOut,
  RefreshCw,
} from 'lucide-react'
import { authorize, message, rpc, type Row } from './api'
import { Dialog, Switch, useApp } from './state'
import { Logo } from './logos'
import { tr, uiLocale } from './i18n'

import './cloud.css'

function formatSyncTime(ts?: number) {
  if (!ts) return tr('Not synced yet', 'Chưa đồng bộ')
  const d = new Date(ts)
  const sameDay = d.toDateString() === new Date().toDateString()
  return sameDay
    ? tr('At ', 'Lúc ') + d.toLocaleTimeString(uiLocale(), { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleString(uiLocale(), {
        day: '2-digit',
        month: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
      })
}

export function CloudAvatar({
  cloud,
  fallback,
  size = 40,
}: {
  cloud?: Row | null
  fallback?: string
  size?: number
}) {
  const [broken, setBroken] = useState('')
  const avatar = cloud?.avatarUrl || ''
  const src =
    broken !== avatar &&
    /^https:\/\/(?:[\w.-]+\.googleusercontent\.com|avatars\.githubusercontent\.com)\//i.test(avatar)
      ? avatar
      : ''
  const letter = (cloud?.displayName || fallback || cloud?.email || 'C').charAt(0).toUpperCase()
  if (src) {
    return (
      <img
        className="cloud-avatar-img"
        src={src}
        alt=""
        width={size}
        height={size}
        style={{ width: size, height: size }}
        onError={() => setBroken(src)}
        referrerPolicy="no-referrer"
      />
    )
  }
  return (
    <span className="cloud-avatar-letter" style={{ width: size, height: size }}>
      {letter}
    </span>
  )
}

export function CloudAuthDialog({ initial = 'signin' }: { initial?: string }) {
  const { popup, setCloud, syncCloud, toast } = useApp()
  const [tab, setTab] = useState<'signin' | 'signup' | 'reset'>(
    initial === 'signup' ? 'signup' : 'signin',
  )
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [displayName, setDisplayName] = useState('')
  const [pending, setPending] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const abortRef = useRef<AbortController | null>(null)
  const mounted = useRef(true)

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      abortRef.current?.abort()
    }
  }, [])

  async function oauth(provider: 'google' | 'github') {
    abortRef.current?.abort()
    const controller = new AbortController()
    abortRef.current = controller
    setError('')
    setNotice('')
    setPending(provider)
    try {
      let session: Row | undefined
      await authorize(
        { item: { provider: provider === 'google' ? 'supabase_google' : 'supabase_github' } },
        controller.signal,
        (ev) => {
          if (ev.event === 'cloud' && ev.item) session = ev.item
        },
      )
      if (!session)
        throw new Error(
          tr(
            'Did not receive a login session from Supabase.',
            'Chưa nhận được phiên đăng nhập từ Supabase.',
          ),
        )
      await setCloud(session)
      if (mounted.current) {
        popup()
        toast(tr('Signed in as ', 'Đã đăng nhập ') + (session.displayName || session.email))
      }
      if (session.syncTasks || session.syncSettings) void syncCloud(true)
    } catch (e) {
      if ((e as Error).name === 'AbortError') {
        if (mounted.current) setError('')
      } else if (mounted.current) {
        setError(message(e))
      }
    } finally {
      if (abortRef.current === controller) abortRef.current = null
      if (mounted.current) setPending('')
    }
  }

  useEffect(() => {
    if (initial === 'google' || initial === 'github') {
      void oauth(initial)
    }
  }, [])

  async function submitEmail(e: React.FormEvent) {
    e.preventDefault()
    setError('')
    setNotice('')
    setPending('email')
    try {
      if (tab === 'reset') {
        await rpc('cloud_recover', { email: email.trim() })
        setNotice(tr('Check your email to reset your password.', 'Kiểm tra email để đặt lại mật khẩu.'))
        setTab('signin')
        return
      }
      if (tab === 'signup') {
        if (password !== confirm) {
          setError(tr('Passwords do not match.', 'Mật khẩu nhập lại không khớp.'))
          return
        }
        const res = await rpc('cloud_signup', {
          email: email.trim(),
          password,
          displayName: displayName.trim(),
        })
        if (res.needsConfirmation) {
          setNotice(
            tr(
              `Open the confirmation email at ${res.email} to continue.`,
              `Mở email xác nhận tại ${res.email} để tiếp tục.`,
            ),
          )
          setTab('signin')
          return
        }
        await setCloud(res.session)
        popup()
        toast(tr('Welcome ', 'Chào mừng ') + (res.session.displayName || res.session.email))
        if (res.session.syncTasks || res.session.syncSettings) void syncCloud(true)
      } else {
        const session = await rpc('cloud_login', { email: email.trim(), password })
        await setCloud(session)
        popup()
        toast(tr('Signed in as ', 'Đã đăng nhập ') + (session.displayName || session.email))
        if (session.syncTasks || session.syncSettings) void syncCloud(true)
      }
    } catch (err) {
      setError(message(err))
    } finally {
      setPending('')
    }
  }

  const isOAuthWaiting = pending === 'google' || pending === 'github'

  return (
    <Dialog
      title={
        tab === 'reset'
          ? tr('Reset password', 'Đặt lại mật khẩu')
          : tr('Codey account', 'Tài khoản Codey')
      }
      close={() => {
        if (pending === 'email') return
        abortRef.current?.abort()
        popup()
      }}
    >
      <div className="cloud-auth" data-stage={pending || tab}>
        {tab !== 'reset' && (
          <>
            <div
              className="seg-control"
              role="group"
              aria-label={tr('Account mode', 'Chế độ tài khoản')}
            >
              {(['signin', 'signup'] as const).map((option) => (
                <button
                  type="button"
                  key={option}
                  disabled={!!pending}
                  aria-pressed={tab === option}
                  className={tab === option ? 'on' : ''}
                  onClick={() => {
                    setTab(option)
                    setError('')
                    setNotice('')
                  }}
                >
                  {option === 'signin'
                    ? tr('Sign in', 'Đăng nhập')
                    : tr('Create account', 'Tạo tài khoản')}
                </button>
              ))}
            </div>
            {isOAuthWaiting ? (
              <div className="cloud-wait" role="status">
                <div className="cloud-orbit">
                  <Logo provider={pending} size={27} />
                </div>
                <strong>
                  {tr(
                    `Sign in with ${pending === 'google' ? 'Google' : 'GitHub'} in your browser`,
                    `Đăng nhập ${pending === 'google' ? 'Google' : 'GitHub'} trong trình duyệt`,
                  )}
                </strong>
                <button type="button" className="secondary" onClick={() => abortRef.current?.abort()}>
                  {tr('Cancel', 'Hủy')}
                </button>
              </div>
            ) : (
              <>
                <div className="oauth-btn-row">
                  {(['google', 'github'] as const).map((provider) => (
                    <button
                      key={provider}
                      type="button"
                      className="secondary oauth-provider-btn"
                      disabled={!!pending}
                      onClick={() => void oauth(provider)}
                    >
                      <Logo provider={provider} size={18} />
                      {provider === 'google' ? 'Google' : 'GitHub'}
                    </button>
                  ))}
                </div>
                <div className="auth-divider">
                  <span>{tr('or', 'hoặc')}</span>
                </div>
              </>
            )}
          </>
        )}
        {!isOAuthWaiting && (
          <form key={tab} onSubmit={submitEmail}>
            <fieldset disabled={!!pending}>
              {tab === 'signup' && (
                <label>
                  {tr('Display name', 'Tên hiển thị')}
                  <input
                    maxLength={64}
                    value={displayName}
                    autoComplete="name"
                    onChange={(e) => setDisplayName(e.target.value)}
                  />
                </label>
              )}
              <label>
                Email
                <input
                  type="email"
                  required
                  autoComplete="email"
                  value={email}
                  placeholder={tr('you@example.com', 'ban@example.com')}
                  onChange={(e) => setEmail(e.target.value)}
                />
              </label>
              {tab !== 'reset' && (
                <label>
                  <div className="flex">
                    <span>{tr('Password', 'Mật khẩu')}</span>
                    {tab === 'signin' && (
                      <button
                        type="button"
                        className="link"
                        onClick={() => {
                          setTab('reset')
                          setError('')
                          setNotice('')
                        }}
                      >
                        {tr('Forgot password?', 'Quên mật khẩu?')}
                      </button>
                    )}
                  </div>
                  <input
                    type="password"
                    required
                    minLength={tab === 'signup' ? 6 : 1}
                    autoComplete={tab === 'signup' ? 'new-password' : 'current-password'}
                    value={password}
                    placeholder={
                      tab === 'signup' ? tr('At least 6 characters', 'Tối thiểu 6 ký tự') : ''
                    }
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </label>
              )}
              {tab === 'signup' && (
                <label>
                  {tr('Confirm password', 'Nhập lại mật khẩu')}
                  <input
                    type="password"
                    required
                    minLength={6}
                    autoComplete="new-password"
                    value={confirm}
                    onChange={(e) => setConfirm(e.target.value)}
                  />
                </label>
              )}
            </fieldset>
            {notice && (
              <div className="connection-note ok" role="status">
                <CheckCircle2 size={15} />
                <span className="grow">{notice}</span>
              </div>
            )}
            {error && (
              <div className="error" role="alert">
                {error}
              </div>
            )}
            <div className="cloud-submit">
              {tab === 'reset' && (
                <button
                  type="button"
                  className="secondary"
                  disabled={!!pending}
                  onClick={() => {
                    setTab('signin')
                    setError('')
                  }}
                >
                  {tr('Back', 'Quay lại')}
                </button>
              )}
              <button className="primary" disabled={!!pending}>
                {pending === 'email' && <RefreshCw className="spin" size={15} />}
                {tab === 'reset'
                  ? tr('Send link', 'Gửi liên kết')
                  : tab === 'signup'
                    ? tr('Create account', 'Tạo tài khoản')
                    : tr('Sign in', 'Đăng nhập')}
              </button>
            </div>
          </form>
        )}
      </div>
    </Dialog>
  )
}

export function CloudSettingsCard() {
  const { cloud, data, syncing, syncError, setCloud, syncCloud, popup, toast } = useApp()
  const [nameDraft, setNameDraft] = useState(cloud?.displayName || '')
  const previous = useRef({ name: cloud?.displayName || '', scope: cloud?.scope })
  const [busy, setBusy] = useState('')
  const [copy, setCopy] = useState({ tasks: false, settings: false })
  const [confirming, setConfirming] = useState(false)
  const enabled = !!(cloud?.syncTasks || cloud?.syncSettings)

  useEffect(() => {
    const before = previous.current
    const after = { name: cloud?.displayName || '', scope: cloud?.scope }
    setNameDraft((value: string) =>
      before.scope !== after.scope || value === before.name ? after.name : value,
    )
    previous.current = after
  }, [cloud?.displayName, cloud?.scope])

  if (!data.cloudConfigured) {
    return (
      <section id="settings-account" className="settings-card cloud-card">
        <div className="cloud-signed-out">
          <span className="cloud-hero-icon">
            <Logo provider="supabase" size={21} />
          </span>
          <div className="stack grow">
            <strong>{tr('Local storage', 'Lưu trên máy')}</strong>
            <small>
              {tr(
                'Tasks and preferences stay on this device. To enable sync, set CODEY_SUPABASE_URL and CODEY_SUPABASE_KEY in the file below, then restart Codey.',
                'Việc và tùy chọn được lưu trên máy. Để bật đồng bộ, đặt CODEY_SUPABASE_URL và CODEY_SUPABASE_KEY trong tệp dưới đây rồi khởi động lại Codey.',
              )}
            </small>
            <code style={{ overflowWrap: 'anywhere' }}>{data.home.replace(/[\\/]$/, '')}/.env</code>
          </div>
        </div>
      </section>
    )
  }

  if (!cloud) {
    return (
      <section id="settings-account" className="settings-card cloud-card">
        <div className="cloud-signed-out">
          <span className="cloud-hero-icon">
            <Logo provider="supabase" size={21} />
          </span>
          <div className="stack grow">
            <strong>{tr('Codey account', 'Tài khoản Codey')}</strong>
            <small>
              {tr('Sync tasks and preferences across devices', 'Đồng bộ việc và tùy chọn giữa các máy')}
            </small>
          </div>
          <div className="actions">
            {(['google', 'github'] as const).map((provider) => (
              <button
                type="button"
                key={provider}
                className="secondary cloud-social"
                title={
                  tr('Sign in with ', 'Đăng nhập bằng ') + (provider === 'google' ? 'Google' : 'GitHub')
                }
                onClick={() => popup('cloud', undefined, provider)}
              >
                <Logo provider={provider} size={17} />
              </button>
            ))}
            <button
              type="button"
              className="primary"
              onClick={() => popup('cloud', undefined, 'signin')}
            >
              <LogIn size={15} /> {tr('Sign in', 'Đăng nhập')}
            </button>
          </div>
        </div>
      </section>
    )
  }

  const request = { scope: cloud.scope, revision: cloud.revision }
  async function change(
    op: 'cloud_prefs' | 'cloud_logout' | 'cloud_import',
    patch: Record<string, unknown> = {},
  ) {
    if (busy) return
    setBusy(op)
    try {
      if (op === 'cloud_logout') {
        await rpc(op, request)
        await setCloud(null)
        toast(tr('Switched back to local data', 'Đã chuyển về dữ liệu trên máy'))
        return
      }
      const imported = op === 'cloud_import' ? await rpc(op, { ...request, ...patch }) : null
      const updated = imported?.cloud ?? (await rpc('cloud_prefs', { ...request, ...patch }))
      await setCloud(updated)
      if (imported) {
        setConfirming(false)
        setCopy({ tasks: false, settings: false })
        toast(
          copy.tasks
            ? tr(`Copied ${imported.imported} tasks`, 'Đã sao chép ' + imported.imported + ' việc')
            : tr('Preferences copied', 'Đã sao chép tùy chọn'),
        )
      }
      if (updated.syncTasks || updated.syncSettings) void syncCloud(true)
    } catch (e) {
      toast(message(e))
    } finally {
      setBusy('')
    }
  }

  return (
    <section id="settings-account" className="settings-card cloud-card">
      <div className="cloud-user-row">
        <CloudAvatar cloud={cloud} fallback={data.settings.name} size={44} />
        <div className="stack grow">
          <strong className="cloud-mail">
            {(cloud.provider === 'google' || cloud.provider === 'github') && (
              <Logo provider={cloud.provider} size={15} />
            )}
            <span className="ellipsis">{cloud.email || cloud.displayName}</span>
          </strong>
          <small
            className={'cloud-sync-meta' + (!enabled ? ' offline' : syncError ? ' warn' : '')}
            aria-live="polite"
          >
            <i className={syncing ? 'syncing' : syncError ? 'warn' : ''} />
            {!enabled
              ? tr('Sync off', 'Đồng bộ tắt')
              : syncing
                ? tr('Syncing…', 'Đang đồng bộ…')
                : syncError
                  ? tr('Sync error', 'Lỗi đồng bộ')
                  : formatSyncTime(cloud.lastSync)}
          </small>
        </div>
        <div className="actions">
          <button
            type="button"
            className="secondary"
            disabled={!enabled || syncing || !!busy}
            onClick={() => void syncCloud(false)}
          >
            <RefreshCw size={15} className={syncing ? 'spin' : ''} />
            {syncError && enabled ? tr('Retry', 'Thử lại') : tr('Sync', 'Đồng bộ')}
          </button>
          <button
            type="button"
            className="icon"
            title={tr('Sign out of Codey account', 'Đăng xuất tài khoản Codey')}
            disabled={!!busy}
            onClick={() => void change('cloud_logout')}
          >
            {busy === 'cloud_logout' ? <RefreshCw className="spin" size={16} /> : <LogOut size={16} />}
          </button>
        </div>
      </div>

      {syncError && enabled && (
        <div className="connection-note notice" role="status">
          <CircleAlert size={15} />
          <span className="grow">{syncError}</span>
        </div>
      )}

      <div className="setting-row">
        <strong>{tr('Display name', 'Tên hiển thị')}</strong>
        <form
          className="cloud-name-form"
          onSubmit={(e) => {
            e.preventDefault()
            void change('cloud_prefs', { displayName: nameDraft })
          }}
        >
          <input
            maxLength={64}
            value={nameDraft}
            aria-label={tr('Display name', 'Tên hiển thị')}
            onChange={(e) => setNameDraft(e.target.value)}
          />
          <button
            className="secondary"
            title={tr('Save name', 'Lưu tên')}
            disabled={!!busy || nameDraft.trim() === (cloud.displayName || '')}
          >
            <Check size={14} /> {tr('Save', 'Lưu')}
          </button>
        </form>
      </div>
      <div className="setting-row">
        <div className="stack grow">
          <strong>{tr('Sync personalization', 'Đồng bộ cá nhân hóa')}</strong>
        </div>
        <Switch
          title={tr('Sync personalization', 'Đồng bộ cá nhân hóa')}
          on={cloud.syncSettings === true}
          toggle={() => void change('cloud_prefs', { syncSettings: !cloud.syncSettings })}
        />
      </div>
      <div className="setting-row">
        <div className="stack grow">
          <strong>{tr('Sync tasks', 'Đồng bộ việc cần làm')}</strong>
        </div>
        <Switch
          title={tr('Sync tasks', 'Đồng bộ việc cần làm')}
          on={cloud.syncTasks === true}
          toggle={() => void change('cloud_prefs', { syncTasks: !cloud.syncTasks })}
        />
      </div>
      <button
        type="button"
        className="link cloud-copy"
        aria-expanded={confirming}
        onClick={() => setConfirming(!confirming)}
      >
        <Import size={15} /> {tr('Copy from this device', 'Sao chép từ máy')}
        <ChevronDown size={15} />
      </button>
      {confirming && (
        <div className="cloud-confirm">
          <div className="setting-row">
            <strong>{tr('Tasks and notes', 'Việc và ghi chú')}</strong>
            <Switch
              title={tr('Copy tasks and notes', 'Sao chép việc và ghi chú')}
              on={copy.tasks}
              toggle={() => setCopy({ ...copy, tasks: !copy.tasks })}
            />
          </div>
          <div className="setting-row">
            <strong>{tr('Personalization and AI instructions', 'Cá nhân hóa và chỉ dẫn AI')}</strong>
            <Switch
              title={tr('Copy personalization', 'Sao chép cá nhân hóa')}
              on={copy.settings}
              toggle={() => setCopy({ ...copy, settings: !copy.settings })}
            />
          </div>
          <small>
            {tr(
              `Selected data will be copied to ${cloud.email || cloud.displayName}${(copy.tasks && cloud.syncTasks) || (copy.settings && cloud.syncSettings) ? ' and synced to Supabase' : ''}.`,
              `Dữ liệu đã chọn sẽ được sao chép vào ${cloud.email || cloud.displayName}${(copy.tasks && cloud.syncTasks) || (copy.settings && cloud.syncSettings) ? ' và đồng bộ lên Supabase' : ''}.`,
            )}
          </small>
          <div className="end">
            <button type="button" className="secondary" onClick={() => setConfirming(false)}>
              {tr('Cancel', 'Hủy')}
            </button>
            <button
              type="button"
              className="primary"
              disabled={!!busy || syncing || (!copy.tasks && !copy.settings)}
              onClick={() => void change('cloud_import', copy)}
            >
              {busy === 'cloud_import' && <RefreshCw className="spin" size={15} />}
              {tr('Copy', 'Sao chép')}
            </button>
          </div>
        </div>
      )}
    </section>
  )
}
