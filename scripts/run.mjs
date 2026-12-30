import { readFileSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { buildPlan } from './variant.mjs'

const [, , variant, mode] = process.argv
const { env, args, dist } = buildPlan(variant, mode, process.env, () =>
  readFileSync(new URL('../.env.official', import.meta.url), 'utf8'),
)
function run(command, argv, environment) {
  const result = spawnSync(command, argv, { stdio: 'inherit', env: environment })
  if (result.error) throw result.error
  if (result.status !== 0) process.exit(result.status || 1)
}

const frontend = { ...env }
delete frontend.CODEY_BUILD_SUPABASE_URL
delete frontend.CODEY_BUILD_SUPABASE_KEY
run(process.execPath, [process.env.npm_execpath, 'run', 'build', '--', '--outDir', dist], frontend)
run('cargo', args, env)
