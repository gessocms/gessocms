import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { bare, labels } from '../scripts/labels.mjs';
import { BY_ENGLISH } from '../plugins/words.ts';
import { read, sources, SRC, texts } from '../scripts/texts.mjs';
import { calls, move, readBooks } from '../scripts/words.mjs';
import known from './labels.json' with { type: 'json' };

const books = readBooks();
const files = sources().map((file) => ({ file, code: read(file) }));
const FIX = 'Run "node scripts/words.mjs" in editor/ to move them.';

/** What is wrong with the labels, in words. `list` is labels.json. */
function problems(found, list) {
  const out = [];
  const old = list.retired.map(({ words, say }) => ({ test: new RegExp(`\\b(${words})\\b`, 'i'), say }));
  const retired = (text) => old.find(({ test }) => test.test(text));
  const twice = (values) => values.filter((value, at) => values.indexOf(value) !== at);
  for (const label of twice(list.meanings.map((one) => one.label.toLowerCase()))) out.push(`"${label}" has two meanings. Say one of them with another word.`);
  for (const means of twice(list.meanings.map((one) => one.means))) out.push(`Two labels mean "${means}". Use one of them everywhere.`);
  const listed = new Set([...list.meanings.map((one) => one.label), ...list.undescribed, ...list.old]);
  const shown = new Set();
  for (const [key, message] of found) {
    const text = bare(message);
    if (!text) continue;
    shown.add(text);
    const word = retired(text);
    if (word && !list.old.includes(text)) out.push(`${key}: "${text}" has a word that is not used any more. Say "${word.say}".`);
    else if (!listed.has(text)) out.push(`${key}: "${text}" is a new label. Add it to "meanings" in checks/labels.json, with what it means.`);
  }
  for (const text of listed) if (!shown.has(text)) out.push(`"${text}" is not a label any more. Take it out of checks/labels.json.`);
  return out;
}

describe('the texts of the editor', () => {
  it('are all in the catalogue', () => {
    const found = files.flatMap(({ file, code }) => texts(file, code).map((text) => `${file}:${code.slice(0, text.start).split('\n').length}: ${code.slice(text.start, text.end).trim().slice(0, 80)}`));
    expect(found, FIX).toEqual([]);
  });

  it('are used, and have a place for what is filled in', () => {
    const used = new Set();
    const wrong = [];
    for (const { file, code } of files) {
      for (const { key, filled } of calls(file, code)) {
        used.add(key);
        const message = books[key?.split('.')[0]]?.[key?.slice(key.indexOf('.') + 1)];
        if (message === undefined) wrong.push(`${file}: there is no "${key}"`);
        for (const name of filled) if (![message].flatMap((m) => (typeof m === 'string' ? m : Object.values(m ?? {}))).some((m) => m.includes(`{${name}}`)) && name !== 'count') wrong.push(`${file}: "${key}" has no place for {${name}}`);
      }
    }
    expect(wrong).toEqual([]);
    const unused = Object.entries(books).flatMap(([book, all]) => Object.keys(all).map((key) => `${book}.${key}`)).filter((key) => !used.has(key));
    expect(unused, 'Nothing shows these. ' + FIX).toEqual([]);
  });

  it('are in the same files in every language', () => {
    const books = (language) => readdirSync(join(SRC, 'words', language)).sort();
    const languages = readdirSync(join(SRC, 'words'), { withFileTypes: true }).filter((at) => at.isDirectory());
    for (const { name } of languages) expect(books('en')).toEqual(expect.arrayContaining(books(name).filter((file) => !BY_ENGLISH.test(file))));
  });

  it('are moved word for word, and once', () => {
    const code = `import { Button } from './ui';
const gone = (n: number, name: string) => announce(\`“\${name}” was deleted, with \${n} \${n === 1 ? 'page' : 'pages'}.\`);
export const View = ({ n, busy, who }: Props) => (
  <section class="wide" title="Your site">
    <p>Changed by <b>{who}</b> on {n} pages.</p>
    <Button onClick={() => go('Pages')}>{busy ? 'Saving…' : \`Save \${n} pages\`}</Button>
  </section>
);
`;
    const book = {};
    const { code: next } = move('pages/View.tsx', code, book);
    expect(book).toEqual({
      'View.your_site': 'Your site',
      'View.was_deleted_with': '“{name}” was deleted, with {n} {value}.',
      'View.page': 'page',
      'View.pages': 'pages',
      'View.changed_by_on_pages': 'Changed by {b} on {n} pages.',
      'View.saving': 'Saving…',
      'View.save_pages': 'Save {n} pages',
    });
    expect(next).toContain("<p>{t('pages.View.changed_by_on_pages', { b: <b>{who}</b>, n })}</p>");
    expect(next).toContain("go('Pages')");
    expect(move('pages/View.tsx', next, book).code).toBe(next);
  });
});

describe('labels', () => {
  it('have one meaning each, and no word that is not used any more', () => {
    expect(problems(labels(), known)).toEqual([]);
  });

  it('are refused with a retired word, without a meaning, or with two', () => {
    const list = { meanings: [{ label: 'Publish', means: 'Visitors see it.' }], retired: known.retired, old: [], undescribed: [] };
    const say = (found, extra = {}) => problems(new Map(found), { ...list, ...extra }).join('\n');
    expect(say([['a', 'Publish']])).toBe('');
    expect(say([['a', 'Publish'], ['b', 'Restore']])).toContain('Say "Back to what is live"');
    expect(say([['a', 'Publish'], ['b', 'Go live']])).toContain('new label');
    expect(say([['a', 'Publish']], { meanings: [...list.meanings, { label: 'publish', means: 'Send it.' }] })).toContain('two meanings');
    expect(say([['a', 'Publish'], ['b', 'Go live']], { meanings: [...list.meanings, { label: 'Go live', means: 'Visitors see it.' }] })).toContain('Two labels mean');
    expect(say([])).toContain('not a label any more');
  });
});
