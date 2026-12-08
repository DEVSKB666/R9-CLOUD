import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import pkg from './package.json' with { type: 'json' };
export default defineConfig(({ mode }) => ({
  plugins: [react()],
  // The intro and the readiness check run again after an update: they compare
  // this with the version they last ran for.
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  clearScreen: false,
  // A shipped build keeps no console or debugger statements: it leaks nothing
  // to anyone opening dev tools, and reads less like source. Kept in dev.
  esbuild: mode === 'production' ? { drop: ['console', 'debugger'], legalComments: 'none' } : {},
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/apps/admin-web/.next/**'] },
  },
  envPrefix: ['VITE_'],
  build: {
    target: 'es2022',
    // No source maps ship: the bundle cannot be mapped back to readable source.
    sourcemap: false,
    // Split long-lived vendor code so app updates don't invalidate it, and so the
    // first screen only parses what the library view needs.
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes('node_modules')) return;
          // node_modules may be a symlink to node_modules.nosync (kept out of iCloud).
          const pkg = /[\\/]node_modules(?:\.nosync)?[\\/]((?:@[^\\/]+[\\/])?[^\\/]+)/.exec(id)?.[1] ?? '';
          if (['react', 'react-dom', 'scheduler'].includes(pkg)) return 'react';
          if (id.includes('@radix-ui')) return 'radix';
          if (['motion', 'framer-motion', 'motion-dom', 'motion-utils'].includes(pkg)) return 'motion';
          if (pkg === 'lucide-react') return 'icons';
          if (id.includes('/ogl/')) return 'ogl';
          if (id.includes('@tanstack')) return 'virtual';
          if (id.includes('@fontsource')) return 'fonts';
        },
      },
    },
  },
}));
