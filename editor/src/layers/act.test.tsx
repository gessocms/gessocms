// @vitest-environment jsdom
import { render } from 'preact';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Node } from '../state';
import { createStore } from '../state/edits';
import { Notices } from '../ui/notice';
import { act, type Port } from './act';

const node = (id: string, kind: string, props: object = {}, children: Node[] = []) => ({ id, kind, props, style: {}, children }) as unknown as Node;
const card = (id: string, name: string) =>
  node(id, 'container', { anchor: id }, [node(`${id}-pic`, 'image', { src: '/media/a.webp', alt: '' }), node(`${id}-name`, 'heading', { text: name, level: 3 })]);
const root = () => node('root', 'page', {}, [node('s', 'section', {}, [node('h', 'heading', { text: 'Prices', level: 1 }), node('list', 'container', { repeats: 'price' }, [card('a', 'Haircut'), card('b', 'Colour')])])]);

const port: Port = { write: vi.fn(), where: vi.fn(), anchor: vi.fn(), focus: vi.fn() };
let store: ReturnType<typeof createStore>;
const prices = () => store.getState().page!.root.children[0]!.children[1]!.children;
const names = () => prices().map((each) => (each.children[1]!.props as { text: string }).text);
const settled = () => new Promise((done) => setTimeout(done, 60));
const undo = () => [...document.querySelectorAll('button')].find((each) => each.textContent === 'Undo');

beforeEach(async () => {
  document.body.replaceChildren(document.createElement('div'));
  store = createStore(false, null);
  vi.stubGlobal('__gesso', { store, permissions: ['edit', 'design'] });
  store.load({ id: 'p', siteId: 's', slug: '', title: 'Prices', root: root(), draftSeq: 1 } as unknown as Parameters<typeof store.load>[0]);
  render(<Notices />, document.body.firstElementChild!);
  await settled();
});

it('takes back the removed block, and goes with the next step', async () => {
  act({ what: 'remove', id: 'a' }, port);
  await settled();
  expect(names()).toEqual(['Colour']);
  undo()!.click();
  await settled();
  expect(names()).toEqual(['Haircut', 'Colour']);
  expect(undo()).toBeUndefined();

  act({ what: 'remove', id: 'a' }, port);
  await settled();
  expect(undo()).toBeTruthy();
  // Something else is changed. Undo here would now take that back and not the price.
  store.apply([{ op: 'set', id: 'h', prop: 'text', value: 'What it costs' }]);
  await settled();
  expect(undo()).toBeUndefined();
});

it('copies a whole price with its words and its picture, beside the first', async () => {
  act({ what: 'copy', id: 'a' }, port);
  await settled();
  expect(names()).toEqual(['Haircut', 'Haircut', 'Colour']);
  const [first, copy] = prices();
  expect(store.getState().selection).toBe(copy!.id);
  expect(copy!.children[0]!.props).toEqual(first!.children[0]!.props);
  expect(copy!.props).not.toHaveProperty('anchor');
  expect(copy!.children[0]!.id).not.toBe(first!.children[0]!.id);
  expect(document.body.textContent).toContain('Price copied');
  undo()!.click();
  expect(names()).toEqual(['Haircut', 'Colour']);
});
