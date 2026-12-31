import prefresh from '@prefresh/vite';
import { defineConfig, type Plugin } from 'vite';
import { blockRegistry } from './plugins/blocks.ts';
import { SCREENS } from './plugins/screens.ts';
import { sectionCatalogue } from './plugins/sections.ts';
import { styleGrammar } from './plugins/styles.ts';
import { readNames, wordCatalogue } from './plugins/words.ts';

type Hash = { update(data: string): { digest(encoding: 'base64'): string } };

// The config is typechecked without Node's type packages. This keeps those
// imports out of the checker; the config itself runs in Node.
function load<T>(spec: string): Promise<T> {
  const importer = new Function('spec', 'return import(spec)') as (spec: string) => Promise<T>;
  return importer(spec);
}

const ENTRIES = {
  account: 'src/auth/Account.tsx',
  preferences: 'src/pages/Preferences.tsx',
  ai: 'src/panels/ai/AiPanel.tsx',
  assist: 'src/assist/Assist.tsx',
  calendar: 'src/pages/Calendar.tsx',
  release: 'src/publish/Release.tsx',
  later: 'src/publish/Later.tsx',
  comments: 'src/pages/Comments.tsx',
  bell: 'src/pages/Bell.tsx',
  requests: 'src/pages/Requests.tsx',
  review: 'src/suggest/Review.tsx',
  approval: 'src/pages/ApprovalDialog.tsx',
  content: 'src/panels/content/ContentPanel.tsx',
  collections: 'src/collections/Collections.tsx',
  items: 'src/collections/ItemList.tsx',
  item: 'src/collections/ItemEditor.tsx',
  itemPanels: 'src/collections/ItemPanels.tsx',
  schema: 'src/collections/Schema.tsx',
  palette: 'src/collections/Palette.tsx',
  home: 'src/pages/Home.tsx',
  start: 'src/pages/Start.tsx',
  reminders: 'src/pages/Reminders.tsx',
  publish: 'src/publish/PagePanel.tsx',
  reviewBar: 'src/publish/ReviewBar.tsx',
  readable: 'src/pages/readable.ts',
  metadata: 'src/pages/Google.tsx',
  seo: 'src/pages/Seo.tsx',
  analytics: 'src/pages/Analytics.tsx',
  services: 'src/pages/Services.tsx',
  metrics: 'src/metrics.ts',
  search: 'src/search.ts',
  finder: 'src/finder.ts',
  locations: 'src/locations/HeadOffice.tsx',
  brand: 'src/brand/Brand.tsx',
  locationRules: 'src/locations/Rules.tsx',
  locationParts: 'src/locations/Parts.tsx',
  extensions: 'src/pages/Extensions.tsx',
  addonFiles: 'src/pages/AddonFiles.tsx',
  appearance: 'src/pages/Appearance.tsx',
  look: 'src/look/Look.tsx',
  linkPicker: 'src/richtext/LinkPicker.tsx',
  sharedParts: 'src/pages/SharedParts.tsx',
  partFields: 'src/parts/PartFields.tsx',
  partLooks: 'src/parts/Making.tsx',
  forms: 'src/pages/Forms.tsx',
  imports: 'src/imports/Imports.tsx',
  importReview: 'src/imports/Review.tsx',
  importCompare: 'src/imports/Compare.tsx',
  webhooks: 'src/pages/Webhooks.tsx',
  mail: 'src/pages/Mail.tsx',
  audit: 'src/pages/Audit.tsx',
  backups: 'src/pages/Backups.tsx',
  library: 'src/pages/Library.tsx',
  live: 'src/pages/Live.tsx',
  team: 'src/pages/Team.tsx',
  dashboard: 'src/pages/Dashboard.tsx',
  devices: 'src/auth/Devices.tsx',
  sessions: 'src/auth/Sessions.tsx',
  sso: 'src/auth/SsoPanel.tsx',
  ssoAccount: 'src/auth/SsoAccount.tsx',
  arrivals: 'src/auth/Arrivals.tsx',
  arrive: 'src/auth/Arrive.tsx',
  host: 'src/pages/Host.tsx',
  internet: 'src/pages/Internet.tsx',
  restore: 'src/pages/Restore.tsx',
  signInRules: 'src/pages/SignInRules.tsx',
  ownRoles: 'src/pages/OwnRoles.tsx',
  teamKey: 'src/panels/ai/TeamKey.tsx',
  design: 'src/panels/design/DesignPanel.tsx',
  namesMenu: 'src/panels/design/NamesMenu.tsx',
  contentFields: 'src/panels/design/ContentFields.tsx',
  sections: 'src/sections/Chooser.tsx',
  sectionTrees: 'src/sections/catalogue.ts',
  ownFields: 'src/blocks/OwnFields.tsx',
  addonFields: 'src/blocks/AddonFields.tsx',
  iconPicker: 'src/blocks/IconPicker.tsx',
  bind: 'src/panels/design/BindMenu.tsx',
  templateBar: 'src/canvas/TemplateBar.tsx',
  templates: 'src/pages/Templates.tsx',
  savedTemplates: 'src/pages/SavedTemplates.tsx',
  templateFiles: 'src/pages/TemplateFiles.tsx',
  listFields: 'src/panels/design/ListFields.tsx',
  edit: 'src/layers/EditTools.tsx',
  move: 'src/layers/move.ts',
  act: 'src/layers/act.tsx',
  hands: 'src/canvas/hands.ts',
  craft: 'src/canvas/craft.ts',
  bench: 'src/canvas/Bench.tsx',
  actions: 'src/actions/Actions.tsx',
  inspector: 'src/shell/BuildInspector.tsx',
  quick: 'src/layers/QuickEdit.tsx',
  canvas: 'src/canvas/Canvas.tsx',
  asks: 'src/canvas/Asks.tsx',
  write: 'src/richtext/inPlace.tsx',
  saves: 'src/api/saves.tsx',
  frame: 'src/canvas/frame.ts',
  media: 'src/media/MediaPicker.tsx',
  mediaDetails: 'src/media/MediaDetails.tsx',
  richtext: 'src/richtext/entry.tsx',
  markdown: 'src/richtext/markdown.ts',
  password: 'src/auth/Password.tsx',
  pages: 'src/pages/entry.tsx',
  pageAddress: 'src/pages/PageAddress.tsx',
  trash: 'src/pages/Trash.tsx',
  manyPages: 'src/pages/ManyPages.tsx',
  changes: 'src/pages/Changes.tsx',
  compared: 'src/panels/ai/Compared.tsx',
  deploy: 'src/pages/Deploy.tsx',
  signin: 'src/auth/AuthGate.tsx',
  twofactor: 'src/auth/TwoFactor.tsx',
  brushPanel: 'src/auth/BrushPanel.tsx',
  brush: 'src/auth/brush.ts',
  share: 'src/share/ShareDialog.tsx',
  links: 'src/share/Links.tsx',
  languages: 'src/languages/Languages.tsx',
  site: 'src/pages/Site.tsx',
  details: 'src/pages/Details.tsx',
  connect: 'src/connect/Connect.tsx',
  consent: 'src/connect/Consent.tsx',
  apiKeys: 'src/connect/ApiKeys.tsx',
  sites: 'src/installations/Sites.tsx',
  outside: 'src/outside/Code.tsx',
  versions: 'src/versions/VersionsDialog.tsx',
  startPosts: 'src/collections/startPosts.ts',
  zoneOffer: 'src/publish/ZoneOffer.tsx',
  bothSides: 'src/versions/BothSides.tsx',
  lookHistory: 'src/pages/LookHistory.tsx',
  designMore: 'src/panels/design/More.tsx',
  night: 'src/canvas/night.ts',
  demo: 'src/demo/Bar.tsx',
  lost: 'src/api/lost.tsx',
} satisfies Record<string, string>;

