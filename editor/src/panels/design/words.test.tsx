// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { findNode, type Node } from '../../state';
import { createStore } from '../../state/edits';
import { ContentFields } from './ContentFields';
import { Popover } from './Popover';

afterEach(() => vi.unstubAllGlobals());

it('shows the words of a heading with formatting, and keeps the formatting until they are typed over', () => {
  const s = createStore();
  s.load(structuredClone(fixturePage));
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  const text = 'A <strong>calm</strong> room<br>&amp; view';
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'title', kind: 'heading', props: { text, level: 2, rich: true }, children: [] } as Node }]);
  const heading = () => findNode(s.getState().page!.root, 'title')!;
  const box = document.body.appendChild(document.createElement('div'));
  void act(() => render(<ContentFields node={heading()} />, box));
  const field = box.querySelector('textarea')!;
  expect(field.value).toBe('A calm room\n& view');
  expect(box.textContent).toContain('This heading has formatting');
  void act(() => {
    field.value = 'A calm house';
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
  expect(heading().props).toMatchObject({ text: 'A calm house' });
  expect(heading().props).not.toHaveProperty('rich');
  s.undo();
  expect(heading().props).toMatchObject({ text, rich: true });
});

it('says in one field where a button leads: a page, a file or an address', async () => {
  const s = createStore();
  s.load({ ...structuredClone(fixturePage), siteId: 'site' });
  vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ pages: [{ id: 'p1', slug: 'contact', title: 'Contact' }, { id: 'p2', slug: 'prices', title: 'Prices' }] }))));
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'go', kind: 'button', props: { label: 'Write', href: '/contact' }, children: [] } as Node }]);
  const box = document.body.appendChild(document.createElement('div'));
  const node = () => findNode(s.getState().page!.root, 'go')!;
  const draw = () => act(() => render(<ContentFields node={node()} />, box));
  await draw();
  const where = () => box.querySelector('select')!;
  await vi.waitFor(() => expect(where().selectedOptions[0]!.textContent).toBe('Contact'));
  const names = () => [...box.querySelectorAll('.d-row > span:first-child')].map((each) => each.textContent);
  expect(names()).toEqual(['Label', 'Where it leads']);

  const choose = async (label: string) => {
    await act(() => {
      where().value = [...where().options].find((each) => each.textContent === label)!.value;
      where().dispatchEvent(new Event('change', { bubbles: true }));
    });
    await draw();
  };
  await choose('Prices');
  expect(node().props).toMatchObject({ href: '/prices' });
  await choose('Another address');
  expect(names()).toEqual(['Label', 'Where it leads', 'Address']);
  // On the way to a longer address it is the one of a page. The field does not go.
  const address = box.querySelector<HTMLInputElement>('input[aria-label="Address"]')!;
  for (const value of ['/contact', '/contact#map']) {
    await act(() => {
      address.value = value;
      address.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await draw();
    expect(box.querySelector('input[aria-label="Address"]')).toBe(address);
  }
  expect(node().props).toMatchObject({ href: '/contact#map' });
});

it('opens beside what it is about where there is room, and below it otherwise', async () => {
  vi.stubGlobal('innerWidth', 1440);
  vi.stubGlobal('innerHeight', 900);
  HTMLDialogElement.prototype.show ??= () => {};
  HTMLDialogElement.prototype.close ??= () => {};
  const box = document.body.appendChild(document.createElement('div'));
  const open = async (left: number, right?: number) => {
    await act(() => render(<Popover label="Describe" anchor={{ left, right, top: 200, bottom: 248 }} filled={false} beside close={() => {}}>words</Popover>, box));
    const { style } = box.querySelector('dialog')!;
    return [style.left, style.top];
  };
  expect(await open(400, 700)).toEqual(['708px', '200px']);
  expect(await open(900, 1300)).toEqual(['572px', '200px']);
  expect(await open(300, 1400)).toEqual(['300px', '252px']);
  expect(await open(300)).toEqual(['300px', '252px']);
});
