// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import type { Node } from '../state/types';

vi.stubGlobal('CSSStyleSheet', class { replaceSync() {} });
const { cellBeside, gapAt, hands, inOrder, repeating } = await import('./hands');
const { plainWords } = await import('../layers/clip');

const node = (id: string, kind: string, props: object = {}, children: Node[] = []) => ({ id, kind, props, style: {}, children }) as unknown as Node;
const rect = (left: number, top: number, width: number, height: number) => ({ left, top, right: left + width, bottom: top + height });

it('goes through the page from top to bottom, and past a shared part', () => {
  const page = node('page', 'page', {}, [node('a', 'section', {}, [node('b', 'heading')]), node('part', 'part', {}, [node('part.x', 'text')]), node('c', 'text')]);
  expect(inOrder(page).map(({ id }) => id)).toEqual(['a', 'b', 'part', 'c']);
});

it('finds every box that names its entries, and which of them are in another', () => {
  const lines = node('lines', 'container', { repeats: 'line' }, [node('l', 'text')]);
  const page = node('page', 'page', {}, [node('plans', 'container', { repeats: 'price' }, [node('card', 'container', {}, [lines])]), node('none', 'container', { repeats: 'photo' })]);
  expect(repeating(page).map(({ box, outer }) => [box.id, outer])).toEqual([['plans', true], ['lines', false]]);
});

it('shows a gap where the pointer is, in a column and in a row that wraps', () => {
  const column = [rect(0, 0, 300, 40), rect(0, 60, 300, 40), rect(0, 120, 300, 40)];
  expect(gapAt(column, 50, 70)).toMatchObject({ index: 1, line: { y: 48.5, width: 300 } });
  expect(gapAt(column, 50, 95)!.index).toBe(2);
  expect(gapAt(column, 50, 900)!.index).toBe(3);
  const grid = [rect(0, 0, 100, 80), rect(120, 0, 100, 80), rect(0, 100, 100, 80)];
  expect(gapAt(grid, 130, 40)).toMatchObject({ index: 1, line: { x: 108.5, height: 80 } });
  expect(gapAt(grid, 215, 40)!.index).toBe(2);
  expect(gapAt([], 0, 0)).toBeNull();
});

it('gives other programs the words without their tags', () => {
  const card = node('card', 'container', {}, [node('h', 'heading', { text: 'Flour &amp; <em>salt</em>' }), node('b', 'button', { label: 'Order' }), node('i', 'image', { alt: 'x' })]);
  expect(plainWords(card)).toBe('Flour & salt\nOrder');
});

it('goes from cell to cell with Tab, and to one more row after the last', () => {
  const row = (id: string) => node(id, 'container', {}, [node(id + '1', 'text'), node(id + '2', 'container', {}, [node(id + '2i', 'image'), node(id + '2t', 'text')]), node(id + '3', 'image')]);
  const page = node('page', 'page', {}, [node('t', 'table', { repeats: 'row' }, [row('a'), row('b')]), node('c', 'text')]);
  const from = (id: string, step: 1 | -1) => { const to = cellBeside(page, id, step); return to && (to.cell?.id ?? to.row?.id ?? 'nowhere'); };
  expect(['a1', 'a2t', 'b1', 'b2t'].map((id) => from(id, 1))).toEqual(['a2t', 'b1', 'b2t', 'b']);
  expect(['b2t', 'b1', 'a2t', 'a1'].map((id) => from(id, -1))).toEqual(['b1', 'a2t', 'a1', 'nowhere']);
  expect([from('c', 1), from('t', 1), from('a', 1)]).toEqual([null, null, null]);
});

it('has other tools the moment somebody goes from Build to Edit', () => {
  // The sheet is a stand-in, which a shadow root of jsdom does not take.
  Object.defineProperty(ShadowRoot.prototype, 'adoptedStyleSheets', { configurable: true, set() {} });
  vi.stubGlobal('matchMedia', () => ({ matches: false }));
  Element.prototype.checkVisibility ??= () => true;
  const page = document.body.appendChild(document.createElement('div'));
  const ui = document.body.appendChild(document.createElement('div'));
  const title = page.appendChild(document.createElement('h1'));
  const tree = node('page', 'page', {}, [node('h', 'heading', { text: 'Hello' }), node('t', 'text', { text: 'More' })]);
  let direct = false;
  const at = { left: 10, top: 100, right: 210, bottom: 140, width: 200, height: 40 };
  const made = hands({
    page, ui, now: () => ({ tree, id: 'h', direct, writing: '', editable: true, design: true, ai: false }),
    find: () => title, at: () => null, box: () => title, framed: () => at, from: () => null, pick() {}, write() {}, send() {},
  } as unknown as Parameters<typeof hands>[0]);
  const names = () => [...ui.querySelectorAll('*')].flatMap((el) => [...(el.shadowRoot ?? el).querySelectorAll('.bar button')]).map((b) => b.getAttribute('aria-label') ?? b.textContent);
  made.changed();
  made.paint();
  expect(names()).toContain('Duplicate');
  direct = true;
  made.paint();
  expect(names()).not.toContain('Duplicate');
  expect(names()).toContain('Remove');
});
