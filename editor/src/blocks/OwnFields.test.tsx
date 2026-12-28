// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { findNode, type Node } from '../state';
import { createStore } from '../state/edits';
import { embedOf } from '../canvas/embed';
import { mapOf, placeOf } from './OwnFields';
import { ContentFields } from '../panels/design/ContentFields';

const s = createStore();
let box: HTMLElement;

beforeEach(() => {
  box = document.body.appendChild(document.createElement('div'));
  s.load({ ...structuredClone(fixturePage), siteId: 'site' });
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

const node = () => findNode(s.getState().page!.root, 'own')!;
const draw = () => act(() => render(<ContentFields node={node()} />, box));
async function show(kind: string, props: Record<string, unknown>): Promise<void> {
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'own', kind, props, children: [] } as unknown as Node }]);
  await draw();
}
const field = (name: string) => [...box.querySelectorAll('label')].find((l) => l.textContent!.startsWith(name))!.querySelector<HTMLInputElement>('input, textarea, select')!;
async function type(name: string, value: string): Promise<void> {
  await act(() => {
    const input = field(name);
    input.value = value;
    input.dispatchEvent(new Event(input.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  });
  await draw();
}
const button = (name: string) => [...box.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;

it('finds an icon by what it stands for', async () => {
  await show('icon', { icon: 'star' });
  await vi.waitFor(() => expect(box.querySelector('.icon-now')).not.toBeNull());
  await act(() => box.querySelector<HTMLElement>('.icon-now')!.click());
  const search = box.querySelector<HTMLInputElement>('input[type=search]')!;
  await act(() => {
    search.value = 'call';
    search.dispatchEvent(new Event('input', { bubbles: true }));
  });
  const names = [...box.querySelectorAll('.icon-grid button')].map((b) => b.getAttribute('aria-label'));
  expect(names).toContain('Telephone');
  expect(names).not.toContain('Star');
  await act(() => button('Telephone').click());
  expect(node().props).toEqual({ icon: 'phone' });
  await draw();
  await type('Meaning', 'Call us');
  expect(node().props).toEqual({ icon: 'phone', text: 'Call us' });
  await type('Meaning', '');
  expect(node().props).toEqual({ icon: 'phone' });
});

it('keeps an address that leads somewhere, and says what is wrong with another', async () => {
  await show('icon', { icon: 'instagram' });
  await vi.waitFor(() => expect(field('Leads to')).toBeTruthy());
  await type('Leads to', 'https://instagram.com/rosa');
  expect(node().props).toMatchObject({ href: 'https://instagram.com/rosa' });
  await type('Leads to', 'javascript:alert(1)');
  expect(node().props).toMatchObject({ href: 'https://instagram.com/rosa' });
  expect(box.querySelector('[role=alert]')).not.toBeNull();
  await type('Leads to', '');
  expect(node().props).not.toHaveProperty('href');
});

it('shows the forms of the site, and what is the matter with the chosen one', async () => {
  const forms = [{ id: 'A', title: 'Orders', active: true }, { id: 'B', title: 'Course', active: false }];
  const fetched = vi.fn().mockResolvedValue({ ok: true, status: 200, json: async () => ({ forms }) });
  vi.stubGlobal('fetch', fetched);
  await show('form', { form: 'gone' });
  await vi.waitFor(() => expect(field('Form').textContent).toContain('A form that was deleted'));
  expect(fetched.mock.calls[0][0]).toMatch(/^\/api\/editor\/sites\/[^/]+\/forms$/);
  await type('Form', 'B');
  expect(node().props).toEqual({ form: 'B' });
  expect(box.textContent).toContain('This form is closed.');
  await type('Form', 'A');
  expect(box.textContent).not.toContain('This form is closed.');
});

it('says so when there is no form, and tries again when they do not come', async () => {
  const fetched = vi.fn().mockRejectedValueOnce(new TypeError('offline')).mockResolvedValue({ ok: true, status: 200, json: async () => ({ forms: [] }) });
  vi.stubGlobal('fetch', fetched);
  await show('form', {});
  await vi.waitFor(() => expect(box.textContent).toContain('Couldn’t load your forms.'));
  await act(() => button('Try again').click());
  await vi.waitFor(() => expect(box.textContent).toContain('You have no forms yet.'));
});

it('changes a text that folds out and the way a menu stands', async () => {
  await show('accordion', { text: 'Do you deliver?' });
  await vi.waitFor(() => expect(field('Words')).toBeTruthy());
  await type('Words', 'Do you deliver on Sunday?');
  const check = box.querySelector<HTMLInputElement>('input[type=checkbox]')!;
  await act(() => check.click());
  expect(node().props).toEqual({ text: 'Do you deliver on Sunday?', open: true });
  await draw();
  await act(() => check.click());
  expect(node().props).toEqual({ text: 'Do you deliver on Sunday?' });
});

it('takes the picture of a video away again', async () => {
  await show('video', { src: '/media/a.mp4', poster: '/media/b.webp' });
  await vi.waitFor(() => expect(button('Remove picture before it plays')).toBeTruthy());
  await act(() => button('Remove picture before it plays').click());
  expect(node().props).toEqual({ src: '/media/a.mp4' });
});

it('shows a place on a map from its address', async () => {
  await show('embed', {});
  await vi.waitFor(() => expect(field('Place')).toBeTruthy());
  const place = async (value: string) => {
    await act(() => {
      const input = field('Place');
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await draw();
  };
  await place('Gartenstraße 12, Köln');
  const { href } = node().props as { href: string };
  expect(embedOf(href)?.provider).toBe('maps');
  expect(field('Place').value).toBe('Gartenstraße 12, Köln');
  await place('<b>');
  expect(node().props).toEqual({ href });
  expect(box.querySelector('[role=alert]')).not.toBeNull();
  await place('');
  expect(node().props).toEqual({});
});

it('reads the place from a link of Google Maps', () => {
  for (const link of [
    'https://www.google.com/maps/place/12+Garden+Street/@50.1,8.6,17z/data=!3m1',
    'https://www.google.de/maps/search/12%20Garden%20Street',
    'https://www.google.com/maps/search/?api=1&query=12+Garden+Street',
    'https://maps.google.com/?q=12+Garden+Street',
  ]) expect(placeOf(mapOf(link)), link).toBe('12 Garden Street');
  // A film has no place.
  expect(placeOf('https://vimeo.com/1')).toBeNull();
});

describe('for somebody who may change the design', () => {
  beforeEach(() => void Object.assign(globalThis.__gesso!, { permissions: ['edit', 'design'] }));
  afterEach(() => void Object.assign(globalThis.__gesso!, { permissions: [] }));

  it('gives every row of a table one more cell, and takes it back', async () => {
    const cell = (id: string) => ({ id, kind: 'text', props: { text: id }, children: [] });
    const rows = [['a', 'b'], ['c', 'd']].map((ids, i) => ({ id: `row${i}`, kind: 'container', props: {}, children: ids.map(cell) }));
    s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'own', kind: 'table', props: { repeats: 'row' }, children: rows } as unknown as Node }]);
    await draw();
    await vi.waitFor(() => expect(button('Add a column')).toBeTruthy());
    await act(() => button('Add a column').click());
    const sizes = () => node().children.map((row) => row.children.length);
    expect(sizes()).toEqual([3, 3]);
    await draw();
    await act(() => button('Remove the last column').click());
    expect(node().children.map((row) => row.children.map((each) => each.id))).toEqual([['a', 'b'], ['c', 'd']]);
    await act(() => field('First row').click());
    expect(node().props).toMatchObject({ head: true });
  });

  it('says what stands in front of a list, and how deep a table of contents goes', async () => {
    await show('list', {});
    await vi.waitFor(() => expect(field('In front')).toBeTruthy());
    await type('In front', 'ticks');
    expect(node().props).toEqual({ marks: 'ticks' });
    s.undo();
    s.undo();
    await show('contents', {});
    await type('Down to', '2');
    expect(node().props).toEqual({ depth: 2 });
  });
});

describe('code from another service', () => {
  const id = '01J8Z3K4M5N6P7Q8R9S0T1V2W3';
  beforeEach(() => { globalThis.__gesso!.permissions = ['edit', 'design']; });
  afterEach(() => { globalThis.__gesso!.permissions = []; });
  const said = (answer: object) => vi.stubGlobal('fetch', async () => Response.json(answer));

  it('is offered by its name, and its name becomes the title', async () => {
    said({ on: true, embeds: [{ id, name: 'Newsletter' }] });
    await show('embed', {});
    await vi.waitFor(() => expect(field('Another service')).toBeTruthy());
    expect(field('Address')).toBeTruthy();
    await type('Another service', `code:${id}`);
    expect(node().props).toEqual({ href: `code:${id}`, text: 'Newsletter' });
    expect([...box.querySelectorAll('label')].some((l) => l.textContent!.startsWith('Address'))).toBe(false);
    expect(box.querySelector('[role=alert]')).toBeNull();
    await type('Another service', '');
    expect(node().props).toEqual({});
  });

  it('is not mentioned where nothing was let in', async () => {
    said({ on: false, embeds: [{ id, name: 'Newsletter' }] });
    await show('embed', {});
    await act(() => new Promise((done) => setTimeout(done, 20)));
    expect(box.textContent).not.toContain('Another service');
  });

  it('says when visitors do not see what was placed', async () => {
    said({ on: false, embeds: [{ id, name: 'Newsletter' }] });
    await show('embed', { href: `code:${id}`, text: 'Newsletter' });
    await vi.waitFor(() => expect(box.textContent).toContain('Visitors do not see this.'));
  });
});
