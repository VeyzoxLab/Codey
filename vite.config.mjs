import { realpathSync } from 'node:fs'

// Some Windows workspaces permit file reads but deny native realpath lookups.
let preserveSymlinks = false
try {
  realpathSync.native('ui/main.tsx')
} catch (error) {
  if (error.code !== 'EPERM' && error.code !== 'EACCES') throw error
  preserveSymlinks = true
}

export default {
  envDir: false,
  resolve: { preserveSymlinks },
  build: {
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes('node_modules')) return
          const tail = id.split('node_modules/').pop()
          const parts = tail.split('/')
          const pkg = parts[0].startsWith('@') ? `${parts[0]}/${parts[1]}` : parts[0]
          if (pkg === 'react' || pkg === 'react-dom' || pkg === 'scheduler') return 'react'
          if (pkg === 'lucide-react') return 'icons'
          if (pkg.startsWith('@fontsource')) return 'fonts'
          return 'vendor'
        },
      },
    },
  },
}
