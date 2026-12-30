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
  expect(names()).toEqual(['Label', 'Leads to']);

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
  expect(names()).toEqual(['Label', 'Leads to', 'Address']);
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

it('names the page a button leads to on a large site without loading all pages', async () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
  const s = createStore();
  s.load({ ...structuredClone(fixturePage), siteId: 'large' });
  const pages = Array.from({ length: 2003 }, (_, n) => ({ id: `p${n}`, slug: `page-${n}`, title: `Page ${n}` }));
  pages[1500]!.title = pages[1501]!.title = 'Twins';
  let asked: string[] = [];
  vi.stubGlobal('fetch', vi.fn(async (url: string) => {
    const query = new URL(url, 'http://x').searchParams;
    if (url.endsWith('/sites')) return Response.json({ sites: [{ id: 'large' }] });
    if (!url.includes('/pages')) return Response.json({ items: [] });
    asked.push(url.split('/pages')[1]!);
    if (query.has('at')) {
      const page = pages.find(({ slug }) => slug === query.get('at'));
      return Response.json({ pages: page ? [page, ...pages.filter((each) => each !== page && each.title === page.title)] : [], next_after: null });
    }
    if (query.has('q')) return Response.json({ pages: pages.filter(({ title }) => title.toLowerCase().includes(query.get('q')!)), next_after: null });
    const from = pages.findIndex(({ slug }) => slug === query.get('after')) + 1, end = from + Number(query.get('limit') ?? 50);
    return Response.json({ pages: pages.slice(from, end), next_after: pages[end] ? pages[end - 1]!.slug : null });
  }));
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  const box = document.body.appendChild(document.createElement('div'));
  const hrefs = { one: '/page-1999', twin: '/page-1501', gone: '/page-9999', away: 'https://x.example/' };
  s.apply(Object.entries(hrefs).map(([id, href]) => ({ op: 'insert', parent: 'hero', index: 0, node: { id, kind: 'button', props: { label: 'Go', href }, children: [] } as Node })));
  const node = (id: string) => findNode(s.getState().page!.root, id)!;
  const select = async (id: string) => {
    asked = [];
    await act(() => render(<ContentFields key={id} node={node(id)} />, box));
  };
  const where = () => box.querySelector('select')!;
  const shown = () => where().selectedOptions[0]!.textContent;
  const address = () => box.querySelector<HTMLInputElement>('input[aria-label="Address"]');
  const finder = () => [...box.querySelectorAll('button')].find((each) => each.textContent === 'Find a page…');

  await select('one');
  expect(address(), 'no field comes and goes while the name is on its way').toBeNull();
  await vi.waitFor(() => expect(shown()).toBe('Page 1999'));
  expect(asked).toEqual(['?limit=200', '?at=page-1999']);
  expect([...where().options].map((each) => each.textContent)).toEqual(['Choose, or type an address', 'Page 1999', 'A file', 'Another address']);
  await select('twin');
  await vi.waitFor(() => expect(shown()).toBe('Twins · /page-1501'));
  expect(asked).toEqual(['?at=page-1501']);
  await select('gone');
  await vi.waitFor(() => expect(shown()).toBe('Another address'));
  expect(address()!.value).toBe('/page-9999');
  await select('away');
  expect(shown()).toBe('Another address');
  expect(asked).toEqual([]);

  const find = async () => {
    await act(() => finder()!.click());
    await vi.waitFor(() => expect(box.querySelectorAll('.rt-picker li')).toHaveLength(200));
  };
  await find();
  await act(() => box.querySelector<HTMLElement>('.g-dialog__header button')!.click());
  expect(shown(), 'closed without a choice').toBe('Another address');
  await find();
  const search = box.querySelector<HTMLInputElement>('input[type=search]')!;
  await act(() => {
    search.value = 'page 1777';
    search.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await vi.waitFor(() => expect(box.querySelector('.rt-picker li')?.textContent).toBe('Page 1777/page-1777'));
  await act(() => box.querySelector<HTMLElement>('.rt-picker li button')!.click());
  expect(node('away').props).toMatchObject({ href: '/page-1777' });
  await act(() => render(<ContentFields key="away" node={node('away')} />, box));
  await vi.waitFor(() => expect(shown()).toBe('Page 1777'));
  expect(box.querySelector('.rt-picker')).toBeNull();
  render(null, box);
});

it('does not take a refused list for a site without pages', async () => {
  const s = createStore();
  s.load({ ...structuredClone(fixturePage), siteId: 'busy' });
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ error: 'rate_limited', message: 'Too many requests.' }, { status: 429 })));
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'go', kind: 'button', props: { label: 'Go', href: '/contact' }, children: [] } as Node }]);
  const box = document.body.appendChild(document.createElement('div'));
  await act(() => render(<ContentFields node={findNode(s.getState().page!.root, 'go')!} />, box));
  await vi.waitFor(() => expect([...box.querySelectorAll('button')].map((each) => each.textContent)).toContain('Find a page…'));
  expect(box.querySelector('select')!.selectedOptions[0]!.textContent).toBe('/contact');
  expect(box.querySelector('input[aria-label="Address"]')).toBeNull();
  render(null, box);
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
