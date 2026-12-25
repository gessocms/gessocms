// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Review } from './Review';
import type { Doc, Suggestion } from './model';

const standing = { public: true, pending: 'none', goesLiveAt: null, review: null, unreadBy: null } as const;
const doc = (id: string, more: Partial<Doc> = {}): Doc => ({
  id, kind: 'page', title: id, address: '/' + id, status: 'proposed', draft: false, since: null, clashes: [], rest: true, edited: true, revision: 3, parts: [], problems: [], standing, ...more,
});
const clash = { node: 'h', field: 'text', gone: false, old: 'old', suggested: 'by the app', current: 'by Ana' };
const suggestion = (more: Partial<Suggestion> = {}): Suggestion => ({
  id: 'ch_1', app: 'Claude', note: 'New prices', state: 'open', yours: true, seen: 'v1', docs: [doc('prices'), doc('contact', { clashes: [clash], since: 'Ana', rest: false })],
  outside: [{ what: 'picture', url: 'https://pics.test/a.png?w=draft', of: 'prices' }], moreOutside: 0, replies: [], can: { decide: true, publish: true, reply: true, undo: false },
  createdAt: Date.now(), updatedAt: Date.now(), expiresAt: Date.now() + 1e9, ...more,
} as Suggestion);

let answer: () => Response;
let asked: [string, unknown][] = [];
const host = document.createElement('div');
const page = (text: string) => ({ title: 'x', slug: 'x', metadata: {}, root: { id: 'p', kind: 'page', props: {}, children: [{ id: 'h', kind: 'heading', props: { text }, children: [] }] } });
const settle = () => act(async () => { for (let i = 0; i < 5; i++) await new Promise((done) => setTimeout(done)); });
const names = () => [...host.querySelectorAll('button')].map((el) => el.getAttribute('aria-label') ?? el.textContent);
const press = async (name: string) => {
  await act(() => [...host.querySelectorAll('button')].find((el) => el.textContent === name)!.click());
  await settle();
};
const show = async (first: Suggestion) => {
  answer = () => Response.json(first);
  await act(() => render(<Review siteId="s" id="ch_1" collections={[]} />, host));
  await settle();
};

beforeEach(() => {
  document.body.append(host);
  globalThis.__gesso!.permissions = ['edit', 'publish', 'comment'];
  asked = [];
  // Every card is in sight.
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private seen: (entries: { isIntersecting: boolean }[]) => void) {}
    observe() { this.seen([{ isIntersecting: true }]); }
    disconnect() {}
  });
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url}`, init?.body ? JSON.parse(init.body as string) : undefined]);
    if (url.includes('/of/')) return Response.json({ before: page('€4'), after: page('€5'), fields: null, refs: [], media: [], revision: 3 });
    return answer();
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('says who asked and where it leads before anything else, and asks nobody for the picture', async () => {
  await show(suggestion());
  await vi.waitFor(() => expect(host.textContent).toContain('With the suggestion'));
  const text = host.textContent!;
  expect(host.querySelector('h1')!.textContent).toBe('New prices');
  const order = ['Suggested by Claude', 'You asked for this in Claude.', 'Nothing has changed on your site yet.', 'https://pics.test/a.png?w=draft', '/prices', 'Now', 'With the suggestion'].map((part) => text.indexOf(part));
  expect(order.every((at, i) => at >= 0 && at > (order[i - 1] ?? -1))).toBe(true);
  expect(host.querySelector('img, iframe')).toBeNull();
  expect(asked.every(([url]) => url.startsWith('GET /api/editor/sites/s/changes/ch_1'))).toBe(true);
});

it('leaves the text of a person alone when all of it is kept', async () => {
  await show(suggestion());
  expect(host.textContent).toContain('Ana changed this after Claude had read it.');
  await press('Keep all');
  expect(asked.find(([url]) => url.startsWith('POST'))).toEqual(['POST /api/editor/sites/s/changes/ch_1/keep', { seen: 'v1', only: ['prices'], clashes: {} }]);
  await press('Use the text of Claude here');
  expect(asked.filter(([url]) => url.startsWith('POST')).at(-1)![1]).toEqual({ seen: 'v1', only: ['contact'], clashes: { contact: { replace: 3 } } });
});

it('shows what is there now when it moved, and keeps nothing', async () => {
  await show(suggestion());
  const next = suggestion({ seen: 'v2', note: 'Newer prices' });
  let first = true;
  answer = () => {
    if (!first) return Response.json(next);
    first = false;
    return Response.json({ error: 'moved', message: 'Claude changed this since.' }, { status: 409 });
  };
  await press('Keep all');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('Claude changed this since.');
  expect(host.querySelector('h1')!.textContent).toBe('Newer prices');
});

it('offers no decision to whoever may not decide, or once it has expired', async () => {
  await show(suggestion({ can: { decide: false, publish: false, reply: true, undo: false } }));
  expect(names().filter((name) => /Keep|Discard|Use the text/.test(name ?? ''))).toEqual([]);
  expect(names()).toContain('Reply to Claude');
  render(null, host);
  await show(suggestion({ state: 'expired', docs: [doc('prices', { status: 'undone' })], outside: [], can: { decide: false, publish: false, reply: false, undo: false } }));
  expect(host.textContent).toContain('This has expired');
  expect(names().filter((name) => /Keep|Discard|Reply/.test(name ?? ''))).toEqual([]);
});

it('says when it is gone, with a way to try again', async () => {
  answer = () => Response.json({ error: 'not_found', message: 'Not found.' }, { status: 404 });
  await act(() => render(<Review siteId="s" id="ch_1" collections={[]} />, host));
  await settle();
  expect(host.querySelector('[role=alert]')).not.toBeNull();
  expect(names()).toContain('Try again');
});

it('says that the menu is online at once, and that somebody lacks the right for the look', async () => {
  const menu = { kind: 'menu', name: '', before: [{ label: 'Home', to: '/' }], after: [{ label: 'Home', to: '/' }, { label: 'Shop', to: '/shop' }] };
  await show(suggestion({ docs: [doc('site', { kind: 'site', edited: false, parts: [menu], atOnce: 'online' })], outside: [] }));
  expect(host.textContent).toContain('Visitors see this as soon as you keep it.');
  expect(host.querySelector('ins')!.textContent).toContain('Shop');
  render(null, host);
  await show(suggestion({ docs: [doc('site', { kind: 'site', edited: false, parts: [menu], atOnce: 'online', lacks: 'design' })], outside: [] }));
  expect(host.textContent).toContain('Only people who may change the design can keep this.');
  expect(names().filter((name) => name?.startsWith('Keep'))).toEqual([]);
  expect(names()).toContain('Discard');
});

it('asks which title stays when a person wrote another one', async () => {
  const title = { kind: 'field', name: 'title', before: 'Prices', after: 'Our prices', now: 'All prices' };
  await show(suggestion({ docs: [doc('prices', { edited: false, parts: [title], since: 'Ana', rest: false })], outside: [] }));
  expect(host.textContent).toContain('All prices');
  await press('Use the text of Claude here');
  expect(asked.filter(([url]) => url.startsWith('POST')).at(-1)![1]).toEqual({ seen: 'v1', only: ['prices'], clashes: { prices: { replace: 3 } } });
});
