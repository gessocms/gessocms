import { expect, it } from 'vitest';
import { around, find, fold } from './search';

const page = (url: string, title: string, text = '', description = ''): Parameters<typeof around>[0] => [url, title, '', description, text];
const PAGES = [
  page('/a/', 'About us', 'We bake bread in Porto.'),
  page('/b/', 'Bread', 'Rye and wheat.'),
  page('/c/', 'Café', 'Coffee until four.'),
];

it('finds pages by every word, the title first', () => {
  expect(find(PAGES, 'bread').map(([url]) => url)).toEqual(['/b/', '/a/']);
  expect(find(PAGES, 'bread porto').map(([url]) => url)).toEqual(['/a/']);
  expect(find(PAGES, 'CAFE').map(([url]) => url)).toEqual(['/c/']);
  expect(find(PAGES, 'cake')).toEqual([]);
  expect(find(PAGES, '  ')).toEqual([]);
});

it('keeps the place of every character without accents', () => {
  expect(fold('Crème Brûlée')).toBe('creme brulee');
  expect(fold('İstanbul straße')).toHaveLength('İstanbul straße'.length);
});

it('shows the words around the first one that was found', () => {
  const long = page('/d/', 'Long', `${'word '.repeat(60)}needle ${'more '.repeat(60)}`);
  expect(around(long, 'needle')).toMatch(/^….*needle.*…$/);
  expect(around(page('/e/', 'Short', 'text', 'What it is about'), 'about')).toBe('What it is about');
});
