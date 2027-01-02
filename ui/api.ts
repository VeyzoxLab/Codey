import { tr } from './i18n'
export type Row = { id: string; [key: string]: any }
export type Data = {
  drafts?: import('./runs').Draft[]
  projects: Row[]
  projectTasks: Row[]
  tasks: Row[]
  accounts: Row[]
  threads: Row[]
  apps: Row[]
  settings: Row
  cloud?: Row | null
  cloudConfigured: boolean
  home: string
}
export type Kind = 'projects' | 'projectTasks' | 'tasks' | 'threads' | 'accounts' | 'settings' | 'apps'
export type Page = 'chat' | 'tasks' | 'accounts' | 'tools' | 'apps' | 'monitor' | 'settings' | 'guide'
export type Mode = 'agent' | 'chat' | 'plan' | 'code'
export type EventData = Record<string, any>
export const uid = () => crypto.randomUUID()
const headers = {
  'Content-Type': 'application/json',
  'x-codey': document.querySelector<HTMLMetaElement>('meta[name=codey]')!.content,
}
async function request(params: EventData, signal?: AbortSignal) {
  const res = await fetch('/api', { method: 'POST', headers, body: JSON.stringify(params), signal })
  if (!res.ok)
    throw new Error(
      (await res.json().catch(() => null))?.error ||
        tr(
          'Could not connect to Codey. Please reload the window.',
          'Không thể kết nối với Codey. Hãy tải lại cửa sổ.',
        ),
    )
  return res
}
export type UsageRange = 'day' | 'week' | 'month' | 'all'
type Counts = { calls: number; inputTokens: number; outputTokens: number; estCostUsd: number }
export type UsageStats = {
  totals: Counts & {
    estimatedCalls: number
    okCalls: number
    cachedTokens: number
    reasoningTokens: number
    totalTokens: number
    latencyMs: number
    tokensSaved: number
    toolCalls: number
    toolOk: number
    toolBytesIn: number
    toolBytesOut: number
    toolDurationMs: number
  }
  byModel: Array<
    Counts & {
      provider: string
      model: string
      cachedTokens: number
      reasoningTokens: number
      latencyMs: number
    }
  >
  byTool: Array<{ tool: string; calls: number; ok: number; durationMs: number; bytesOut: number }>
  byThread: Array<Counts & { threadId: string; lastTs: number }>
  daily: Array<{ day: string; tokens: number; estCostUsd: number; tokensSaved: number; calls: number }>
  rpmRecent: number
  recentTools: Array<{
    id: string
    ts: number
    threadId: string
    subagentId: string
    tool: string
    argsPreview: string
    durationMs: number
    ok: boolean
    bytesIn: number
    bytesOut: number
    approval: string
    artifactId: string
    error: string
  }>
}
export type Conversation = Row & {
  title: string
  messages: Array<{ role: string; content: string; pending?: boolean; error?: string }>
  unloaded?: boolean
}
type ItemKind = Kind | 'drafts'
type RpcContract = {
  load: [params: { summary?: boolean } | undefined, result: Data]
  thread_get: [params: { id: string }, result: Conversation]
  thread_search: [params: { query: string }, result: string[]]
  usage_stats: [params: { range: UsageRange }, result: UsageStats]
  save: [params: { kind: ItemKind; item: Row; scope?: string }, result: Row]
  delete: [params: { kind: ItemKind; id: string; scope?: string }, result: unknown]
  approve: [params: { id: string; allow: boolean }, result: unknown]

  refresh_app: [ById, Row]
  allow_rule: [{ tool: string; match: string }, Row]
  input_response: [ById & ({ value: EventData } | { cancel: true }), unknown]
  browser_action: [{ thread: string; action: string; scope: string } & EventData, EventData]
  cancel_subagent: [ById, unknown]
  subagent_list: [{ thread: string }, Row[]]
  subagent_transcript: [ById, Row]
  subagent_rollback: [
    ById & Workspace,
    { rolledBack: string[]; errors: { id: string; error: string }[] },
  ]
  changes: [Workspace, Change[]]
  change: [Workspace & ById, ChangeDetail]
  undo: [Workspace & ById, ChangeDetail]
  cloud_import: [
    CloudRequest & { tasks?: boolean; settings?: boolean },
    { cloud: Row; imported: number },
  ]
  cloud_logout: [CloudRequest, boolean]
  cloud_prefs: [CloudRequest & { syncTasks?: boolean; syncSettings?: boolean }, Row]
  cloud_login: [Login, Row]
  cloud_signup: [
    Login & { displayName: string },
    { needsConfirmation: true; email: string } | { needsConfirmation: false; session: Row },
  ]
  cloud_recover: [{ email: string }, unknown]
  cloud_sync: [CloudRequest, { cloud: Row; settings: Row; tasks: Row[]; pulled: number; pushed: number }]
  codex_info: [undefined, { available: boolean; version: string; source: string; error?: string }]
  connect: [{ item: EventData }, Row]
  issues: [ById, Row[]]
  folder: [undefined, string | null]
  graph_overview: [Workspace & { export: boolean }, EventData]
  graph_rebuild: [Workspace & { export: boolean }, EventData]
  graph_query: [Workspace & { query: string; mode: string }, EventData]
  job_read: [ById & { tail_lines: number }, Row]
  job_stop: [ById, unknown]
  jobs_list: [undefined, Row[]]
  login_status: [ById, boolean]
  logout: [ById, unknown]
  memory_delete: [ById, unknown]
  memory_list: [Workspace, Row[]]
  memory_save: [
    Workspace & { item: { key: string; content: string; scope: string; category: string } },
    Row,
  ]
  models: [{ item: Row; detailed: true }, (import('./effort').ModelInfo & { effortsKnown: boolean })[]]
  open_link: [{ url: string }, unknown]
  rules_read: [Workspace, { global: string; workspace: string }]
  rules_save: [Workspace & { scope: string; name: string; content: string }, unknown]
  schedule_delete: [ById, unknown]
  schedule_run_now: [ById, Row]
  schedule_save: [
    {
      root: string
      item:
        ById | { name: string; kind: string; target: string; interval_minutes: number; enabled: boolean }
    },
    Row,
  ]
  schedules_list: [undefined, Row[]]
  scratchpad_read: [Workspace & { scope: string }, { content: string }]
  scratchpad_write: [Workspace & { scope: string; mode: string; content: string }, unknown]
  skills: [Workspace, EventData[]]
  usage_clear: [undefined, unknown]
  vault_list: [{ thread: string; projectId: string }, { entries: Row[] }]
  vault_save: [
    {
      thread: string
      projectId: string
      item: { name: string; scope: string; value: string; note: string }
    },
    Row,
  ]
  vault_delete: [{ thread: string; projectId: string; id: string }, boolean]
  workspace: [Workspace & { tool: string; args: EventData }, EventData]
}
type CloudRequest = { scope: string; revision: string }
type ById = { id: string }
type Workspace = { root: string; thread: string }
type Login = { email: string; password: string }
type Change = Row & {
  path: string
  thread: string
  created: boolean
  updated: number
  undone: boolean
  undoneAt: number | null
  added: number
  removed: number
  deleted: boolean
  subagent: string
}
type ChangeDetail = Change & {
  before: string
  after: string
  canUndo: boolean
  reason: string | null
  diff: EventData[]
  truncated: boolean
}
export function rpc<K extends keyof RpcContract>(
  op: K,
  ...args: undefined extends RpcContract[K][0]
    ? [params?: RpcContract[K][0]]
    : [params: RpcContract[K][0]]
): Promise<RpcContract[K][1]>
export async function rpc(op: string, params: EventData = {}) {
  return (await request({ ...params, op })).json()
}
export type StreamEvent = EventData &
  (
    | { event: 'error' | 'text' | 'thinking'; text: string }
    | { event: 'task' | 'account' | 'cloud' | 'change' | 'checkpoint' | 'citation'; item: Row }
    | { event: 'task_deleted' | 'approval_end' | 'input_request' | 'input_end'; id: string }
    | { event: 'approval'; id: string; name: string; args: EventData }
    | { event: 'auth'; stage: 'browser' | 'device'; url?: string; code?: string }
    | { event: 'network_retry'; attempt: number }
    | { event: 'round'; round: number }
    | { event: 'start' | 'subagent_start'; name: string }
    | { event: 'subagent_step'; stage: string }
    | {
        event:
          | 'usage'
          | 'end'
          | 'result'
          | 'tool'
          | 'subagent_created'
          | 'subagent_end'
          | 'subagent_log'
          | 'verify'
          | 'budget_extended'
          | 'budget_warning'
          | 'context_compacted'
          | 'diagnostics'
          | 'invalid_tool_call'
          | 'orchestrator_start'
          | 'orchestrator_stage'
          | 'orchestrator_end'
      }
  )