// On-demand entries are fetched by URL from the already-built assets folder.
// Rolldown still traces `const url = './seo.js'; import(url)` and fails unless
// those specifiers are left external. @vite-ignore is not enough on a variable.
function leaveRuntimeChunks(): Plugin {
  const runtime = new Set([...Object.keys(ENTRIES), 'answers'].map((name) => `./${name}.js`));
  return {
    name: 'leave-runtime-chunks',
    // Before Vite looks for a file: a disk that ignores case finds Metadata.tsx for ./metadata.js,
    // and then the editor is another one than the one that is built on Linux.
    enforce: 'pre',
    resolveId(source) {
      const bare = source.replace(/[?#].*$/, '');
      if (runtime.has(bare)) return { id: source, external: true };
    },
  };
}

type Graph = { getModuleInfo(id: string): { importedIds: readonly string[]; importers: readonly string[] } | null };

const source = (path: string) => decodeURIComponent(new URL('./' + path, import.meta.url).pathname);
const MAIN = source('src/main.tsx');

// A line carries six files at a time, and each round costs the time to the server and back.
// So what screens share comes in a few files and not in one for every pair of screens: who
// signs in or opens a page loads no more than before, because each file holds only what all
// the entries of its row load anyway.
type Entry = keyof typeof ENTRIES;
const WORKSPACE: Entry[] = ['dashboard', 'library', 'live'];
const PAGE: Entry[] = ['pages', 'canvas', 'edit', 'move', 'saves', 'live'];
const POST: Entry[] = ['item', 'items', 'richtext'];
/**
 * A file for what somebody loads with one of the entries in each list, and if there is an `only`, with no entry
 * outside of it. A module goes into the first that fits, so nothing in a file needs one further down.
 */
const SHARED: { name: string; all: Entry[][]; only?: Entry[] }[] = [
  { name: 'door', all: [['signin', 'arrivals', 'arrive'], ['dashboard']] },
  // The build runs these to write canvas.html, where there is no page.
  { name: 'drawn', all: [['frame']] },
  // These run in the canvas, a document of its own that has to load them again.
  { name: 'tools', all: [['hands']] },
  { name: 'address', all: [['write'], ['asks']] },
  { name: 'typing', all: [['write']] },
  { name: 'frame', all: [['consent'], WORKSPACE] },
  { name: 'both', all: [WORKSPACE, PAGE] },
  { name: 'workspace', all: [WORKSPACE] },
  { name: 'lists', all: [['home'], ['collections', ...POST]] },
  { name: 'writing', all: [PAGE, POST] },
  { name: 'page', all: [[...PAGE, 'quick', 'contentFields']], only: [...PAGE, 'quick', 'contentFields', 'act', 'actions', 'design', 'designMore', 'inspector', 'craft', 'bench', 'bind', 'templateBar', 'partFields', 'partLooks', 'ownFields', 'addonFields', 'listFields', 'sections', 'sectionTrees', 'ai', 'look'] },
  { name: 'post', all: [POST], only: [...POST, 'itemPanels', 'schema', 'write', 'locations', 'locationParts', 'languages'] },
  // A list of time zones, which the settings need without the rest of what a post has.
  { name: 'zones', all: [['site'], POST] },
  { name: 'pieces', all: [POST] },
];
/** The editor for text weighs more than all of these. It stays by itself. */
const TEXT: Entry[] = ['richtext', 'write'];
const NAMES = ['first', ...SHARED.map(({ name }) => name)];
let groups: Map<string, string> | undefined;

/** The chunk of a module that more than one entry uses: what index.html loads up front, then by the rows above. */
function chunkOf(id: string, graph: Graph): string | null {
  const below = (from: string[]) => {
    const all = new Set<string>(from);
    for (const at of all) for (const next of graph.getModuleInfo(at)?.importedIds ?? []) all.add(next);
    return all;
  };
  if (!groups) {
    groups = new Map();
    const first = below([MAIN]);
    for (const at of below([...first].filter((at) => at !== MAIN && graph.getModuleInfo(at)?.importers.some((by) => !first.has(by))))) groups.set(at, 'first');
    const loads = Object.fromEntries(Object.entries(ENTRIES).map(([name, path]) => [name, below([source(path)])]));
    const entries = new Set(Object.values(ENTRIES).map(source));
    const users = (at: string) => (Object.keys(loads) as Entry[]).filter((entry) => loads[entry].has(at));
    for (const { name, all, only } of SHARED) {
      for (const at of all[0].flatMap((entry) => [...loads[entry]])) {
        if (groups.has(at) || first.has(at) || entries.has(at)) continue;
        const by = users(at);
        if (by.length > 1 && !by.every((entry) => TEXT.includes(entry)) && all.every((some) => some.some((entry) => by.includes(entry))) && (!only || by.every((entry) => only.includes(entry)))) groups.set(at, name);
      }
    }
  }
  return groups.get(id) ?? null;
}

type Chunk = {
  type: 'chunk';
  fileName: string;
  facadeModuleId: string | null;
  imports: string[];
  code: string;
  viteMetadata?: { importedCss: Set<string> };
};

// Vite links the styles of index.html and leaves those of the entries loaded by
// URL to nobody. Let each such file bring its own: its exports are ready once
// the styles are, so a screen never shows without them.
function linkOwnStyles(): Plugin {
  return {
    name: 'link-own-styles',
    apply: 'build',
    enforce: 'post',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const chunks = Object.values(bundle).filter((file) => file.type === 'chunk') as unknown as Chunk[];
        const initial = new Set<string>();
        const visit = (name: string) => {
          const chunk = chunks.find((item) => item.fileName === name);
          if (!chunk || initial.has(name)) return;
          initial.add(name);
          chunk.imports.forEach(visit);
        };
        for (const chunk of chunks) if (chunk.facadeModuleId?.endsWith('/index.html')) visit(chunk.fileName);
        if (!initial.size) this.error('index.html has no script');
        for (const chunk of chunks) {
          const styles = initial.has(chunk.fileName) ? [] : [...(chunk.viteMetadata?.importedCss ?? [])];
          for (const file of styles) {
            chunk.code +=
              `\nawait new Promise(r=>document.head.append(Object.assign(document.createElement("link"),` +
              `{rel:"stylesheet",href:${JSON.stringify('/editor/' + file)},onload:r,onerror:r})));`;
          }
        }
      },
    },
  };
}

