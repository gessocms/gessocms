// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { NEW } from '../state/standing';
import { Languages } from '../languages/Languages';
import { PageList } from './PageList';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
HTMLElement.prototype.togglePopover ??= function (this: HTMLElement) {
  this.dispatchEvent(Object.assign(new Event('toggle'), { newState: 'open' }));
  return true;
};
HTMLElement.prototype.hidePopover ??= () => {};
window.scrollTo = () => {};
globalThis.IntersectionObserver ??= class { observe() {} disconnect() {} unobserve() {} } as never;

const host = document.createElement('div');
const card = (id: string) => ({ id, name: 'Page ' + id, slug: id, standing: NEW, updatedAt: 1, live: null });
const draft = (id: string, more = {}) => ({ id, title: 'Page ' + id, kind: 'page', path: `/${id}/`, seen: id + '1', suggested: true, ready: true, findings: [], plan: null, settled: false, ...more });
let sent: [string, Record<string, unknown>][] = [];
let told: object;
let went: object;

beforeEach(() => {
  sent = [];
  history.replaceState(null, '', '/editor/');
  globalThis.__gesso!.permissions = ['edit', 'publish', 'delete'];
  document.body.append(host);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) : undefined;
    if (body) sent.push([url, body]);
    if (url.includes('dashboard/pages')) {
      const offset = Number(new URL(url, 'http://x').searchParams.get('offset'));
      return Response.json({ pages: offset ? [card('c')] : [card('a'), card('b')], more: !offset });
    }
    if (url.endsWith('/pages/drafts')) return Response.json(told);
    if (url.endsWith('/pages/bulk')) return Response.json(went);
    if (url.endsWith('/languages/es/drafts')) return Response.json({ pages: [{ id: 'a', title: 'Page a', state: 'done' }, { id: 'b', title: 'Page b', state: 'missing' }], more: false });
    if (url.includes('/languages/es')) return Response.json({ rows: [{ kind: 'page', id: 'x', title: 'About', path: '/about/', own: null, state: 'missing', texts: 1, missing: 1, outdated: 0, layout: false }], next: null });
    if (url.endsWith('/sites')) return Response.json({ sites: [{ id: 's', languages: [{ lang: 'en', name: 'English', folder: '' }, { lang: 'es', name: 'Español', folder: 'es' }] }] });
    return Response.json({ collections: [] });
  });
});
afterEach(() => {
  render(null, host);
  document.querySelectorAll('dialog').forEach((one) => one.remove());
  host.remove();
  vi.unstubAllGlobals();
  localStorage.clear();
});
const button = (name: string | RegExp) => [...document.querySelectorAll('button')].find((one) => (typeof name === 'string' ? one.textContent === name : name.test(one.textContent!)))!;
const click = (at: HTMLElement) => act(async () => at.click());
const box = (name: string) => [...document.querySelectorAll<HTMLInputElement>('dialog input[type=checkbox]'), ...document.querySelectorAll<HTMLInputElement>('.card-pick input')].find((one) => (one.getAttribute('aria-label') ?? one.closest('label')?.textContent ?? '').includes(name))!;

it('publishes the chosen pages of several screens, each with what was said about it', async () => {
  told = { chosen: [draft('a'), draft('c', { findings: [{ code: 'x', level: 'stop', title: '', message: 'It has no title.' }] })], drafts: [draft('d')], languages: null };
  went = { done: 1, failed: 0, results: [{ id: 'a', ok: true }], with: [{ id: 'd', ok: true }] };
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(button('Choose several')).toBeTruthy());
  // Until somebody asks for it, there is no box on a page.
  expect(box('Choose Page a')).toBeUndefined();
  await click(button('Choose several'));
  await vi.waitFor(() => expect(box('Choose Page a')).toBeTruthy());
  expect(host.textContent).toContain('Choose pages above');
  await click(box('Choose Page a'));
  await click(button('Next'));
  await vi.waitFor(() => expect(box('Choose Page c')).toBeTruthy());
  await click(box('Choose Page c'));
  expect(host.textContent).toContain('2 pages chosen');
  await click(button('Publish'));
  await vi.waitFor(() => expect(document.body.textContent).toContain('It has no title.'));
  expect(sent[0]).toEqual(['/api/editor/sites/s/pages/drafts', { ids: ['a', 'c'], known: [] }]);
  // What the server would refuse waits, and what visitors would miss goes along.
  expect([box('Page a').checked, box('Page c').checked, box('Page d').checked]).toEqual([true, false, true]);
  expect(box('Links to the other languages')).toBeUndefined();
  await click(button('Publish 2'));
  await vi.waitFor(() => expect(document.body.textContent).toContain('1 page is online. 1 more draft went online with it.'));
  expect(sent[1]).toEqual(['/api/editor/sites/s/pages/bulk', { action: 'publish', ids: ['a'], seen: { a: 'a1' }, with: [{ id: 'd', seen: 'd1' }] }]);
  await click(button('Close'));
  await vi.waitFor(() => expect(button('Choose several')).toBeTruthy());
});