async function ndjson(params: EventData, signal: AbortSignal, receive: (ev: StreamEvent) => void) {
  const res = await request(params, signal)
  const reader = res.body!.pipeThrough(new TextDecoderStream()).getReader()
  let rest = '',
    ended = false
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    const lines = (rest + value).split('\n')
    rest = lines.pop() || ''
    for (const line of lines) {
      if (!line.trim()) continue
      const ev: StreamEvent = JSON.parse(line)
      if (!ev || typeof ev.event !== 'string')
        throw new Error(tr('Invalid stream event', 'Sự kiện không hợp lệ'))
      if (ev.event === 'error') throw new Error(ev.text)
      if (ev.event === 'end') ended = true
      receive(ev)
    }
  }
  if (!ended) throw new Error(tr('Response stream interrupted', 'Luồng phản hồi bị ngắt'))
}
export async function stream(
  params: EventData,
  signal: AbortSignal,
  receive: (ev: StreamEvent) => void,
) {
  return ndjson({ ...params, op: 'run' }, signal, receive)
}
export async function authorize(
  params: EventData,
  signal: AbortSignal,
  receive: (ev: StreamEvent) => void,
) {
  return ndjson({ ...params, op: 'authorize' }, signal, receive)
}
export const isLocalCommand = (input: string) => {
  const value = input.trim()
  return value === '/today' || value === '/todo' || value.startsWith('/todo ')
}
export const localDay = (n = 0) => {
  const d = new Date()
  d.setDate(d.getDate() + n)
  return [
    d.getFullYear(),
    String(d.getMonth() + 1).padStart(2, '0'),
    String(d.getDate()).padStart(2, '0'),
  ].join('-')
}
export const newTask = (title = '', tag = ''): Row => ({
  id: uid(),
  title,
  tag,
  date: localDay(),
  dueTime: '',
  recurrence: '',
  archived: false,
  dependsOn: [],
  priority: 1,
  done: false,
  note: '',
})
export const tags = ['Codey', 'Personal', 'Explore']
export const defaultTags = () => [
  tr('Codey', 'Codey'),
  tr('Personal', 'Cá nhân'),
  tr('Explore', 'Khám phá'),
]
export const modes = { agent: 'Agent', chat: 'Chat', plan: 'Plan', code: 'Code Mode' }
export const modeLabel = (m: Mode) => (m === 'plan' ? tr('Plan', 'Kế hoạch') : modes[m])
export const providerName = (id: string) =>
  id === 'compatible' ? tr('OpenAI-compatible API', 'API tương thích OpenAI') : providers[id]?.[0] || id
