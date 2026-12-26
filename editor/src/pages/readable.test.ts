import { expect, it } from 'vitest';
import type { Node } from '../state/types';
import { hardToRead, readingNote } from './readable';

type Style = Record<string, string>;
const box = (style: Style, ...children: Node[]) => ({ id: 'b', kind: 'section', props: {}, style, children }) as Node;
const text = (text: string, style: Style = {}) => ({ id: 't', kind: 'text', props: { text }, style, children: [] }) as Node;
const heading = (text: string, style: Style = {}) => ({ ...paragraph(text, style), kind: 'heading', props: { text, level: 2 } }) as Node;
const paragraph = text;
const page = (...children: Node[]): Node => ({ id: 'p', kind: 'page', props: {}, children });
const navy = { ink: '#f2f2f0', paper: '#1b2430' };

it('finds text that kept a color of its own when the paper changed', () => {
  const root = page(heading('Our story', { color: '#0a5c36' }), text('Fine as it is'));
  expect(hardToRead(root, navy)).toEqual(['Our story']);
  expect(hardToRead(root, { ink: '#18181b', paper: '#ffffff' })).toEqual([]);
  expect(hardToRead(root)).toEqual([]);
});

it('looks at the nearest color behind, in every spelling it knows', () => {
  const pale = { color: '#eee' };
  expect(hardToRead(page(box({ 'background-color': 'white' }, text('Pale', pale))), navy)).toEqual(['Pale']);
  expect(hardToRead(page(box({ background: 'var(--site-ink)' }, box({}, text('Lost', pale)))), navy)).toEqual(['Lost']);
  expect(hardToRead(page(box({ 'background-color': '#000' }, text('Seen', pale))), navy)).toEqual([]);
  expect(hardToRead(page(box({ ...pale, 'background-color': '#fff' }, text('Inherited'))), navy)).toEqual(['Inherited']);
});

it('says nothing about what it cannot tell', () => {
  const pale = text('Pale', { color: '#ffffff' });
  const styles: Style[] = [
    { 'background-image': 'url(/media/a.png)' },
    { background: 'linear-gradient(#fff,#000)' },
    { position: 'absolute' },
    { display: 'none' },
    { 'background-color': 'rebeccapurple' },
  ];
  for (const style of styles) expect(hardToRead(page(box(style, pale))), JSON.stringify(style)).toEqual([]);
});

it('knows the names and styles of the site', () => {
  const name = (id: string, value: string) => ({ id, css: `var(--site-c-${id})`, value, builtIn: false, changed: false });
  const design = {
    colors: [name('sand', '#ffeecc')], type: [{ ...name('huge', '40px'), css: 'var(--site-text-huge)' }],
    text: [{ id: 'quiet', style: { color: '#8a8a8a' } }], buttons: [],
  };
  const worn = (words: string, style: Style = {}) => ({ ...text(words, style), props: { text: words, look: 'quiet' } }) as Node;
  const root = page(text('On sand', { color: 'var(--site-c-sand)' }), worn('Quiet'), worn('Loud', { color: '#000' }), worn('Huge', { 'font-size': 'var(--site-text-huge)' }));
  expect(hardToRead(root, null, design)).toEqual(['On sand', 'Quiet']);
  expect(hardToRead(root)).toEqual([]);
});

it('asks less of large text', () => {
  const grey = { color: '#8a8a8a' };
  expect(hardToRead(page(heading('Large', grey), text('Small', grey), text('Set large', { ...grey, 'font-size': '2rem' })))).toEqual(['Small']);
  expect(hardToRead(page(heading('Set small', { ...grey, 'font-size': '14px' })))).toEqual(['Set small']);
});

it('names a few of them', () => {
  expect(readingNote([])).toBe('');
  expect(readingNote(['A'])).toBe('“A” is hard to read against the color behind.');
  expect(readingNote(['A', 'B'])).toBe('“A” and “B” are hard to read against the color behind.');
  expect(readingNote(['A', 'B', 'C', 'D', 'E'])).toBe('“A”, “B”, “C” and 2 more are hard to read against the color behind.');
});

it('finds nothing to change in the starters', () => {
  type Block = { kind: string; style?: Style; children?: Block[] } & Record<string, unknown>;
  type File = { name: string; look: { theme: { ink: string; paper: string } }; pages: { title: string; tree: Block }[] };
  const node = ({ kind, style, children = [], ...props }: Block): Node =>
    ({ id: kind, kind, style, props, children: children.map(node) }) as unknown as Node;
  const files = Object.values(import.meta.glob<File>('../../../templates/*.json', { eager: true, import: 'default' }));
  // Every starter: there are thirteen.
  expect(files).toHaveLength(13);
  for (const { name, look, pages } of files) {
    for (const { title, tree } of pages) {
      expect(hardToRead(node(tree), look.theme), `${name}: ${title}`).toEqual([]);
      expect(hardToRead(node(tree), { ...look.theme, ink: look.theme.paper }), `${name}: ${title}`).not.toEqual([]);
    }
  }
});