it('says what did not go online, and why', async () => {
  told = { chosen: [draft('a'), draft('b')], drafts: [], languages: null };
  went = { done: 1, failed: 1, results: [{ id: 'a', ok: true }, { id: 'b', ok: false, error: { message: 'The draft has changed.' } }], with: [] };
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(button('Choose several')).toBeTruthy());
  await click(button('Choose several'));
  await vi.waitFor(() => expect(box('Choose Page a')).toBeTruthy());
  await click(box('Choose Page a'));
  await click(box('Choose Page b'));
  await click(button('Publish'));
  await vi.waitFor(() => expect(button('Publish 2')).toBeTruthy());
  await click(button('Publish 2'));
  await vi.waitFor(() => expect(document.body.textContent).toContain('1 stayed as it was:'));
  expect(document.querySelector('.many-left')!.textContent).toBe('Page b The draft has changed.');
});

it('names the chosen pages that are not in the list, and says why', async () => {
  told = { chosen: [draft('a'), draft('b', { settled: true, public: true })], drafts: [], languages: null };
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(button('Choose several')).toBeTruthy());
  await click(button('Choose several'));
  await vi.waitFor(() => expect(box('Choose Page a')).toBeTruthy());
  await click(box('Choose Page a'));
  await click(box('Choose Page b'));
  await click(button('Publish'));
  await vi.waitFor(() => expect(button('Publish 1')).toBeTruthy());
  expect(document.querySelector('.many-apart')!.textContent).toBe('Not in this list, because visitors already see the newest version: Page b.');
  await click(button('Cancel'));
  await click(button('More'));
  await click(button('Unpublish'));
  await vi.waitFor(() => expect(document.querySelector('.many-apart')?.textContent).toBe('Not in this list, because it is not online: Page a.'));
});

it('goes on with the pages that the server did not get to in time', async () => {
  told = { chosen: [draft('a'), draft('b')], drafts: [], languages: null };
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(button('Choose several')).toBeTruthy());
  await click(button('Choose several'));
  await vi.waitFor(() => expect(box('Choose Page a')).toBeTruthy());
  await click(box('Choose Page a'));
  await click(box('Choose Page b'));
  await click(button('Publish'));
  await vi.waitFor(() => expect(button('Publish 2')).toBeTruthy());
  const one = (id: string, more: boolean) => ({ done: 1, failed: 0, results: [{ id, ok: true }], with: [], more });
  const answers = [one('a', true), one('b', false)];
  went = { toJSON: () => answers.shift() };
  await click(button('Publish 2'));
  await vi.waitFor(() => expect(document.body.textContent).toContain('2 pages are online.'));
  expect(sent.slice(1).map(([, body]) => body.ids)).toEqual([['a', 'b'], ['b']]);
});

it('offers nothing to whoever may only write', async () => {
  globalThis.__gesso!.permissions = ['edit'];
  await act(() => render(<PageList siteId="s" newPage={() => {}} />, host));
  await vi.waitFor(() => expect(host.textContent).toContain('Page a'));
  expect(button('Choose several')).toBeUndefined();
});

it('publishes all translated pages, and leads to them from the header', async () => {
  told = { chosen: [draft('a'), draft('b')], drafts: [], languages: false };
  went = { done: 1, failed: 0, results: [{ id: 'a', ok: true }], with: [] };
  await act(() => render(<Languages siteId="s" />, host));
  await vi.waitFor(() => expect(button('Publish all translated pages')).toBeTruthy());
  await click(button('Publish all translated pages'));
  await vi.waitFor(() => expect(box('Links to the other languages')).toBeTruthy());
  // Half of a page in another language is worse than none.
  expect(box('Page b').checked).toBe(false);
  expect(document.body.textContent).toContain('Some of its texts are not translated yet.');
  expect(box('Links to the other languages').checked).toBe(true);
  await click(button('Publish 1'));
  await vi.waitFor(() => expect(document.body.textContent).toContain('1 page is online.'));
  expect(sent[1][1]).toEqual({ action: 'publish', ids: ['a'], seen: { a: 'a1' }, languages: true });
});
