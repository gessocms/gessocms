// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from 'vitest';
import { createStore } from '../state/edits';
import { isCssValue } from '../state/guards';
import { applyPatch } from '../state/patch';
import type { GessoHost, Node } from '../state';
import { commandsOf, craft, press } from './Actions';
import { ACTIONS, fitting, nameOf, nowOf, type Tools } from './list';

const node = (id: string, kind: string, props: object = {}, children: Node[] = [], style: object = {}) => ({ id, kind, props, style, children }) as unknown as Node;
let store: ReturnType<typeof createStore>;
let host: GessoHost;
const said: string[] = [];
const tools: Tools = {
  say: (text) => said.push(text), tell: (text) => said.push(text), focus: vi.fn(), open: vi.fn(), copy: vi.fn(), copied: () => null, twin: (each) => ({ ...each, id: each.id + '2' }), menu: vi.fn(), show: vi.fn(), close: vi.fn(),
};
const ids = () => store.getState().page!.root.children[0]!.children.map(({ id }) => id);
const begin = (permissions: string[], hash: string) => {
  history.replaceState(null, '', hash);
  store = createStore(false, null);
  host = { store, permissions, isCssValue, applyPatch } as unknown as GessoHost;
  vi.stubGlobal('__gesso', host);
  store.load({ id: 'p', siteId: 's', root: node('root', 'page', {}, [node('s', 'section', {}, [node('a', 'heading', { text: 'A', level: 2 }), node('b', 'text', { text: 'B' }), node('c', 'text', { text: 'C' })], { padding: '16px' })]) } as unknown as Parameters<typeof store.load>[0]);
};
beforeEach(() => {
  said.length = 0;
  localStorage.clear();
  begin(['edit', 'design'], '#design');
});

it('does by key what the menu does, for all that are chosen', () => {
  store.select('a');
  press(host, tools, 'shift+arrowdown');
  expect(store.getState()).toMatchObject({ selection: 'a', also: ['b'] });
  press(host, tools, 'mod+d');
  expect(ids()).toEqual(['a', 'b', 'a2', 'b2', 'c']);
  store.undo();
  expect(ids()).toEqual(['a', 'b', 'c']);
  store.select('a');
  store.set({ also: ['b'] });
  press(host, tools, 'delete');
  expect(ids()).toEqual(['c']);
  expect(store.getState().selection).toBe('c');
  expect(said.at(-1)).toBe('Removed: 2 blocks');
});

it('copies a look and pastes it on several blocks', () => {
  store.apply([{ op: 'set_style', id: 'a', prop: 'color', value: '#ff0000' }]);
  store.select('a');
  press(host, tools, 'mod+alt+c');
  store.select('b');
  store.set({ also: ['c'] });
  press(host, tools, 'mod+alt+v');
  expect(store.getState().page!.root.children[0]!.children.map(({ style }) => (style as { color?: string }).color)).toEqual(['#ff0000', '#ff0000', '#ff0000']);
});

it('says so when a key does not fit, and offers nothing of Build outside of it', () => {
  store.select('s');
  press(host, tools, 'mod+g');
  expect(said.at(-1)).toMatch(/does not fit/);
  begin(['edit', 'design'], '#edit');
  store.select('a');
  expect(fitting(nowOf(host, tools)!).filter(({ build }) => build)).toEqual([]);
  begin(['edit'], '#design');
  store.select('a');
  expect(fitting(nowOf(host, tools)!).filter(({ build }) => build)).toEqual([]);
});

it('has every action in the palette, each with a name and an id of its own', () => {
  store.select('a');
  const all = commandsOf(host, tools);
  const now = nowOf(host, tools)!;
  expect(new Set(ACTIONS.map(({ id }) => id)).size).toBe(ACTIONS.length);
  expect(all.length).toBe(fitting(now).length - 1);
  for (const action of ACTIONS) expect(nameOf(action, now)).toBeTruthy();
  const keys = ACTIONS.flatMap((action) => action.keys ?? []);
  // Enter writes in a text and goes into a box. Nothing else shares its keys.
  expect(keys.filter((each, i) => keys.indexOf(each) !== i)).toEqual(['enter']);
});

it('stores one side that was dragged and keeps the others', () => {
  store.select('s');
  craft(host, tools, { what: 'style', id: 's', writes: [{ prop: 'padding-top', value: '40px' }] });
  const { style } = store.getState().page!.root.children[0]!;
  expect(style).toMatchObject({ 'padding-top': '40px', 'padding-left': '16px', 'padding-bottom': '16px' });
  store.setDevice('mobile');
  craft(host, tools, { what: 'style', id: 's', writes: [{ prop: 'width', value: '50%' }, { prop: 'width', value: 'url(x)' }] });
  expect(store.getState().page!.root.children[0]!.style).toMatchObject({ 'mobile:width': '50%' });
});
