// @vitest-environment jsdom
import { expect, it } from 'vitest';
import type { Node } from '../state';
import { counted, entries, partsOfPage, told } from './QuickEdit';

const block = (id: string, kind: string, children: Node[] = [], binding?: object) =>
  ({ id, kind, props: {}, style: {}, children, ...(binding && { binding }) }) as unknown as Node;

it('keeps what the items of a list show with the list', () => {
  const date = block('date', 'text', [], { collection: 'posts', props: { label: '$published_at' } });
  const list = block('list', 'collection-list', [block('card', 'container', [block('photo', 'image'), date])], { collection: 'posts' });
  const page = block('page', 'page', [block('title', 'heading'), block('part', 'section', [list, block('end', 'text')])]);
  const ids = (all: ReturnType<typeof entries>): unknown[] => all.map(({ node, inside }) => (inside.length ? [node.id, ids(inside)] : node.id));
  expect(ids(entries(page))).toEqual(['title', ['list', ['photo', 'date']], 'end']);
  expect(told(date, 'Paragraph')).toBe('Date published');
  expect(told(block('empty', 'text'), 'Paragraph')).toBe('Paragraph');
});

it('keeps the lines of one price together', () => {
  const card = (n: number) => block(`card${n}`, 'container', [block(`photo${n}`, 'image'), block(`words${n}`, 'container', [block(`name${n}`, 'heading'), block(`cost${n}`, 'text')])]);
  const prices = { ...block('plans', 'container', [card(1), card(2)]), props: { repeats: 'price' } } as Node;
  const faq = { ...block('faq', 'container', [block('q', 'accordion', [block('answer', 'text')]), block('line', 'container')]), props: { repeats: 'question' } } as Node;
  const lines = entries(block('page', 'page', [block('title', 'heading'), prices, faq]));
  const seen = (all: typeof lines): unknown[] => all.map(({ node, inside, word }) => (word ? { [word]: node.id, has: seen(inside) } : node.id));
  expect(seen(lines)).toEqual(['title', { price: 'card1', has: ['photo1', 'name1', 'cost1'] }, { price: 'card2', has: ['photo2', 'name2', 'cost2'] }, { question: 'q', has: ['answer'] }]);
});

it('lists a page by its sections, by what each one says first', () => {
  const words = (id: string, kind: string, text: string) => ({ ...block(id, kind), props: { text } }) as Node;
  const prices = { ...block('plans', 'container', [block('a', 'container'), block('b', 'container')]), props: { repeats: 'price' } } as Node;
  const page = block('page', 'page', [
    block('hero', 'section', [words('small', 'text', 'Since 1998'), words('title', 'heading', 'Fresh <b>flowers</b>')]),
    block('cost', 'section', [words('what', 'heading', 'Prices'), prices]),
    block('line', 'section', [block('space', 'container')]),
  ]);
  expect(partsOfPage(page).map(({ title, about }) => [title, about])).toEqual([
    ['Fresh flowers', 'Since 1998'],
    ['Prices', '2 prices'],
    ['Section', 'Only decoration'],
  ]);
});

it('says where locations add something, and what a block of an add-on is called', () => {
  const at = (id: string, props: object) => ({ ...block(id, 'section'), props }) as unknown as Node;
  const hours = { ...block('h', 'addon'), props: { block: 'gesso-locations/hours' } } as unknown as Node;
  const page = block('page', 'page', [at('own', { local: 'place' }), at('news', { local: 'place', called: 'Local news' }), block('week', 'section', [hours])]);
  const names = new Map([['gesso-locations/hours', 'Opening hours of the location']]);
  expect(partsOfPage(page, undefined, names).map(({ title, about }) => [title, about])).toEqual([
    ['Your sections', 'Locations may add here'],
    ['Local news', 'Locations may add here'],
    ['Opening hours of the location', 'Section'],
  ]);
});

it('names a section without words by what is in it', () => {
  const title = block('t', 'heading', [], { collection: 'posts', props: { text: '$title' } });
  const list = block('list', 'collection-list', [title], { collection: 'posts' });
  const gallery = { ...block('g', 'gallery', [block('x', 'image'), block('y', 'image')]), props: { repeats: 'picture' } } as Node;
  const page = block('page', 'page', [block('a', 'section', [list]), block('b', 'section', [gallery]), block('c', 'section', [block('f', 'form')])]);
  expect(partsOfPage(page).map(({ title, about }) => [title, about])).toEqual([['Posts', 'List of posts'], ['Gallery', '2 pictures'], ['Form', 'Section']]);
});

it('counts the entries of a section in plain words, also in words somebody chose', () => {
  expect([counted('price', 3), counted('price', 1), counted('person', 2), counted('Preis', 3)]).toEqual(['3 prices', '1 price', '2 people', '3 × Preis']);
});

it('has a plural for every word that Gesso itself uses', () => {
  const files = import.meta.glob<string>(['../../../templates/*.json', '../../../crates/gesso-core/src/sections.json'], { eager: true, query: '?raw', import: 'default' });
  const words = Object.values(files).flatMap((text) => [...text.matchAll(/"repeats": *"([^"]+)"/g)].map(([, word]) => word!));
  expect(words.length).toBeGreaterThan(20);
  expect([...new Set(words)].filter((word) => counted(word, 2).includes('×'))).toEqual([]);
});

it('counts every group of a section, without the row of a table that names its columns', () => {
  const box = (id: string, kind: string, word: string, count: number, props = {}) => ({ id, kind, props: { repeats: word, ...props }, children: Array.from({ length: count }, (_, i) => ({ id: id + i, kind: 'container', props: {}, children: [] })) }) as unknown as Node;
  const about = (...boxes: Node[]) => partsOfPage({ id: 'p', kind: 'page', props: {}, children: [{ id: 's', kind: 'section', props: {}, children: boxes }] } as unknown as Node)[0]!.about;
  expect(about(box('starters', 'container', 'dish', 4), box('mains', 'container', 'dish', 5), box('wines', 'table', 'line', 3))).toBe('9 dishes');
  expect(about(box('wines', 'table', 'line', 4, { head: true }), box('reds', 'table', 'line', 3, { head: true }))).toBe('5 lines');
});
