// @vitest-environment jsdom
import { readdirSync, readFileSync } from 'node:fs';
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
  const root = `${process.cwd()}/../`;
  const files = [...readdirSync(root + 'templates').filter((name) => name.endsWith('.json')).map((name) => `templates/${name}`), 'crates/gesso-core/src/sections.json'];
  const words = files.flatMap((file) => [...readFileSync(root + file, 'utf8').matchAll(/"repeats": *"([^"]+)"/g)].map(([, word]) => word!));
  expect(words.length).toBeGreaterThan(20);
  expect([...new Set(words)].filter((word) => counted(word, 2).includes('×'))).toEqual([]);
});
