/**
 * What the other languages lack, for whoever translates.
 *
 *     node scripts/translate.mjs                  says how much is missing, changed or left over
 *     node scripts/translate.mjs es > todo.json   the texts of one language that are to do: { "file.key": "English" }
 *     node scripts/translate.mjs es done.json     puts translations in: { "file.key": "own words" }
 *     node scripts/translate.mjs --tidy           takes out what nothing shows any more
 *
 * A text with a number has a form for one and for the rest: { "one": "…", "other": "…" }. What stands in
 * braces is filled in, so it stays as it is. src/words/<language>/GLOSSARY.md says which word is used for what.
 */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fewerHoles, sameHoles, styleNames } from '../plugins/words.ts';
import { LANGUAGES } from '../src/words/languages.ts';
import { serverTexts } from './server.mjs';
import { ROOT, SRC } from './texts.mjs';
import { readBooks } from './words.mjs';

const CORE = join(ROOT, '../crates/gesso-core/src');
const load = (file) => (existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {});
export const OTHERS = LANGUAGES.map(({ tag }) => tag).filter((tag) => tag !== 'en');

/** Names that other files hold: blocks, ready-made sections, icons, what a look has, styles, fonts, and the page that stands before the editor. */
export function names() {
  const found = new Set();
  const take = (one) => ['name', 'about', 'search'].forEach((key) => one[key] && found.add(one[key]));
  for (const block of Object.values(load(join(CORE, 'blocks.json')))) {
    take(block);
    block.choices?.forEach(take);
  }
  const words = (node) => {
    if (node.props?.repeats) found.add(node.props.repeats);
    node.children?.forEach(words);
  };
  for (const section of Object.values(load(join(CORE, 'sections.json')))) {
    take(section);
    found.add(section.group);
    words(section.tree);
  }
  for (const icon of Object.values(load(join(CORE, 'icons.json')))) take(icon);
  const design = load(join(CORE, 'design.json'));
  for (const list of Object.values(design)) if (Array.isArray(list)) for (const one of list) if (one.name) found.add(one.name);
  for (const name of styleNames({ readFileSync }, join(ROOT, '../crates'))) found.add(name);
  for (const { label } of load(join(CORE, '../../gesso-render/src/theme-fonts.json'))) found.add(label);
  for (const [, text] of readFileSync(join(ROOT, 'index.html'), 'utf8').matchAll(/>([^<>]*\p{L}[^<>]*)</gu)) if (text.trim() !== 'gesso.') found.add(text.trim());
  return found;
}

/** Every English text by its name. Texts of `names.json` and `server.json` are their own name. */
export function english() {
  const all = new Map(Object.entries(readBooks()).flatMap(([book, texts]) => Object.entries(texts).map(([key, text]) => [`${book}.${key}`, text])));
  for (const text of names()) all.set(`names:${text}`, text);
  for (const text of serverTexts()) all.set(`server:${text}`, text);
  return all;
}

const place = (key) => {
  const [, book, mark, name] = /^(\w+)([.:])(.*)$/s.exec(key);
  return { book, name, own: mark === ':' };
};

const fits = (key, text, own) => (key.startsWith('server:') ? fewerHoles(text, own) : sameHoles(text, own));

/** `{ missing, changed, left }` of a language: names of texts, the last of those that nothing shows. */
export function state(language, all = english(), read = (book) => load(join(SRC, 'words', language, book + '.json'))) {
  const books = new Map();
  const bookOf = (book) => books.get(book) ?? books.set(book, read(book)).get(book);
  const out = { missing: [], changed: [], left: [] };
  for (const [key, text] of all) {
    const { book, name, own } = place(key);
    const has = bookOf(book)[name];
    if (has === undefined) out.missing.push(key);
    else if (own ? !fits(key, text, has) : JSON.stringify(has[0]) !== JSON.stringify(text) || !sameHoles(text, has[1])) out.changed.push(key);
  }
  for (const [book, texts] of books) for (const name of Object.keys(texts)) if (!all.has(`${book}.${name}`) && !all.has(`${book}:${name}`)) out.left.push(/^(names|server)$/.test(book) ? `${book}:${name}` : `${book}.${name}`);
  return out;
}

export function put(language, done, all = english()) {
  const books = {};
  for (const [key, own] of Object.entries(done)) {
    const { book, name, own: itself } = place(key);
    if (!all.has(key)) throw new Error(`nothing shows ${key}`);
    if (!fits(key, all.get(key), own)) throw new Error(`${language}: ${key} has to fill in the same as ${JSON.stringify(all.get(key))}`);
    (books[book] ??= load(join(SRC, 'words', language, book + '.json')))[name] = itself ? own : [all.get(key), own];
  }
  save(language, books);
}

function tidy(language) {
  const books = {};
  for (const key of state(language).left) {
    const { book, name } = place(key);
    delete (books[book] ??= load(join(SRC, 'words', language, book + '.json')))[name];
  }
  save(language, books);
}

function save(language, books) {
  for (const [book, texts] of Object.entries(books)) {
    const sorted = Object.fromEntries(Object.entries(texts).sort(([a], [b]) => (a < b ? -1 : 1)));
    writeFileSync(join(SRC, 'words', language, book + '.json'), JSON.stringify(sorted, null, 2) + '\n');
  }
}

if (process.argv[1] === import.meta.filename) {
  const [language, file] = process.argv.slice(2);
  if (language === '--tidy') OTHERS.forEach(tidy);
  else if (language && file) put(language, load(file));
  else if (language) {
    const { missing, changed } = state(language);
    const all = english();
    console.log(JSON.stringify(Object.fromEntries([...missing, ...changed].map((key) => [key, all.get(key)])), null, 2));
  } else
    for (const one of OTHERS) {
      const { missing, changed, left } = state(one);
      console.log(`${one}: ${missing.length} missing, ${changed.length} changed in English, ${left.length} that nothing shows`);
      for (const key of [...missing, ...changed].slice(0, 20)) console.log(`  ${key}`);
    }
}
