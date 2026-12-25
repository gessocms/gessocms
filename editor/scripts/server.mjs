/**
 * The sentences that the server says in the editor, read from its Rust sources. They stay English there: an answer
 * is the same for everybody, and a build in another language puts its own words in (src/api/answers.ts).
 *
 * Every text that reads like a sentence counts, so a new one is noticed. checks/server-texts.json says which are not
 * for the editor (logs, mails, what AI apps read, published pages), and names the few that are no sentence.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { ROOT } from './texts.mjs';

const CRATES = join(ROOT, '../crates');
const LISTS = JSON.parse(readFileSync(join(ROOT, 'checks/server-texts.json'), 'utf8'));
const SQL = /^(?:SELECT|INSERT|UPDATE|DELETE|WITH|CREATE|PRAGMA|FROM|EXISTS|WHERE|AND|DROP|ALTER|VALUES|ORDER|Basic \{|Bearer )\b|\bWHERE \w/;
const SENTENCE = /^[\p{Lu}“{][^]*\p{Ll}[^]*(?:[.?!]”?|\{\w*\})$/u;

/** A text of `format!` with a name for each hole: `{}` becomes `{1}`, `{2}` … */
export function named(text) {
  let n = 0;
  return text
    .replace(/\\\r?\n\s*/g, '')
    .replace(/\\u\{(\w+)\}/g, (_, code) => String.fromCodePoint(parseInt(code, 16)))
    .replace(/\\n/g, '\n')
    .replace(/\\(["\\'])/g, '$1')
    .replace(/\{(\w*)(?::[^{}]*)?\}/g, (_, name) => `{${name || ++n}}`);
}

/** The texts between quotes in Rust, without comments and without the tests at the end of a file. */
export function literals(source) {
  const code = source.replace(/^[ \t]*#\[cfg\(test\)\]\s*(?:pub(?:\(\w+\))? )?mod \w+ \{[^]*/m, '');
  const found = [];
  for (const [whole, quoted] of code.matchAll(/\/\/[^\n]*|r(#+)"[^]*?"\1|'(?:\\.|[^\\'])'|"((?:[^"\\]|\\[^])*)"/g).map((m) => [m[0], m[2]])) if (quoted !== undefined && whole[0] === '"') found.push(named(quoted));
  return found;
}

const files = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((one) => {
    const path = join(dir, one.name);
    return one.isDirectory() ? (one.name === 'tests' ? [] : files(path)) : /(?<!tests|fixture|testkit)\.rs$/.test(one.name) ? [path] : [];
  });

/** `{ file: texts }` of every sentence, also of those the editor never shows. */
export function sentences() {
  const out = {};
  for (const crate of ['gesso-core', 'gesso-db', 'gesso-render', 'gesso-server'])
    for (const path of files(join(CRATES, crate, 'src'))) {
      const texts = literals(readFileSync(path, 'utf8')).filter((text) => SENTENCE.test(text) && !SQL.test(text) && /\p{Ll}{2}/u.test(text.replace(/\{\w*\}/g, '')) && !text.startsWith('Bearer ') && / \p{Ll}|\p{Ll} |\} /u.test(text));
      if (texts.length) out[path.slice(CRATES.length + 1)] = [...new Set(texts)];
    }
  return out;
}

/** What an AI app can do here, as the page for AI apps names it. */
const tools = () => JSON.parse(readFileSync(join(CRATES, 'gesso-server/src/connect/tools.json'), 'utf8')).tools.map(({ title }) => title);

export function serverTexts(all = sentences()) {
  const shown = new Set([...LISTS.more, ...tools()]);
  for (const [file, texts] of Object.entries(all)) {
    if (LISTS.files.some((name) => file === name || file.startsWith(name + '/'))) continue;
    for (const text of texts) if (!LISTS.not.includes(text)) shown.add(text);
  }
  return shown;
}

/** Lines of checks/server-texts.json that are for nothing any more. */
export function idle(all = sentences()) {
  const files = Object.keys(all);
  const texts = new Set(Object.entries(all).flatMap(([file, texts]) => (LISTS.files.some((name) => file.startsWith(name)) ? [] : texts)));
  const code = readRust();
  return [
    ...LISTS.files.filter((name) => !files.some((file) => file === name || file.startsWith(name + '/'))),
    ...LISTS.not.filter((text) => !texts.has(text)),
    ...LISTS.more.filter((text) => !code.has(text)),
  ];
}

function readRust() {
  const all = new Set();
  for (const crate of ['gesso-core', 'gesso-db', 'gesso-render', 'gesso-server']) for (const path of files(join(CRATES, crate, 'src'))) for (const text of literals(readFileSync(path, 'utf8'))) all.add(text);
  for (const name of readdirSync(join(ROOT, '../templates'))) if (name.endsWith('.json')) for (const [, text] of readFileSync(join(ROOT, '../templates', name), 'utf8').matchAll(/"(?:name|description)": "([^"]*)"/g)) all.add(text);
  return all;
}

if (process.argv[1] === import.meta.filename) {
  for (const [file, texts] of Object.entries(sentences())) console.log(`${file}\n${texts.map((text) => '  ' + JSON.stringify(text)).join('\n')}`);
}
