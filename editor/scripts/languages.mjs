/**
 * Builds the editor in every other language, into dist/<language>, after `vite build` has made the English one.
 * What is the same in both, such as styles, fonts and code without words, is kept once: the server
 * takes it from the English files (editor_assets.rs).
 *
 *     node scripts/languages.mjs [language…]
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { LANGUAGES } from '../src/words/languages.ts';

const ROOT = join(import.meta.dirname, '..');
const DIST = join(ROOT, 'dist');
const wanted = process.argv.length > 2 ? process.argv.slice(2) : LANGUAGES.map(({ tag }) => tag).filter((tag) => tag !== 'en');

// One after the other: Vite lets a project have one build at a time.
for (const language of wanted) {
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
