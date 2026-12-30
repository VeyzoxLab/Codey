import { resolve } from 'node:path'
import { parseEnv } from 'node:util'

export function buildPlan(variant, mode, ambient, readOfficial) {
  if (
    !['official', 'community'].includes(variant) ||
    !['dev', 'desktop', 'release', 'check'].includes(mode)
  )
    throw Error('Invalid build variant or mode')
  const official = variant === 'official'
  const env = { ...ambient }
  for (const name of Object.keys(env)) {
    if (/^CODEY_(BUILD_)?SUPABASE_(URL|KEY)$/i.test(name)) delete env[name]
  }
  env.CODEY_HOME = resolve('.codey-home', variant)
  const target = official ? 'target/official' : 'target'
  env.CARGO_TARGET_DIR = resolve(target)
  if (official) {
    const config = parseEnv(readOfficial())
    const url = config.CODEY_SUPABASE_URL?.replace(/\/+$/, '')
    const key = config.CODEY_SUPABASE_KEY
    if (
      !/^https:\/\/[a-zA-Z0-9.-]+(:[0-9]+)?$/.test(url) ||
      !URL.canParse(url) ||
      !/^sb_publishable_[a-zA-Z0-9_-]+$/.test(key)
    ) {
      throw new Error('Set an HTTPS project URL and a publishable key in .env.official')
    }

    env.CODEY_BUILD_SUPABASE_URL = url
    env.CODEY_BUILD_SUPABASE_KEY = key
  }
  const release = mode === 'release'
  const args = [
    mode === 'check' ? 'check' : release ? 'build' : 'run',
    '--locked',
    '--target-dir',
    target,
  ]
  if (official) args.push('--features', 'official')
  if (release) args.push('--release')
  if (mode === 'dev') args.push('--', '--web', '--port', official ? '4181' : '4180')
  return { env, args, dist: official ? 'target/official/dist' : 'dist' }
}