export const providerBadge = (id: string) => {
  const b = providerMeta[id]?.badge
  if (b === 'Local') return tr('Local', 'Trên máy')
  if (b === 'Custom URL') return tr('Custom URL', 'URL riêng')
  return b
}
export const providers: Record<string, [string, string, string]> = {
  codex: ['ChatGPT', 'auto', ''],
  openrouter: ['OpenRouter', 'openai/gpt-5.4', 'https://openrouter.ai/api/v1'],
  google: [
    'Google Gemini · OAuth',
    'gemini-3.5-flash-lite',
    'https://generativelanguage.googleapis.com/v1beta',
  ],
  ollama: ['Ollama', 'qwen3:8b', 'http://127.0.0.1:11434/v1'],
  lmstudio: ['LM Studio', '', 'http://127.0.0.1:1234/v1'],
  vllm: ['vLLM', '', 'http://127.0.0.1:8000/v1'],
  openwebui: ['Open WebUI', '', 'http://127.0.0.1:3000/api'],
  commandcode: ['Command Code', 'claude-sonnet-4-6', 'https://api.commandcode.ai/provider/v1'],
  openai: ['OpenAI', 'gpt-5.4', 'https://api.openai.com/v1'],
  anthropic: ['Anthropic', 'claude-sonnet-4-6', 'https://api.anthropic.com/v1'],
  gemini: ['Google Gemini', 'gemini-3.5-flash-lite', 'https://generativelanguage.googleapis.com/v1beta'],
  opencode: ['OpenCode Zen', 'gpt-5.4', 'https://opencode.ai/zen/v1'],
  deepseek: ['DeepSeek', 'deepseek-flash', 'https://api.deepseek.com'],
  xai: ['xAI · Grok', '', 'https://api.x.ai/v1'],
  groq: ['Groq', 'llama-3.3-70b-versatile', 'https://api.groq.com/openai/v1'],
  mistral: ['Mistral AI', 'mistral-small-latest', 'https://api.mistral.ai/v1'],
  sambanova: ['SambaNova', '', 'https://api.sambanova.ai/v1'],
  nebius: ['Nebius', '', 'https://api.tokenfactory.nebius.com/v1'],
  novita: ['Novita AI', '', 'https://api.novita.ai/openai/v1'],
  hyperbolic: ['Hyperbolic', '', 'https://api.hyperbolic.xyz/v1'],
  friendli: ['FriendliAI', '', 'https://api.friendli.ai/serverless/v1'],
  chutes: ['Chutes AI', '', 'https://llm.chutes.ai/v1'],
  baseten: ['Baseten', '', 'https://inference.baseten.co/v1'],
  together: ['Together AI', '', 'https://api.together.ai/v1'],
  fireworks: ['Fireworks AI', '', 'https://api.fireworks.ai/inference/v1'],
  cerebras: ['Cerebras', '', 'https://api.cerebras.ai/v1'],
  huggingface: ['Hugging Face', '', 'https://router.huggingface.co/v1'],
  nvidia: ['NVIDIA NIM', '', 'https://integrate.api.nvidia.com/v1'],
  vercel: ['Vercel AI Gateway', 'openai/gpt-5.4', 'https://ai-gateway.vercel.sh/v1'],
  moonshot: ['Moonshot · Kimi', '', 'https://api.moonshot.ai/v1'],
  zai: ['Z.AI · GLM', '', 'https://api.z.ai/api/paas/v4'],
  perplexity: ['Perplexity', 'sonar-pro', 'https://api.perplexity.ai'],
  deepinfra: ['DeepInfra', '', 'https://api.deepinfra.com/v1/openai'],
  siliconcloud: ['SiliconFlow', '', 'https://api.siliconflow.com/v1'],
  cohere: ['Cohere', 'command-a-03-2025', 'https://api.cohere.ai/compatibility/v1'],
  minimax: ['MiniMax', '', 'https://api.minimax.io/v1'],
  qwen: ['Qwen · DashScope', 'qwen-plus', 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1'],
  stepfun: ['StepFun', '', 'https://api.stepfun.com/v1'],
  ai21: ['AI21 Labs', '', 'https://api.ai21.com/studio/v1'],
  doubao: ['Doubao · Volcengine', '', 'https://ark.cn-beijing.volces.com/api/v3'],
  compatible: ['OpenAI-compatible API', '', 'http://127.0.0.1:1234/v1'],
}
export type ProviderGroup = 'oauth' | 'local' | 'api'
export type ProviderMeta = {
  group: ProviderGroup
  oauth?: boolean
  apiKey?: boolean
  local?: boolean
  badge?: string
  keywords?: string
}
export const providerMeta: Record<string, ProviderMeta> = {
  codex: {
    group: 'oauth',
    oauth: true,
    badge: 'OAuth · ChatGPT',
    keywords: 'chatgpt openai codex oauth browser device',
  },
  openrouter: {
    group: 'oauth',
    oauth: true,
    apiKey: true,
    badge: 'OAuth / API',
    keywords: 'openrouter oauth pkce api key multi model',
  },
  google: {
    group: 'oauth',
    oauth: true,
    badge: 'OAuth Desktop',
    keywords: 'google gemini oauth desktop cloud',
  },
  ollama: {
    group: 'local',
    local: true,
    badge: 'Local',
    keywords: 'ollama local qwen llama offline',
  },
  lmstudio: {
    group: 'local',
    local: true,
    badge: 'Local',
    keywords: 'lm studio lmstudio local offline',
  },
  vllm: {
    group: 'local',
    local: true,
    badge: 'Local',
    keywords: 'vllm local server gpu openai',
  },
  openwebui: {
    group: 'local',
    local: true,
    badge: 'Local',
    keywords: 'open webui openwebui local selfhost',
  },
  commandcode: {
    group: 'api',
    apiKey: true,
    badge: 'Gateway',
    keywords: 'commandcode command code cli cmd taste claude gpt deepseek kimi glm minimax qwen',
  },
  opencode: {
    group: 'api',
    apiKey: true,
    badge: 'Gateway',
    keywords: 'opencode zen coding gateway',
  },
  sambanova: { group: 'api', apiKey: true, keywords: 'sambanova fast llama deepseek' },
  nebius: { group: 'api', apiKey: true, keywords: 'nebius token factory studio' },
  novita: { group: 'api', apiKey: true, keywords: 'novita ai' },
  hyperbolic: { group: 'api', apiKey: true, keywords: 'hyperbolic open weights' },
  friendli: { group: 'api', apiKey: true, keywords: 'friendli friendliai serverless' },
  chutes: { group: 'api', apiKey: true, keywords: 'chutes ai deepseek' },
  baseten: { group: 'api', apiKey: true, keywords: 'baseten inference' },
  stepfun: { group: 'api', apiKey: true, keywords: 'stepfun step' },
  ai21: { group: 'api', apiKey: true, keywords: 'ai21 jamba labs' },
  doubao: { group: 'api', apiKey: true, keywords: 'doubao volcengine ark bytedance' },
  openai: { group: 'api', apiKey: true, keywords: 'openai gpt o3 o4 codex' },
  anthropic: { group: 'api', apiKey: true, keywords: 'anthropic claude sonnet opus' },
  gemini: { group: 'api', apiKey: true, keywords: 'google gemini ai studio' },
  deepseek: { group: 'api', apiKey: true, keywords: 'deepseek r1 v3 v4' },
  xai: { group: 'api', apiKey: true, keywords: 'xai grok' },
  groq: { group: 'api', apiKey: true, keywords: 'groq fast llama' },
  mistral: { group: 'api', apiKey: true, keywords: 'mistral codestral' },
  together: { group: 'api', apiKey: true, keywords: 'together ai' },
  fireworks: { group: 'api', apiKey: true, keywords: 'fireworks ai' },
  cerebras: { group: 'api', apiKey: true, keywords: 'cerebras fast' },
  huggingface: { group: 'api', apiKey: true, keywords: 'hugging face hf router' },
  nvidia: { group: 'api', apiKey: true, keywords: 'nvidia nim' },
  vercel: { group: 'api', apiKey: true, keywords: 'vercel ai gateway' },
  moonshot: { group: 'api', apiKey: true, keywords: 'moonshot kimi' },
  zai: { group: 'api', apiKey: true, keywords: 'zai glm zhipu' },
  perplexity: { group: 'api', apiKey: true, keywords: 'perplexity sonar search' },
  deepinfra: { group: 'api', apiKey: true, keywords: 'deepinfra' },
  siliconcloud: { group: 'api', apiKey: true, keywords: 'siliconflow siliconcloud' },
  cohere: { group: 'api', apiKey: true, keywords: 'cohere command' },
  minimax: { group: 'api', apiKey: true, keywords: 'minimax' },
  qwen: { group: 'api', apiKey: true, keywords: 'qwen dashscope alibaba' },
  compatible: {
    group: 'api',
    badge: 'Custom URL',
    keywords: 'custom openai compatible vllm litellm proxy',
  },
}
export const labelOf = (v: Row) => {
  if (v.provider === 'codex' && (!v.model || v.model === 'auto')) return 'ChatGPT'
  return v.model || providers[v.provider]?.[0] || v.provider || 'AI'
}
export const message = (e: unknown) => (e instanceof Error ? e.message : String(e))
export const dirName = (path: string) =>
  path?.split(/[\\/]/).filter(Boolean).at(-1) || tr('Select folder', 'Chọn thư mục')
export const replace = (rows: Row[], item: Row) => [item, ...rows.filter((v) => v.id !== item.id)]
