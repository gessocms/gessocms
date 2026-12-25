/**
 * Builds the editor in every other language, into dist/<language>, after `vite build` has made the English one.
 * What is the same in both, such as styles, fonts and code without words, is kept once: the server
 * takes it from the English files (editor_assets.rs).
 *
 *     node scripts/languages.mjs [language…]
 *     node scripts/languages.mjs --check        what each weighs, for .github/scripts/check-editor-bundle.sh
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { basename, join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { LANGUAGES } from '../src/words/languages.ts';

const ROOT = join(import.meta.dirname, '..');
const DIST = join(ROOT, 'dist');
const OTHERS = LANGUAGES.map(({ tag }) => tag).filter((tag) => tag !== 'en');
const wanted = process.argv.length > 2 ? process.argv.slice(2) : OTHERS;

if (process.argv[2] === '--check') check();
else wanted.forEach(build);

// One after the other: Vite lets a project have one build at a time.
function build(language) {
  const env = { ...process.env, GESSO_LANGUAGE: language };
  execFileSync(process.execPath, [join(ROOT, 'node_modules/vite/bin/vite.js'), 'build', '--logLevel', 'warn'], { cwd: ROOT, env, stdio: 'inherit' });
  const own = join(DIST, language);
  let kept = 0;
  for (const file of readdirSync(own, { recursive: true })) {
    const [here, there] = [join(own, file), join(DIST, file)];
    if (!statSync(here).isFile()) continue;
    if (existsSync(there) && readFileSync(here).equals(readFileSync(there))) rmSync(here);
    else kept += statSync(here).size;
  }
  console.log(`${language}: ${Math.round(kept / 1024)} KB of its own`);
}

/** Another language may not make the first load heavier than English is allowed to be. Files it does not have itself are the English ones. */
function check() {
  const limits = { first: Number(process.env.EDITOR_JS_BUDGET_BYTES ?? 15360), canvas: Number(process.env.EDITOR_CANVAS_LANGUAGE_BUDGET_BYTES ?? 17152) };
  let heavy = false;
  for (const language of OTHERS) {
    const file = (name) => [join(DIST, language, name), join(DIST, name)].find((path) => existsSync(path));
    const load = (name) => {
      const path = file(name);
      if (!path) throw new Error(`${language}: ${name} is loaded and is not there`);
      return readFileSync(path);
    };
    const html = load('index.html').toString();
    const names = new Set([...html.matchAll(/(?:src|href)="[^"]*\/(assets\/[^"]+\.js)"/g)].map((found) => found[1]));
    for (const name of names) for (const [, next] of load(name).toString().matchAll(/(?:from|import) ?"\.\/([^"]+\.js)"/g)) names.add('assets/' + basename(next));
    const sizes = { first: [...names].reduce((sum, name) => sum + gzipSync(load(name), { level: 9 }).length, 0), canvas: gzipSync(load('canvas.html'), { level: 9 }).length };
    for (const [part, size] of Object.entries(sizes)) {
      console.log(`  ${String(size).padStart(8)}  ${language}: ${part === 'first' ? 'initial gzipped JS' : 'canvas.html'} (budget ${limits[part]})`);
      if (size > limits[part]) heavy = true;
    }
  }
  if (heavy) {
    console.error('An editor in another language is over its budget.');
    process.exitCode = 1;
  }
}
