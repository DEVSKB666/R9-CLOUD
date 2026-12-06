import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/apps/admin-web/.next/**'] },
  },
  envPrefix: ['VITE_'],
  build: {
    target: 'es2022',
    // Split long-lived vendor code so app updates don't invalidate it, and so the
    // first screen only parses what the library view needs.
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes('node_modules')) return;
          if (/[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/.test(id)) return 'react';
          if (id.includes('@radix-ui')) return 'radix';
          if (/[\\/]node_modules[\\/](motion|framer-motion|motion-dom|motion-utils)[\\/]/.test(id)) return 'motion';
          if (id.includes('/ogl/')) return 'ogl';
          if (id.includes('@tanstack')) return 'virtual';
          if (id.includes('@fontsource')) return 'fonts';
        },
      },
    },
  },
});
