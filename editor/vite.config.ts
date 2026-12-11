import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';

const ENTRIES = {
  content: 'src/panels/content/ContentPanel.tsx',
  design: 'src/panels/design/DesignPanel.tsx',
  frame: 'src/canvas/frame.ts',
  media: 'src/media/MediaPicker.tsx',
  signin: 'src/auth/AuthGate.tsx',
  versions: 'src/versions/VersionsDialog.tsx',
} satisfies Record<string, string>;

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
      // On-demand entries are loaded by URL from the main bundle, so their bytes
      // stay out of the initial budget (a plain dynamic import() still leaves
      // Vite's preload helper in the entry). Stable names; the server serves
      // them with `no-cache` (see editor_assets.rs). The media picker is fetched
      // when the Media button is first clicked (see src/media/Trigger.tsx).
      input: { index: 'index.html', ...ENTRIES },
      output: {
        entryFileNames: (chunk) =>
          Object.hasOwn(ENTRIES, chunk.name) ? `assets/${chunk.name}.js` : 'assets/[name]-[hash].js',
      },
      preserveEntrySignatures: 'exports-only',
    },
  },
  server: { port: 5173, proxy: { '/api': 'http://127.0.0.1:4848' } },
});
