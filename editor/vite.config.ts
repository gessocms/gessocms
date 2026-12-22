import preact from '@preact/preset-vite';
import { defineConfig, type Plugin } from 'vite';

type Hash = { update(data: string): { digest(encoding: 'base64'): string } };

// The config is typechecked without Node's type packages. This keeps those
// imports out of the checker; the config itself runs in Node.
function load<T>(spec: string): Promise<T> {
  const importer = new Function('spec', 'return import(spec)') as (spec: string) => Promise<T>;
  return importer(spec);
}

const ENTRIES = {
  account: 'src/auth/Account.tsx',
  ai: 'src/panels/ai/AiPanel.tsx',
  calendar: 'src/pages/Calendar.tsx',
  comments: 'src/pages/Comments.tsx',
  inbox: 'src/pages/Inbox.tsx',
  content: 'src/panels/content/ContentPanel.tsx',
  overview: 'src/pages/Overview.tsx',
  review: 'src/pages/Review.tsx',
  metadata: 'src/pages/Metadata.tsx',
  seo: 'src/pages/Seo.tsx',
  analytics: 'src/pages/Analytics.tsx',
  services: 'src/pages/Services.tsx',
  metrics: 'src/metrics.ts',
  extensions: 'src/pages/Extensions.tsx',
  appearance: 'src/pages/Appearance.tsx',
  forms: 'src/pages/Forms.tsx',
  webhooks: 'src/pages/Webhooks.tsx',
  backups: 'src/pages/Backups.tsx',
  workspace: 'src/pages/Workspace.tsx',
  library: 'src/pages/Library.tsx',
  team: 'src/pages/Team.tsx',
  dashboard: 'src/pages/Dashboard.tsx',
  devices: 'src/auth/Devices.tsx',
  design: 'src/panels/design/DesignPanel.tsx',
  contentFields: 'src/panels/design/ContentFields.tsx',
  edit: 'src/layers/EditTools.tsx',
  move: 'src/layers/move.ts',
  inspector: 'src/shell/BuildInspector.tsx',
  quick: 'src/layers/QuickEdit.tsx',
  frame: 'src/canvas/frame.ts',
  media: 'src/media/MediaPicker.tsx',
  password: 'src/auth/Password.tsx',
  pages: 'src/pages/entry.tsx',
  deploy: 'src/pages/Deploy.tsx',
  signin: 'src/auth/AuthGate.tsx',
  versions: 'src/versions/VersionsDialog.tsx',
} satisfies Record<string, string>;

// On-demand entries are fetched by URL from the already-built assets folder.
// Rolldown still traces `const url = './seo.js'; import(url)` and fails unless
// those specifiers are left external. @vite-ignore is not enough on a variable.
function leaveRuntimeChunks(): Plugin {
  const runtime = new Set(Object.keys(ENTRIES).map((name) => `./${name}.js`));
  return {
    name: 'leave-runtime-chunks',
    resolveId(source) {
      const bare = source.replace(/[?#].*$/, '');
      if (runtime.has(bare)) return { id: source, external: true };
    },
  };
}

// `new URL('./seo.js', import.meta.url)` finds Seo.tsx on a disk that ignores
// case, and Vite then ships it as a file no browser can run. Stop the build.
function refuseSourceFiles(): Plugin {
  return {
    name: 'refuse-source-files',
    apply: 'build',
    generateBundle(_, bundle) {
      const source = Object.keys(bundle).filter((name) => /\.tsx?$/.test(name));
      if (source.length) this.error(`source files in the build: ${source.join(', ')}`);
    },
  };
}

// The built editor is embedded into the gesso binary (see docs/ARCHITECTURE.md),
// so keep output in one predictable folder.
// The canvas frame is an srcdoc, so its one style and one script inherit the
// editor page's CSP. Hash those exact bytes so the page can allow them and
// nothing else inline.
function canvasCsp(): Plugin {
  return {
    name: 'canvas-csp',
    apply: 'build',
    // writeBundle runs after assets are on disk. closeBundle is too early on
    // Vite 8 / Rolldown, so the CSP hashes would miss frame.js.
    async writeBundle(options) {
      const [{ createHash }, { writeFile }, { existsSync }, { resolve }, { pathToFileURL }] = await Promise.all([
        load<{ createHash(algorithm: string): Hash }>('node:crypto'),
        load<{ writeFile(path: string, data: string): Promise<void> }>('node:fs/promises'),
        load<{ existsSync(path: string): boolean }>('node:fs'),
        load<{ resolve(...paths: string[]): string }>('node:path'),
        load<{ pathToFileURL(path: string): { href: string } }>('node:url'),
      ]);
      const dir = options.dir ?? resolve('dist');
      const file = resolve(dir, 'assets/frame.js');
      if (!existsSync(file)) return;
      const href = pathToFileURL(file).href;
      const mod = await load<{ FRAME_STYLE?: string; FRAME_SCRIPT?: string }>(href);
      const { FRAME_STYLE: style, FRAME_SCRIPT: script } = mod;
      if (typeof style !== 'string' || typeof script !== 'string' || style.length === 0 || script.length === 0) {
        throw new Error('frame.js is missing FRAME_STYLE or FRAME_SCRIPT');
      }
      const hash = (body: string) => 'sha256-' + createHash('sha256').update(body).digest('base64');
      await writeFile(
        resolve(dir, 'canvas-csp.json'),
        JSON.stringify({ style: hash(style), script: hash(script) }) + '\n',
      );
    },
  };
}

export default defineConfig({
  plugins: [preact(), leaveRuntimeChunks(), refuseSourceFiles(), canvasCsp()],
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
      // assets/pages.js loads for New page and Publish. The layer tree is part
      // of the first paint, so it stays in the initial graph.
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
