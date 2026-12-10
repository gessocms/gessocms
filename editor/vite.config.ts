import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

// The built editor is embedded into the gesso binary (see docs/ARCHITECTURE.md),
// so keep output in one predictable folder.
export default defineConfig({
  plugins: [preact()],
  // Embedded under /editor/ in the gesso binary (see crates/gesso-server/build.rs).
  base: '/editor/',
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022' },
  server: { port: 5173, proxy: { '/api': 'http://127.0.0.1:4848' } },
});
