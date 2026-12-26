// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { findNode, type Node } from '../state';
import { createStore } from '../state/edits';
import { ContentFields } from '../panels/design/ContentFields';
import { extraText } from '../layers/label';
import { addonChoice, forgetAddonBlocks, type AddonBlock } from './addons';
import { fitting } from './AddonFields';

vi.mock('../state/role', async (original) => ({ ...(await original<object>()), can: () => true }));

const week: AddonBlock = {
  block: 'opening-hours/week', name: 'Opening hours', about: 'Days and hours', addon: 'Hours',
  fields: [
    { id: 'title', name: 'Heading', type: 'text' },
    { id: 'days', name: 'Days', type: 'list', fields: [{ id: 'day', name: 'Day', type: 'text' }, { id: 'more', name: 'Link', type: 'link' }] },
  ],
  options: [{ id: 'look', name: 'Look', type: 'choice', start: 'plain', choices: [{ id: 'plain', name: 'Plain' }, { id: 'card', name: 'Card' }] }],
  start: { title: { text: 'Opening hours' }, days: { list: [{ day: { text: 'Monday' } }, { day: { text: 'Friday' } }] } },
};
const s = createStore();
let box: HTMLElement;

beforeEach(() => {
  forgetAddonBlocks();
  box = document.body.appendChild(document.createElement('div'));
  s.load({ ...structuredClone(fixturePage), siteId: 'site' });
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ blocks: [week] }))));
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

const node = () => findNode(s.getState().page!.root, 'own') as Extract<Node, { kind: 'addon' }>;
const draw = () => act(() => render(<ContentFields node={node()} />, box));
async function show(props: object): Promise<void> {
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'own', kind: 'addon', props, children: [] } as unknown as Node }]);
  await draw();
}
const button = (name: string) => [...box.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;
const field = (name: string) => [...box.querySelectorAll('label')].find((l) => l.querySelector('span')?.textContent === name)!.querySelector<HTMLInputElement>('input, select')!;
async function press(name: string): Promise<void> {
  await act(() => button(name).click());
  await draw();
}
async function type(name: string, value: string): Promise<void> {
  await act(() => {
    const input = field(name);
    input.value = value;
    input.dispatchEvent(new Event(input.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  });
  await draw();
}

it('writes into the fields that the add-on names', async () => {
  await show(addonChoice(week).start!.props!);
  await vi.waitFor(() => expect(box.textContent).toContain('From the add-on Hours'));
  await type('Heading', 'Come in');
  expect(node().props.fields!.title).toEqual({ text: 'Come in' });
  expect(extraText(node())).toBe('Come in');
  await type('Look', 'card');
  expect(node().props.options).toEqual({ look: 'card' });
  await type('Look', 'plain');
  expect(node().props.options).toBeUndefined();
});

it('adds, moves and takes out entries of a list', async () => {
  await show({ block: week.block, fields: week.start });
  await vi.waitFor(() => expect(button('Add to Days')).toBeDefined());
  const days = () => node().props.fields!.days.list!.map(({ day }) => day.text);
  await press('Add to Days');
  expect(days()).toEqual(['Monday', 'Friday', '']);
  await type('Day', 'Sunday');
  await press('Move Sunday up');
  expect(days()).toEqual(['Monday', 'Sunday', 'Friday']);
  await type('Link', 'javascript:go()');
  expect(node().props.fields!.days.list![1].more).toBeUndefined();
  await press('Remove Sunday');
  expect(days()).toEqual(['Monday', 'Friday']);
});

it('says why a block without its add-on shows nothing, and leaves its words', async () => {
  await show({ block: 'gone-one/box', fields: { title: { text: 'Kept' } } });
  await vi.waitFor(() => expect(box.textContent).toContain('“gone-one” is not on this site'));
  expect(node().props.fields).toEqual({ title: { text: 'Kept' } });
});

it('leaves out what a newer version has no field for', () => {
  const values = { old: { text: 'x' }, title: { text: 'y' }, days: { list: [{ day: { text: 'z' }, gone: { number: 1 } }] } };
  expect(fitting(week.fields, values)).toEqual({ title: { text: 'y' }, days: { list: [{ day: { text: 'z' } }] } });
});

it('is as wide as its column once it is on a page', () => {
  expect(addonChoice(week).start!.style).toEqual({ width: '100%' });
});
