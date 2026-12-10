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
      // The sign-in page is its own entry, loaded by URL from main.tsx, so its
      // bytes stay out of the initial bundle budget (a plain dynamic import()
      // still leaves Vite's preload helper in the entry). It keeps a stable
      // name; the server serves it with `no-cache` (see editor_assets.rs).
      // The media picker works the same way: its own entry, fetched by URL when
      // the Media button is first clicked (see src/media/Trigger.tsx).
      input: { index: 'index.html', signin: 'src/auth/AuthGate.tsx', media: 'src/media/MediaPicker.tsx' },
      output: {
        entryFileNames: (chunk) =>
          chunk.name === 'signin' || chunk.name === 'media' ? `assets/${chunk.name}.js` : 'assets/[name]-[hash].js',
      },
      preserveEntrySignatures: 'exports-only',
    },
  },
  server: { port: 5173, proxy: { '/api': 'http://127.0.0.1:4848' } },
});