// Two lists for the server (editor_assets.rs), which has no other way to know what a build made:
// `kept.json`, the files whose names change with what is in them, so a browser may keep them for
// good, and `screens.json`, all files of each screen (plugins/screens.ts).
function listFiles(base: string): Plugin {
  return {
    name: 'list-files',
    apply: 'build',
    enforce: 'post',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const files = Object.values(bundle) as unknown as (Chunk | { type: 'asset'; fileName: string })[];
        const kept = files.filter(({ fileName }) => fileName.startsWith('assets/') && !Object.keys(entries).some((name) => fileName === `assets/${name}.js`));
        const chunks = new Map(files.flatMap((file) => (file.type === 'chunk' ? [[file.fileName, file]] : [])));
        const first = new Set<string>();
        const visit = (name: string, seen: Set<string>) => {
          const chunk = chunks.get(name);
          if (!chunk || seen.has(name) || first.has(name)) return;
          seen.add(name);
          chunk.imports.forEach((next) => visit(next, seen));
        };
        for (const [name, chunk] of chunks) if (chunk.facadeModuleId?.endsWith('/index.html')) visit(name, first);
        const letters = files.find(({ fileName }) => /geist-latin-wght.*\.woff2$/.test(fileName));
        if (!letters) this.error('the font of the editor is not in the build');
        const screens = Object.fromEntries(Object.entries(SCREENS).map(([screen, { loads, asks }]) => {
          const scripts = new Set<string>();
          for (const entry of loads) {
            if (!chunks.has(`assets/${entry}.js`)) this.error(`${screen} loads ${entry}, which is no entry`);
            visit(`assets/${entry}.js`, scripts);
          }
          // They stand in the code as it asks for them, those that a script links itself among them.
          const styles = new Set([...scripts].flatMap((name) => chunks.get(name)!.code.match(/\/editor\/[\w/-]*assets\/[\w.-]+\.css/g) ?? []));
          return [screen, { scripts: [...scripts].map((name) => base + name), styles: [...styles], font: '/editor/' + letters!.fileName, asks }];
        }));
        this.emitFile({ type: 'asset', fileName: 'kept.json', source: JSON.stringify(kept.map(({ fileName }) => fileName).sort()) });
        this.emitFile({ type: 'asset', fileName: 'screens.json', source: JSON.stringify(screens) });
      },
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

// The canvas is its own sandboxed document, so it can have its own CSP: the page
// being edited may load images and a web font from other hosts, the editor may
// not. Hash its one style and one script so nothing else inline can run there.
function canvasDocument(): Plugin {
  return {
    name: 'canvas-document',
    apply: 'build',
    // writeBundle runs after assets are on disk. closeBundle is too early on
    // Vite 8 / Rolldown, so the document would miss frame.js.
    async writeBundle(options) {
      const [{ createHash }, { unlink, writeFile }, { existsSync }, { resolve }, { pathToFileURL }] = await Promise.all([
        load<{ createHash(algorithm: string): Hash }>('node:crypto'),
        load<{ unlink(path: string): Promise<void>; writeFile(path: string, data: string): Promise<void> }>('node:fs/promises'),
        load<{ existsSync(path: string): boolean }>('node:fs'),
        load<{ resolve(...paths: string[]): string }>('node:path'),
        load<{ pathToFileURL(path: string): { href: string } }>('node:url'),
      ]);
      const dir = options.dir ?? resolve('dist');
      const file = resolve(dir, 'assets/frame.js');
      if (!existsSync(file)) return;
      const mod = await load<{ FRAME_HTML?: string; FRAME_STYLE?: string; FRAME_SCRIPT?: string }>(pathToFileURL(file).href);
      const { FRAME_HTML: html, FRAME_STYLE: style, FRAME_SCRIPT: script } = mod;
      if (!html || !style || !script) {
        throw new Error('frame.js is missing FRAME_HTML, FRAME_STYLE or FRAME_SCRIPT');
      }
      const hash = (body: string) => 'sha256-' + createHash('sha256').update(body).digest('base64');
      await writeFile(resolve(dir, 'canvas.html'), html);
      await writeFile(
        resolve(dir, 'canvas-csp.json'),
        JSON.stringify({ style: hash(style), script: hash(script) }) + '\n',
      );
      // Only a source for the document. No page loads it.
      await unlink(file);
    },
  };
}

type WordFiles = Parameters<typeof wordCatalogue>[0];
const files = await load<WordFiles>('node:fs');
const WORDS = decodeURIComponent(new URL('./src/words', import.meta.url).pathname);
// `npm run build` builds English, and scripts/languages.mjs each other language beside it.
const { GESSO_LANGUAGE: language = 'en', VITEST } = (await load<{ env: Record<string, string | undefined> }>('node:process')).env;
// What the server says is English, so only the other languages have words for it.
const entries = language === 'en' ? ENTRIES : { ...ENTRIES, answers: 'src/api/answers.ts' };
const names = language === 'en' ? undefined : readNames(files, WORDS, language);
const base = language === 'en' ? '/editor/' : `/editor/${language}/`;

// Writes calls into each component that only a page in the browser can answer.
const refresh = VITEST ? [] : await prefresh();

export default defineConfig({
  plugins: [wordCatalogue(files, WORDS, language), refresh, blockRegistry(names), styleGrammar(), sectionCatalogue(names), leaveRuntimeChunks(), refuseSourceFiles(), linkOwnStyles(), listFiles(base), canvasDocument()],
  // Embedded under /editor/ in the gesso binary (see crates/gesso-server/build.rs).
  base,
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  define: { 'import.meta.env.LANGUAGE': JSON.stringify(language) },
  // A style finds its fonts beside it, so it is the same file in every language.
  experimental: { renderBuiltUrl: (_, { hostType }) => (hostType === 'css' ? { relative: true } : undefined) },
  build: {
    outDir: language === 'en' ? 'dist' : `dist/${language}`,
    emptyOutDir: true,
    target: 'es2022',
    // All of them know light-dark(). The stand-in for older ones does not work in the sandbox of the canvas.
    cssTarget: ['chrome123', 'firefox121', 'safari17.5'],
    // Every ES2022 browser supports <link rel="modulepreload"> natively (and without it the
    // chunk just loads normally), so the polyfill is dead weight in the initial bundle.
    modulePreload: { polyfill: false },
    rollupOptions: {
      // On-demand entries are loaded by URL from the main bundle, so their bytes
      // stay out of the initial budget (a plain dynamic import() still leaves
      // Vite's preload helper in the entry). Stable names; the server puts
      // their versions into the first page (see editor_assets.rs). The media picker is fetched
      // when the Media button is first clicked (see src/media/Trigger.tsx).
      // assets/pages.js loads for New page and Publish. The layer tree is part
      // of the first paint, so it stays in the initial graph.
      input: { index: 'index.html', ...entries },
      output: {
        entryFileNames: (chunk) =>
          Object.hasOwn(entries, chunk.name) ? `assets/${chunk.name}.js` : 'assets/[name]-[hash].js',
        assetFileNames: 'assets/[name]-[hash][extname]',
        // What the first load shares with the rest: one file instead of seventeen small ones, which weigh more.
        codeSplitting: { groups: NAMES.map((name, i) => ({ name: (id: string, graph: Graph) => (chunkOf(id, graph) === name ? name : null), debugName: name, priority: NAMES.length - i, includeDependenciesRecursively: false })) },
      },
      preserveEntrySignatures: 'allow-extension',
    },
  },
  // Texts, blocks and sections are put into the code from other files. Vitest does not know those, and would test yesterday's.
  // What a test leaves to the next frame is done before its page is closed.
  ...{ test: { fsModuleCache: false, testTimeout: 20_000, setupFiles: ['./src/ui/effects.setup.ts'] } },
  // The allowlist and the published look of rich text belong to the renderer.
  server: { port: 5173, proxy: { '/api': 'http://127.0.0.1:4848' }, fs: { allow: ['.', '../crates/gesso-core/src', '../crates/gesso-render/src'] } },
});
