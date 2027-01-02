import { useState } from 'react'
import { Check } from 'lucide-react'
import { rpc, type Row } from './api'
import { tr } from './i18n'

export type ModelInfo = {
  id: string
  efforts?: string[]
  defaultEffort?: string
  isDefault?: boolean
  manualEffort?: boolean
  mandatory?: boolean
}

export async function loadCatalog(item: Row): Promise<ModelInfo[]> {
  const rows = await rpc('models', { item, detailed: true })
  return rows.map((row: ModelInfo & { effortsKnown: boolean }) => ({
    ...row,
    // An explicitly empty list disables effort. Missing metadata can still
    // coexist with an existing user override on a manually configured endpoint.
    efforts: row.effortsKnown ? row.efforts : undefined,
  }))
}

export function modelInfo(list: ModelInfo[] | undefined, provider: string, model: string) {
  return provider === 'codex' && model === 'auto'
    ? list?.find((m) => m.isDefault)
    : list?.find((m) => m.id === model)
}

export function effortLabel(value: string) {
  if (!value) return tr('Auto', 'Tự động')
  const k = value.toLowerCase()
  switch (k) {
    case 'none':
      return tr('Off', 'Tắt')
    case 'minimal':
      return tr('Minimal', 'Tối thiểu')
    case 'low':
      return tr('Low', 'Thấp')
    case 'medium':
      return tr('Medium', 'Vừa')
    case 'high':
      return tr('High', 'Cao')
    case 'xhigh':
      return tr('Extra high', 'Rất cao')
    case 'max':
      return tr('Max', 'Tối đa')
    default:
      return value
  }
}

export function effortMap(item?: Row): Record<string, string> {
  if (item?.effortByModel) return { ...item.effortByModel }
  return item?.effort && item?.model ? { [item.model]: item.effort } : {}
}

export function selectedEffort(map: Record<string, string>, model: string, info?: ModelInfo) {
  const value = Object.hasOwn(map, model) ? map[model] : ''
  if (!value || (info?.mandatory && value.toLowerCase() === 'none')) return ''
  return !info?.efforts || info.efforts.includes(value) ? value : ''
}

type Props = {
  provider: string
  info?: ModelInfo
  value: string
  onChange: (value: string) => void
  model?: string
  disabled?: boolean
}

export function EffortControl({ provider, info, value, onChange, model, disabled }: Props) {
  const [draft, setDraft] = useState(value)
  const levels = info?.efforts
  const auto =
    tr('Auto', 'Tự động') + (info?.defaultEffort ? ' · ' + effortLabel(info.defaultEffort) : '')
  if (levels) {
    if (!levels.length) return null
    if (!model) {
      return (
        <label>
          {tr('Reasoning effort', 'Mức suy luận')}
          <select
            aria-label={tr('Reasoning effort', 'Mức suy luận')}
            value={value}
            onChange={(e) => onChange(e.target.value)}
          >
            <option value="">{auto}</option>
            {levels.map((level) => (
              <option key={level} value={level}>
                {effortLabel(level)}
              </option>
            ))}
          </select>
        </label>
      )
    }
    return (
      <div className="effort-strip" role="group" aria-label={tr('Reasoning effort', 'Mức suy luận')}>
        <small>
          {tr('Reasoning effort', 'Mức suy luận')}{' '}
          <span className="ellipsis" title={info?.id}>
            {info?.id || model}
          </span>
        </small>
        <div className="effort-pills">
          {['', ...levels].map((level) => (
            <button
              key={level}
              type="button"
              title={level || auto}
              data-effort={level}
              aria-pressed={value === level}
              disabled={disabled}
              onClick={() => onChange(level)}
            >
              {level ? effortLabel(level) : auto}
            </button>
          ))}
        </div>
      </div>
    )
  }

  // API /models often includes only IDs. Never probe with a paid generation.
  if (!value && !info?.manualEffort && provider !== 'openai' && provider !== 'codex') return null
  const manual = model ? draft : value
  const valid =
    !manual ||
    (/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/.test(manual) &&
      !(provider === 'openrouter' && manual.toLowerCase() === 'persistent') &&
      !(info?.mandatory && manual.toLowerCase() === 'none'))
  const submit = () => {
    if (model && valid && !disabled && manual !== value) onChange(manual)
  }
  const input = (
    <input
      type="text"
      aria-label={tr('Custom reasoning effort', 'Mức suy luận tùy chỉnh')}
      spellCheck={false}
      autoComplete="off"
      value={manual}
      disabled={disabled}
      placeholder={auto}
      maxLength={48}
      aria-invalid={!valid}
      title={tr('Leave blank to use model default', 'Để trống để dùng mặc định của model')}
      onChange={(e) => (model ? setDraft(e.target.value) : onChange(e.target.value))}
      onKeyDown={(e) => {
        if (model && e.key === 'Enter') {
          e.preventDefault()
          submit()
        }
      }}
    />
  )
  if (!model)
    return (
      <label>
        {tr('Custom reasoning effort', 'Mức suy luận tùy chỉnh')}
        {input}
      </label>
    )
  return (
    <div className="effort-strip">
      <small>
        {tr('Custom reasoning effort', 'Mức suy luận tùy chỉnh')}{' '}
        <span className="ellipsis">{model}</span>
      </small>
      <div className="manual-effort">
        {input}
        <button
          type="button"
          className="mini-action"
          title={tr('Save reasoning effort', 'Lưu mức suy luận')}
          onClick={submit}
          disabled={disabled || !valid || manual === value}
        >
          <Check size={15} />
        </button>
      </div>
    </div>
  )
}
