import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { bare, labels } from '../scripts/labels.mjs';
import { BY_ENGLISH } from '../plugins/words.ts';
import { idle } from '../scripts/server.mjs';
import { read, sources, SRC, texts } from '../scripts/texts.mjs';
import { english, OTHERS, state } from '../scripts/translate.mjs';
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

  it('are in the catalogue also where the name beside them does not say that it is a text', () => {
    // connect/words.ts, pages/signInRulesWords.ts …: a word such as `key: 'Key'`.
    const found = files.filter(({ file }) => /ords\.ts$/.test(file)).flatMap(({ file, code }) => [...code.matchAll(/^\s+\w+: '[A-Z]\p{Ll}+',?$/gmu)].map(([line]) => `${file}: ${line.trim()}`));
    expect(found, "Write t('…') there, and put the text into src/words/en.").toEqual([]);
  });

  it('are not in a style sheet, where no other language gets at them', () => {
    const sheets = readdirSync(SRC, { recursive: true }).filter((file) => file.endsWith('.css'));
    expect(sheets.flatMap((file) => [...readFileSync(join(SRC, file), 'utf8').matchAll(/content: *(['"])[^'"\n]*\p{L}{2}[^'"\n]*\1/gu)].map(([said]) => `${file}: ${said}`)), 'Use attr() and an attribute with the text.').toEqual([]);
  });

  it('keep a moment apart from the sentence, since it says "just now" as well as a day', () => {
    // "editado em {when}" would read "editado em agora mesmo".
    const keys = new Set(files.flatMap(({ code }) => [...code.matchAll(/t\('([\w.]+)', \{([^{}]*)\}/g)].flatMap(([, key, filled]) =>
      [...filled.matchAll(/(\w+): sinceText\(/g)].map(([, name]) => `${key} {${name}}`))));
    expect(keys.size).toBeGreaterThan(3);
    const wrong = OTHERS.flatMap((tag) => [...keys].filter((one) => {
      const [, book, key, hole] = /^(\w+)\.(\S+) (.*)$/.exec(one);
      const own = JSON.parse(readFileSync(join(SRC, `words/${tag}/${book}.json`), 'utf8'))[key]?.[1] ?? '';
      return own.indexOf(hole) > 0 && !/[:·] $/.test(own.slice(0, own.indexOf(hole)));
    }).map((one) => `${tag}: ${one}`));
    expect(wrong).toEqual([]);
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
    const books = (language) => readdirSync(join(SRC, 'words', language)).filter((file) => file.endsWith('.json')).sort();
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

describe.each(OTHERS)('the texts in %s', (language) => {
  const load = (book) => JSON.parse(readFileSync(join(SRC, 'words', language, book), 'utf8'));

  it('are all there, fit the English ones, and are used', () => {
    const say = `"node scripts/translate.mjs ${language} > todo.json" lists what is to do, and "node scripts/translate.mjs ${language} done.json" puts it in. "--tidy" takes out what nothing shows.`;
    expect(state(language), say).toEqual({ missing: [], changed: [], left: [] });
  });

  it('name every add-on that comes with Gesso', () => {
    const catalog = readFileSync(join(SRC, '../../crates/gesso-render/src/ext/catalog.rs'), 'utf8');
    const names = Array.from(catalog.matchAll(/Manifest::new\(\s*"[^"]+",\s*"([^"]+)"/g), ([, name]) => name);
    expect(names).toContain('Locations');
    const own = load('server.json');
    // A file has the same name everywhere.
    expect(names.filter((name) => !own[name] && !/\.\w+$/.test(name))).toEqual([]);
  });

  it('use the words of the word list', () => {
    const list = readFileSync(join(SRC, 'words', language, 'GLOSSARY.md'), 'utf8');
    const never = [...list.matchAll(/^\|[^|]*\|[^|]*\|([^|]*)\|$/gm)].flatMap(([, words]) => words.split(',').map((word) => word.trim())).filter((word) => word && !/^(never|-+)$/.test(word));
    expect(never.length).toBeGreaterThan(10);
    const test = new RegExp(`(?<![\\p{L}-])(${never.join('|')})(?![\\p{L}-])`, 'iu');
    const wrong = [];
    // What only the search of blocks and icons reads may hold any word.
    for (const book of readdirSync(join(SRC, 'words', language)).filter((file) => file.endsWith('.json') && file !== 'names.json'))
      for (const [key, text] of Object.entries(load(book))) {
        const own = book === 'server.json' ? text : text[1];
        for (const form of typeof own === 'string' ? [own] : Object.values(own)) if (test.test(form) && !key.startsWith('commands.')) wrong.push(`${book} ${key}: ${form}`);
      }
    expect(wrong, `See src/words/${language}/GLOSSARY.md`).toEqual([]);
  });
});

describe('the texts of the server', () => {
  it('that are listed by hand are still there', () => {
    expect(idle(), 'Take these lines out of checks/server-texts.json').toEqual([]);
  });

  it('are found', () => {
    expect([...english().keys()].filter((key) => key.startsWith('server:')).length).toBeGreaterThan(500);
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
