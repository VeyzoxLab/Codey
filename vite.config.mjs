import { realpathSync } from 'node:fs'

// Some Windows workspaces permit file reads but deny native realpath lookups.
let preserveSymlinks = false
try {
  realpathSync.native('ui/main.tsx')
} catch (error) {
  if (error.code !== 'EPERM' && error.code !== 'EACCES') throw error
  preserveSymlinks = true
}

export default { envDir: false, resolve: { preserveSymlinks } }
