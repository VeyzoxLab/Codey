import { useEffect, useRef, useState } from 'react'
import {
  ArrowLeft,
  ArrowRight,
  Camera,
  Globe,
  RefreshCw,
  Send,
  Power,
  Monitor,
  Smartphone,
  Code2,
  Scan,
  Hand,
  Play,
  ArrowUpRight,
} from 'lucide-react'
import { useApp } from './state'
import { message, rpc, type EventData } from './api'
import { tr } from './i18n'

export function BrowserPanel() {
  const { browserThread: thread, cloud, toast, job, insertDraft, panel } = useApp()
  const [address, setAddress] = useState('')
  const [page, setPage] = useState<EventData>()
  const [manual, setManual] = useState(false)
  const [dom, setDom] = useState<EventData>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [typeDraft, setTypeDraft] = useState('')
  const [size, setSize] = useState('desktop')
  const input = useRef<HTMLInputElement>(null)
  const stage = useRef<HTMLDivElement>(null)
  const queue = useRef(Promise.resolve())
  const lastMove = useRef(0)
  const active = useRef(0)
  const editing = useRef(false)
  const api = (action: string, params: EventData = {}) =>
    rpc('browser_action', { thread, action, scope: cloud?.scope || '', ...params })
  const live = page?.engine === 'cdp'
  const fallback = page?.engine === 'html_fallback'
  const visible = dom || page
  useEffect(() => {
    let stop = false,
      timer = 0
    async function frame() {
      let delay = 850
      try {
        if (document.hidden) return
        const next = await api('frame')
        if (stop) return
        setManual(!!next.manual)
        if (next.closed) {
          if (!editing.current) setAddress('')
          setPage(undefined)
          setDom(undefined)
          return
        }
        if (!editing.current) setAddress(next.url)
        setSize((previous) =>
          previous === 'fit'
            ? 'fit'
            : next.innerWidth === 390 && next.innerHeight === 844
              ? 'phone'
              : next.innerWidth === 1280 && next.innerHeight === 800
                ? 'desktop'
                : 'custom',
        )
        setPage(next)
        if (next.engine === 'cdp') delay = performance.now() < active.current ? 85 : 380
      } catch (e) {
        if (!stop) setError(message(e))
      } finally {
        if (!stop) timer = window.setTimeout(frame, delay)
      }
    }
    void frame()
    return () => {
      stop = true
      clearTimeout(timer)
    }
  }, [thread])

  function send(payload: EventData) {
    active.current = performance.now() + 1500
    queue.current = queue.current
      .then(async () => {
        await api('input', payload)
      })
      .catch((e) => setError(message(e)))
  }
  function point(e: { clientX: number; clientY: number }) {
    const rect = stage.current!.querySelector('img')!.getBoundingClientRect()
    return {
      x: Math.round(((e.clientX - rect.left) * page!.innerWidth) / rect.width),
      y: Math.round(((e.clientY - rect.top) * page!.innerHeight) / rect.height),
    }
  }
  useEffect(() => {
    const node = stage.current
    if (!node || !live || dom) return
    let delta = 0,
      raf = 0
    function scroll(e: WheelEvent) {
      e.preventDefault()
      delta += e.deltaY * (e.deltaMode === 1 ? 18 : 1)
      if (!raf)
        raf = requestAnimationFrame(() => {
          raf = 0
          if (stage.current?.querySelector('img')) send({ kind: 'wheel', ...point(e), delta })
          delta = 0
        })
    }
    node.addEventListener('wheel', scroll, { passive: false })
    return () => {
      node.removeEventListener('wheel', scroll)
      cancelAnimationFrame(raf)
    }
  }, [live, dom, page?.innerWidth, page?.innerHeight])
  async function act(action: string, params: EventData = {}) {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      await queue.current
      const data = await api(action, params)
      active.current = performance.now() + 1800
      if (action === 'control') {
        setManual(data.manual)
        return
      }
      if (action === 'screenshot') {
        if (data.artifact_id) toast(tr('Screenshot saved', 'Đã lưu ảnh trang'))
        return
      }
      if (action === 'close') {
        setAddress('')
        setPage(undefined)
        setDom(undefined)
        setManual(false)
        setSize('desktop')
        return
      }
      if (action === 'elements') {
        setDom(data)
        return
      }
      if (data.url) {
        setAddress(data.url)
        editing.current = false
      }
      if (action === 'open' && data.engine === 'html_fallback') setPage(data)
      if (dom && action !== 'open') setDom(await api('elements'))
      else setDom(undefined)
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  function open(raw: string) {
    const text = raw.trim()
    if (!text) return
    const url = /^https?:\/\//i.test(text)
      ? text
      : /^(localhost|127\.0\.0\.1)(:|\/|$)/i.test(text)
        ? 'http://' + text
        : 'https://' + text
    editing.current = false
    input.current?.blur()
    void act('open', { url })
  }
  function resize(next: string) {
    setSize(next)
    if (next === 'fit') return
    const [width, height] = next === 'phone' ? [390, 844] : [1280, 800]
    send({ kind: 'size', width, height })
  }
  useEffect(() => {
    const box = stage.current
    if (!box || size !== 'fit' || !live || dom) return
    let timer = 0
    const observer = new ResizeObserver(([entry]) => {
      clearTimeout(timer)
      const width = Math.round(entry.contentRect.width)
      const height = Math.round(entry.contentRect.height)
      timer = window.setTimeout(() => {
        if (width > 0 && height > 0) send({ kind: 'size', width, height })
      }, 160)
    })
    observer.observe(box)
    return () => {
      observer.disconnect()
      clearTimeout(timer)
    }
  }, [size, live, dom])
  function button(label: string, icon: React.ReactNode, fn: () => void, disabled = false, on = false) {
    return (
      <button
        type="button"
        className={'icon ' + (on ? 'selected' : '')}
        title={label}
        aria-label={label}
        disabled={disabled || busy}
        onClick={fn}
      >
        {icon}
      </button>
    )
  }
  return (
    <div className="browser-panel">
      <form
        className="browser-bar"
        onSubmit={(e) => {
          e.preventDefault()
          open(address)
        }}
      >
        {button(tr('Back', 'Quay lại'), <ArrowLeft />, () => void act('back'), !page)}
        {button(tr('Forward', 'Tiến tới'), <ArrowRight />, () => send({ kind: 'forward' }), !live)}
        {button(
          tr('Reload', 'Tải lại'),
          <RefreshCw className={busy ? 'spin' : ''} />,
          () => void act('reload'),
          !page,
        )}
        <div className="web-address">
          <input
            ref={input}
            type="text"
            autoComplete="off"
            spellCheck={false}
            aria-label={tr('Browser URL', 'URL trình duyệt')}
            value={address}
            placeholder={tr('Enter URL', 'Nhập địa chỉ web')}
            onFocus={(e) => {
              editing.current = true
              e.target.select()
            }}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                setAddress(page?.url || '')
                e.currentTarget.blur()
              }
            }}
            onBlur={() => {
              editing.current = false
            }}
            onChange={(e) => setAddress(e.target.value)}
          />
          <button type="submit" disabled={busy || !address.trim()} title={tr('Open', 'Mở')}>
            <ArrowRight />
          </button>
        </div>
      </form>
      {error && (
        <button className="error" onClick={() => setError('')}>
          {error} ×
        </button>
      )}
      {!page ? (
        <div className="web-start">
          <Globe size={34} />
          <strong>
            {busy ? tr('Opening…', 'Đang mở…') : tr('Browse with Codey', 'Duyệt web cùng Codey')}
          </strong>
          <button
            className="secondary"
            onClick={() => {
              insertDraft('/skill browser ')
              if (innerWidth <= 1100) panel()
            }}
          >
            {tr('Ask Codey to browse', 'Nhờ Codey duyệt web')} <ArrowUpRight size={14} />
          </button>
        </div>
      ) : (
        <>
          <div className="web-status">
            <span className={'web-lamp ' + (manual ? 'manual' : '')} />
            <span className="ellipsis grow" title={page.url}>
              {manual
                ? tr('You have control', 'Bạn đang điều khiển')
                : job?.stage?.startsWith('browser_')
                  ? 'Codey · ' + job.stage.slice(8)
                  : page.title || page.url}
            </span>
            <button
              className="secondary"
              disabled={busy}
              onClick={() => void act('control', { manual: !manual })}
            >
              {manual ? <Play /> : <Hand />}
              {manual ? tr('Hand back', 'Trả quyền') : tr('Take control', 'Tiếp quản')}
            </button>
          </div>
          {live && !dom ? (
            <div className="live-stage" ref={stage}>
              <img
                draggable={false}
                tabIndex={0}
                alt={page.title || page.url}
                src={page.screenshotDataUrl}
                style={{ aspectRatio: page.innerWidth + '/' + page.innerHeight }}
                onPointerDown={(e) => {
                  if (e.button !== 0) return
                  e.preventDefault()
                  e.currentTarget.focus()
                  e.currentTarget.setPointerCapture(e.pointerId)
                  send({ kind: 'down', ...point(e) })
                }}
                onPointerMove={(e) => {
                  if (performance.now() - lastMove.current < 65) return
                  lastMove.current = performance.now()
                  send({ kind: 'move', ...point(e), drag: e.buttons === 1 })
                }}
                onPointerUp={(e) => {
                  if (e.button === 0) send({ kind: 'up', ...point(e) })
                }}
                onLostPointerCapture={(e) => {
                  if (e.buttons === 1) send({ kind: 'up', ...point(e) })
                }}
                onPointerCancel={(e) => send({ kind: 'up', ...point(e) })}
                onPaste={(e) => {
                  e.preventDefault()
                  send({ kind: 'text', text: e.clipboardData.getData('text/plain') })
                }}
                onKeyDown={(e) => {
                  e.stopPropagation()
                  if (e.ctrlKey || e.metaKey) {
                    if (e.key.toLowerCase() === 'a') {
                      e.preventDefault()
                      send({ kind: 'key', key: 'a' })
                    }
                    return
                  }
                  if (e.key === 'Tab' && !e.shiftKey) {
                    e.preventDefault()
                    send({ kind: 'key', key: 'Tab' })
                    return
                  }
                  if (e.altKey || e.nativeEvent.isComposing) return
                  if ([...e.key].length === 1) {
                    e.preventDefault()
                    send({ kind: 'text', text: e.key })
                  } else if (
                    /^(Enter|Backspace|Delete|Escape|ArrowLeft|ArrowRight|ArrowUp|ArrowDown|Home|End|PageUp|PageDown)$/.test(
                      e.key,
                    )
                  ) {
                    e.preventDefault()
                    send({ kind: 'key', key: e.key, shift: e.shiftKey })
                  }
                }}
              />
            </div>
          ) : (
            <div className="browser-dom">
              {fallback ? (
                <strong>{tr('Text view', 'Chế độ văn bản')}</strong>
              ) : (
                <input
                  placeholder={tr('Text for selected input', 'Nội dung để nhập')}
                  value={typeDraft}
                  onChange={(e) => setTypeDraft(e.target.value)}
                />
              )}
              {visible?.elements?.map((el: EventData) => (
                <button
                  key={el.ref}
                  className="browser-el"
                  disabled={busy}
                  onClick={() => {
                    if (fallback) open(el.href)
                    else if (['input', 'textarea'].includes(el.tag))
                      void act('type', { target: el.ref, text: typeDraft, clear: true })
                    else void act('click', { target: el.ref })
                  }}
                >
                  <code>{el.ref}</code>
                  <span className="ellipsis">{el.text || el.href || el.tag}</span>
                </button>
              ))}
              <pre className="browser-text">{visible?.text}</pre>
            </div>
          )}
          <div className="web-actions">
            {live && (
              <>
                {button(
                  tr('Desktop', 'Máy tính'),
                  <Monitor />,
                  () => resize('desktop'),
                  !!dom,
                  size === 'desktop',
                )}
                {button(
                  tr('Phone', 'Điện thoại'),
                  <Smartphone />,
                  () => resize('phone'),
                  !!dom,
                  size === 'phone',
                )}
                {button(
                  tr('Fit to panel', 'Vừa khung'),
                  <Scan />,
                  () => resize('fit'),
                  !!dom,
                  size === 'fit',
                )}
                {button(
                  tr('Elements', 'Phần tử'),
                  <Code2 />,
                  () => (dom ? setDom(undefined) : void act('elements')),
                  false,
                  !!dom,
                )}
                {button(
                  tr('Save screenshot', 'Lưu ảnh trang'),
                  <Camera />,
                  () => void act('screenshot'),
                )}
              </>
            )}
            <span className="grow" />
            {button(tr('Add page to chat', 'Thêm trang vào chat'), <Send />, () => {
              insertDraft('/skill browser ' + tr('Review', 'Kiểm tra') + ' ' + page.url + '\n')
              if (innerWidth <= 1100) panel()
            })}
            {button(
              tr('Close browser session', 'Đóng phiên trình duyệt'),
              <Power />,
              () => void act('close'),
            )}
          </div>
        </>
      )}
    </div>
  )
}
