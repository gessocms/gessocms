// @vitest-environment jsdom
import { render } from 'preact';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Node } from '../state';
import { createStore } from '../state/edits';
import { findNode, isNode } from '../state';
import { applyPatch } from '../state/patch';
import { mayUnwrap, mayWrap, removeOps, shiftOps, chosen } from '../actions/ops';
import { act, Deeds, type Port } from './act';
import { insertOp, makeBlock, removeOp } from './blocks';
import { moveOp } from './move';

const node = (id: string, kind: string, props: object = {}, children: Node[] = []) => ({ id, kind, props, children }) as unknown as Node;
const row = (id: string, ...texts: string[]) => node(id, 'container', {}, texts.map((text, i) => node(id + (i + 1), 'text', { text })));
const root = () => node('root', 'page', {}, [node('s', 'section', {}, [
  node('h', 'heading', { text: 'Wine', level: 1 }),
  node('t', 'table', { repeats: 'line', head: true }, [row('a', 'Wine', 'Glass'), row('b', 'Riesling', '6.50'), row('c', 'Douro red', '7.00')]),
])]);

const port: Port = { write: vi.fn(), where: vi.fn(), anchor: vi.fn(), focus: vi.fn() };
let store: ReturnType<typeof createStore>;
const now = () => store.getState().page!.root;
const says = () => findNode(now(), 't')!.children.map((line) => line.children.map((cell) => (cell.props as { text?: string }).text));
const lines = [['Wine', 'Glass'], ['Riesling', '6.50'], ['Douro red', '7.00']];

beforeEach(() => {
  document.body.replaceChildren(document.createElement('div'));
  store = createStore(false, null);
  vi.stubGlobal('__gesso', { store, permissions: ['edit', 'design'], applyPatch, findNode, isNode });
  store.load({ id: 'p', siteId: 's', slug: '', title: 'Wine', root: root(), draftSeq: 1 } as unknown as Parameters<typeof store.load>[0]);
  render(<Deeds />, document.body.firstElementChild!);
});

it('moves, copies and repeats the whole line of a cell', () => {
  act({ what: 'down', id: 'b2' }, port);
  expect(says()).toEqual([lines[0], lines[2], lines[1]]);
  store.undo();
  act({ what: 'copy', id: 'b2' }, port);
  expect(says()).toEqual([lines[0], lines[1], lines[1], lines[2]]);
  store.undo();
  act({ what: 'again', id: 'b1' }, port);
  expect(says()).toEqual([lines[0], lines[1], ['', ''], lines[2]]);
});

it('empties a cell instead of taking it out of its line', () => {
  act({ what: 'remove', id: 'b1' }, port);
  expect(says()[1]).toEqual(['', '6.50']);
  store.apply([{ op: 'remove', id: 'b2' }, { op: 'insert', parent: 'b', index: 1, node: node('pic', 'image', { src: '/media/a.webp', alt: '' }) }]);
  act({ what: 'remove', id: 'pic' }, port);
  expect(says()[1]).toEqual(['', '']);
  expect(removeOps(chosen(now(), ['c1', 'c2'])).patch).toEqual([{ op: 'set', id: 'c1', prop: 'text', value: '' }, { op: 'set', id: 'c2', prop: 'text', value: '' }]);
  expect(removeOp(now(), 'c1')).toBeNull();
  // A whole line goes.
  act({ what: 'remove', id: 'c' }, port);
  expect(says()).toHaveLength(2);
});

it('puts nothing between the cells', () => {
  for (const at of ['t', 'b', 'b1']) {
    expect(insertOp(root(), at, makeBlock('text'))).toMatchObject({ parent: 's', index: 2 });
    expect(insertOp(root(), at, makeBlock('container'))).toMatchObject({ parent: 's', index: 2 });
  }
  expect(moveOp(root(), 'h', 'b1', 'after')).toBeNull();
  expect(moveOp(root(), 'h', 't', 'inside')).toBeNull();
  expect(moveOp(root(), 'b1', 'b2', 'after')).toBeNull();
  expect(moveOp(root(), 'b2', 'h', 'after')).toBeNull();
  expect(moveOp(root(), 'b', 'c', 'after')).toMatchObject({ parent: 't', index: 2 });
  act({ what: 'move', id: 'h', parent: 'b', index: 0 }, port);
  act({ what: 'move', id: 'b1', parent: 's', index: 0 }, port);
  expect(says()).toEqual(lines);
  const places = (...ids: string[]) => chosen(root(), ids);
  expect([mayWrap(places('b1', 'b2')), mayWrap(places('b')), mayWrap(places('b1')), mayUnwrap(places('b')[0]!)]).toEqual([false, false, true, false]);
  expect(shiftOps(places('b1'), 'down')).toEqual([]);
});

it('goes from "Add content" to the ready-made sections, and stays there', async () => {
  // As in a browser, a dialog says a little later that it was closed.
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () {
    if (!this.open) return;
    this.open = false;
    setTimeout(() => this.dispatchEvent(new Event('close')), 5);
  };
  vi.stubGlobal('IntersectionObserver', class { observe() {} disconnect() {} });
  act({ what: 'add', id: 'h' }, port);
  await vi.waitFor(() => expect(document.querySelector('.insert-sheet')).toBeTruthy());
  const section = [...document.querySelectorAll<HTMLElement>('.quick-row')].at(-1)!;
  expect(section.textContent).toContain('Add a section');
  section.click();
  await vi.waitFor(() => expect(document.querySelector('.insert-sheet')).toBeNull(), { timeout: 5000 });
  await new Promise((done) => setTimeout(done, 100));
  expect(document.querySelector('dialog')).toBeTruthy();
});

it('finds a table by its name in "Add content", as a writer who may design', async () => {
  vi.stubGlobal('IntersectionObserver', class { observe() {} disconnect() {} });
  act({ what: 'add', id: 'h' }, port);
  await vi.waitFor(() => expect(document.querySelector('.insert-sheet input[type=search]')).toBeTruthy());
  const search = document.querySelector<HTMLInputElement>('.insert-sheet input[type=search]')!;
  search.value = 'table';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await vi.waitFor(() => expect([...document.querySelectorAll('.quick-row strong')].map((el) => el.textContent)).toContain('Table'));
});
