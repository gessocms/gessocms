// Whoever speaks to the computer says the word on the button. Its longer name
// has to contain that word, in every language.
import { expect, test } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const SRC = new URL('../src', import.meta.url).pathname;
const LANGS = ['en', 'pt-BR', 'es'];
/** What a button says while it works. Nobody can press it then. */
const BUSY = /…$/;

const texts = Object.fromEntries(LANGS.map((lang) => {
  const dir = join(SRC, 'words', lang);
  const files = readdirSync(dir).filter((name) => name.endsWith('.json') && !['server.json', 'names.json'].includes(name));
  return [lang, Object.fromEntries(files.flatMap((name) => Object.entries(JSON.parse(readFileSync(join(dir, name), 'utf8')))
    .map(([key, text]) => [`${name.slice(0, -5)}.${key}`, lang === 'en' ? text : text[1]])))];
}));

/** The words of a text without its case, its marks and its places for names. */
const plain = (text) => text.toLowerCase().replace(/\{\w+\}/g, ' ').replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
const each = (text) => (typeof text === 'string' ? [text] : Object.values(text));

/** Where the opening tag ends that `at` is in. */
function closes(code, at) {
  for (let depth = 0; at < code.length; at++) {
    if (code[at] === '{') depth++;
    else if (code[at] === '}') depth--;
    else if (code[at] === '>' && !depth) return at;
  }
  return at;
}

/** Every button and link with a name of its own: the keys of the name, and of what it shows. */
function* named(code) {
  for (const { index, 0: opening } of code.matchAll(/<(?:[Bb]utton|PickLink|a)\b/g)) {
    const end = closes(code, index);
    const label = /aria-label=\{([^]*)$/.exec(code.slice(index, end));
    if (!label || code[end - 1] === '/') continue;
    const shown = code.slice(end + 1, code.indexOf(`</${opening.slice(1)}>`, end));
    const keys = (part) => [...part.matchAll(/\bt\('([^']+)'/g)].map(([, key]) => key);
    yield { name: keys(label[1].split(/\s[\w-]+=[{"]/)[0]), shown: keys(shown) };
  }
}

test('the name of a button contains the words on it', () => {
  let seen = 0;
  const wrong = [];
  for (const file of readdirSync(SRC, { recursive: true, encoding: 'utf8' }).filter((name) => /(?<!\.test)\.tsx$/.test(name))) {
    for (const { name, shown } of named(readFileSync(join(SRC, file), 'utf8'))) {
      if (!name.length || !shown.length) continue;
      seen++;
      for (const lang of LANGS) {
        const words = shown.filter((key) => !each(texts[lang][key]).some((text) => BUSY.test(text)));
        words.forEach((key, i) => {
          // `on ? t('…') : t('…')` in the name and on the button belong together, one by one.
          const full = (name.length === words.length ? [name[i]] : name).flatMap((one) => each(texts[lang][one]).map(plain));
          const said = each(texts[lang][key]).map(plain);
          if (!said.every((word) => full.some((one) => one.includes(word)))) wrong.push(`${file} (${lang}): “${said}” is not in “${full}”`);
        });
      }
    }
  }
  expect(wrong).toEqual([]);
  expect(seen).toBeGreaterThan(30);
});
