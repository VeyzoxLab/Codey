import { Server, Terminal } from 'lucide-react'

// Only allow packaged filenames. Account and MCP profile names may be user supplied.
const monochrome = new Set([
  'anthropic',
  'github',
  'githubcopilot',
  'grok',
  'groq',
  'mcp',
  'moonshot',
  'ollama',
  'openai',
  'vercel',
  'xai',
  'zai',
  'lmstudio',
  'opencode',
  'fireworks',
  'kimi',
  'qwen',
  'cerebras',
  'commandcode',
  'nebius',
  'friendli',
  'chutes',
  'baseten',
  'openwebui',
])
const color = new Set([
  'codex',
  'claude',
  'gemini',
  'openrouter',
  'deepseek',
  'mistral',
  'google',
  'googlecloud',
  'supabase',
  'huggingface',
  'nvidia',
  'together',
  'perplexity',
  'minimax',
  'cohere',
  'cloudflare',
  'deepinfra',
  'siliconcloud',
  'azure',
  'bedrock',
  'sambanova',
  'novita',
  'hyperbolic',
  'stepfun',
  'ai21',
  'doubao',
  'vllm',
])
const aliases = new Map([
  ['chatgpt', 'openai'],
  ['supabasegoogle', 'google'],
  ['supabasegithub', 'github'],
  ['googleoauth', 'google'],
  ['openrouteroauth', 'openrouter'],
  ['copilot', 'githubcopilot'],
  ['stdio', 'mcp'],
  ['siliconflow', 'siliconcloud'],
  ['claudecode', 'claude'],
  ['geminicli', 'gemini'],
  ['googlegemini', 'gemini'],
  ['mistralai', 'mistral'],
  ['togetherai', 'together'],
  ['fireworksai', 'fireworks'],
  ['moonshotai', 'moonshot'],
  ['dashscope', 'qwen'],
  ['githubmodels', 'github'],
  ['opencodezen', 'opencode'],
  ['commandcodeai', 'commandcode'],
  ['volcengine', 'doubao'],
  ['ark', 'doubao'],
  ['compatible', ''],
])

export function Logo({ provider, size = 22 }: { provider: string; size?: number }) {
  const key = provider.toLowerCase().replace(/[\s._-]/g, '')
  const id = aliases.get(key) || key
  const mono = monochrome.has(id)
  const style = { width: size, height: size, flex: 'none', display: 'block' }
  if (!mono && !color.has(id) && id !== 'linear') {
    const Icon = id === 'local' ? Terminal : Server
    return <Icon className="service-logo" aria-hidden style={style} />
  }
  const file = id === 'linear' ? 'logo-light' : mono ? id : id + '-color'
  return (
    <img
      className={mono ? 'service-logo mono' : 'service-logo'}
      src={`/logos/${file}.svg`}
      alt=""
      aria-hidden
      draggable={false}
      width={size}
      height={size}
      style={style}
    />
  )
}
