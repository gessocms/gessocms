import { afterEach, expect, it, vi } from 'vitest';
import cases from '../../crates/gesso-core/src/terms.cases.json';
import { filesFor, find, pagesWith, terms } from './search';

afterEach(() => vi.unstubAllGlobals());

const site = (files: Record<string, unknown>) => {
  const asked: string[] = [];
  vi.stubGlobal('fetch', async (name: string) => {
    asked.push(name);
    const body = files[name];
    return { ok: body !== undefined, status: 404, json: async () => body, text: async () => body };
  });
  return asked;
};

it('reads words as the server does', () => {
  // The server also keeps an Arabic word without its article. Nobody has to type it so.
  for (const [text, words] of cases as [string, string[]][])
    if (!text.includes('ال')) expect(terms(text), text).toEqual(words);
});

it('asks only for files that can have the word', () => {
  const words: [string, string][] = [['0', 'a'], ['bread', 'b'], ['bun', 'c'], ['cake', 'd'], ['cakes', 'e'], ['caki', 'f'], ['cat', 'g']];
  expect(filesFor(words, 'bread')).toEqual(['b']);
  expect(filesFor(words, 'br')).toEqual(['a', 'b']);
  expect(filesFor(words, 'zebra')).toEqual(['g']);
  expect(filesFor(words, 'cak')).toEqual(['c', 'd', 'e']);
});

it('reads the pages of a word, and not the numbers behind it', () => {
  const found = new Map<number, number>();
  pagesWith('bread 0,2!,1f\nshortbread 1\nwheat 5\n', 'bread', found);
  expect([...found]).toEqual([[0, 1], [2, 8], [53, 1], [1, 1]]);
  found.clear();
  pagesWith('bread 0,2!,1f\n', '1f', found);
  expect(found.size).toBe(0);
});

it('finds pages by every word in all rooms, the title first', async () => {
  const asked = site({
    '/search-index.json': { in: 2, rooms: [{ pages: ['p0', 'p1'], words: [['a', 'w0']] }, { pages: ['p2'], words: [['a', 'w1'], ['porto', 'w2']] }] },
    '/media/gesso/words-w0.txt': 'bread 0,2!\nporto 0\n',
    '/media/gesso/words-w1.txt': 'bread 1\n',
    '/media/gesso/words-w2.txt': 'porto 0\n',
    '/media/gesso/pages-p0.json': [['/a/', 'About us', '', 'Who we are'], ['/x/', 'X', '', '']],
    '/media/gesso/pages-p1.json': [['/b/', 'Bread', '', 'Rye']],
    '/media/gesso/pages-p2.json': [['/y/', 'Y', '', ''], ['/c/', 'Coffee', '', '']],
  });
  const urls = async (query: string) => (await find(query)).map(([url]) => url);
  expect(await urls('BRÉAD')).toEqual(['/b/', '/a/', '/c/']);
  expect(await urls('bread, porto')).toEqual(['/a/']);
  expect(await urls('cake')).toEqual([]);
  expect(await urls('  ')).toEqual([]);
  // Each file once, however often somebody asks.
  expect(asked).toHaveLength(new Set(asked).size);
});

it('finds a word however it is written', async () => {
  site({
    '/search-index.json': { in: 2, rooms: [{ pages: ['q0'], words: [['a', 'v0']] }] },
    '/media/gesso/words-v0.txt': 'donaudampfer 1\nstrasse 0\nالكتاب 1\nكتاب 0,1\n',
    '/media/gesso/pages-q0.json': [['/a/', 'A', '', ''], ['/b/', 'B', '', '']],
  });
  // The files of the test above are kept.
  vi.resetModules();
  const { find } = await import('./search');
  const urls = async (query: string) => (await find(query)).map(([url]) => url).sort();
  for (const query of ['Straße', 'STRASSE', 'STRAẞE']) expect(await urls(query), query).toEqual(['/a/']);
  expect(await urls('Donau\u00addampfer')).toEqual(['/b/']);
  for (const query of ['كتاب', 'الكتاب', 'الكتا']) expect(await urls(query), query).toEqual(['/a/', '/b/']);
});
