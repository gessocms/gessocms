import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

// The built editor is embedded into the gesso binary (see docs/ARCHITECTURE.md),
// so keep output in one predictable folder.
export default defineConfig({
  plugins: [preact()],
  // Embedded under /editor/ in the gesso binary (see crates/gesso-server/build.rs).
  base: '/editor/',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    // Every ES2022 browser supports <link rel="modulepreload"> natively (and without it the
    // chunk just loads normally), so the polyfill is dead weight in the initial bundle.
    modulePreload: { polyfill: false },
    rollupOptions: {
      // Sign-in and the Content tab are their own entries, loaded by URL, so
      // their bytes stay out of the initial bundle budget (a plain dynamic
      // import() still leaves Vite's preload helper in the entry). They keep
      // stable names; the server serves them with `no-cache` (see editor_assets.rs).
      input: {
        index: 'index.html',
        signin: 'src/auth/AuthGate.tsx',
        content: 'src/panels/content/ContentPanel.tsx',
      },
      output: {
        entryFileNames: (chunk) =>
          chunk.name === 'signin' || chunk.name === 'content'
            ? `assets/${chunk.name}.js`
            : 'assets/[name]-[hash].js',
      },
      preserveEntrySignatures: 'exports-only',
    },
  },
  server: { port: 5173, proxy: { '/api': 'http://127.0.0.1:4848' } },
});
