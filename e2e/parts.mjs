#!/usr/bin/env node
// Prints the test files of one part, so that all parts take about as long:
//
//   npx e2e run --config e2e.config.ts $(node parts.mjs 2/4)
//
// `--shard` of the runner counts tests, and one can take a hundred times as long as another.
// seconds.json says how long each file took on GitHub. It need not be exact: a file that is
// not in there counts as NEW, and every file is in one part, whatever the numbers say.
import { readdirSync, readFileSync } from 'node:fs';

const NEW = 15;

/** Files by name, with how long each takes, in `count` lists. The longest go first, each to the list with the least to do. */
export function parts(files, seconds, count) {
  const all = Array.from({ length: count }, () => ({ takes: 0, files: [] }));
  const known = files.map((file) => ({ file, takes: seconds[file] ?? NEW }));
  for (const { file, takes } of known.sort((a, b) => b.takes - a.takes || (a.file < b.file ? -1 : 1))) {
    const least = all.reduce((a, b) => (b.takes < a.takes ? b : a));
    least.takes += takes;
    least.files.push(file);
  }
  return all;
}

if (import.meta.main) {
  const [part, count] = (process.argv[2] ?? '').split('/').map(Number);
  if (!(Number.isInteger(part) && Number.isInteger(count) && part >= 1 && part <= count)) throw new Error('node parts.mjs <part>/<number of parts>');
  const files = readdirSync(new URL('tests/', import.meta.url)).filter((name) => name.endsWith('.e2e.ts')).map((name) => name.slice(0, -'.e2e.ts'.length));
  const seconds = JSON.parse(readFileSync(new URL('seconds.json', import.meta.url), 'utf8'));
  console.log(parts(files, seconds, count)[part - 1].files.map((file) => `tests/${file}.e2e.ts`).join(' '));
}
