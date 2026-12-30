import { isValidElement, memo, useEffect, useRef, useState, type ReactNode } from 'react'
import Markdown from 'react-markdown'
import gfm from 'remark-gfm'
import { ArrowUpRight, Check, Copy } from 'lucide-react'
import { tr } from './i18n'

function CodeBlock({ children, copy }: { children: ReactNode; copy: (v: string) => void }) {
  const [copied, setCopied] = useState(false)
  const timer = useRef(0)
  useEffect(() => () => window.clearTimeout(timer.current), [])

  let lang = 'code'
  let raw = ''
  if (isValidElement<{ className?: string; children?: ReactNode }>(children)) {
    const match = /language-([\w#+.-]+)/.exec(children.props.className || '')
    if (match) lang = match[1]
    if (typeof children.props.children === 'string') raw = children.props.children
  }

  return (
    <div className="code-block">
      <div className="code-block-head">
        <span>{lang}</span>
        <button
          type="button"
          className="code-copy-btn"
          title={tr('Copy code', 'Sao chép mã')}
          onClick={(e) => {
            const text =
              raw || e.currentTarget.closest('.code-block')?.querySelector('pre')?.textContent || ''
            copy(text.replace(/\n$/, ''))
            setCopied(true)
            window.clearTimeout(timer.current)
            timer.current = window.setTimeout(() => setCopied(false), 1800)
          }}
        >
          {copied ? <Check size={13} /> : <Copy size={13} />}
          {copied ? tr('Copied', 'Đã chép') : tr('Copy', 'Sao chép')}
        </button>
      </div>
      <pre>{children}</pre>
    </div>
  )
}

export default memo(function Answer({ content, copy }: { content: string; copy: (v: string) => void }) {
  return (
    <Markdown
      remarkPlugins={[gfm]}
      components={{
        img: ({ alt }) => <span>{alt}</span>,
        a: ({ href, children }) => (
          <button
            type="button"
            title={tr('Copy link · ', 'Sao chép liên kết · ') + (href || '')}
            className="link"
            onClick={() => copy(href || '')}
          >
            {children}
            <ArrowUpRight size={13} />
          </button>
        ),
        pre: ({ children }) => <CodeBlock copy={copy}>{children}</CodeBlock>,
      }}
    >
      {content}
    </Markdown>
  )
})
