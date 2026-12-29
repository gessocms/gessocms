// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import '../state';
import { Home } from './Home';

// Something on this screen that somebody decides about.
vi.mock('./WaitingList', () => ({
  WaitingList: ({ changed }: { changed: () => void }) => <button class="decide" onClick={changed} />,
  OpenComments: () => null,
}));

const host = document.createElement('div');
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('names no page as a draft that was put online on the same screen', async () => {
  globalThis.__gesso!.permissions = ['edit'];
  document.body.append(host);
  const work = (id: string, standing: object) => ({ kind: 'page', id, collectionId: null, title: id, at: Date.now(), standing });
  const draft = { public: false, pending: 'changes', goesLiveAt: null, review: null, unreadBy: null };
  const all = Array.from({ length: 7 }, (_, at) => work(`Page ${at}`, draft));
  let online = false;
  vi.stubGlobal('fetch', async (url: string) => {
    const drafts = online ? all.slice(1) : all;
    return Response.json(url.endsWith('?all=true') ? { drafts, next: [] } : url.endsWith('/home') ? { drafts: drafts.slice(0, 6), next: [] } : { enabled: false, days: [] });
  });
  const reload = vi.fn();
  const desk = { url: '/', homeWaits: false, comments: 0, waiting: [{ kind: 'review' }], more: 0, messages: { forms: 0, unread: 0 } };
  const state = { desk, failed: false, reload } as unknown as Parameters<typeof Home>[0]['state'];
  await act(() => render(<Home siteId="s" collections={[]} state={state} asked={null} newPage={() => {}} />, host));
  const rows = () => [...host.querySelectorAll('[aria-labelledby=home-drafts] li a')].map((row) => row.textContent);
  const decide = () => act(() => host.querySelector<HTMLElement>('.decide')!.click());
  await vi.waitFor(() => expect(rows()).toHaveLength(6));
  online = true;
  await decide();
  await vi.waitFor(() => expect(rows()[0]).toBe('Page 1'));
  expect(reload).toHaveBeenCalled();
  // The same after somebody has asked for all of them.
  online = false;
  await decide();
  await vi.waitFor(() => expect(rows()[0]).toBe('Page 0'));
  await act(() => host.querySelector<HTMLElement>('[aria-labelledby=home-drafts] header button')!.click());
  await vi.waitFor(() => expect(rows()).toHaveLength(7));
  online = true;
  await decide();
  await vi.waitFor(() => expect(rows()).toEqual(all.slice(1).map(({ title }) => title)));
});

it('says in which language each of two pages with one title is', async () => {
  globalThis.__gesso!.permissions = ['edit'];
  document.body.append(host);
  const standing = { public: false, pending: 'changes', goesLiveAt: null, review: null, unreadBy: null };
  const work = (language: string) => ({ kind: 'page', id: language, collectionId: null, title: 'Maple Flowers', at: Date.now(), standing, language });
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/home') ? { drafts: [work('English'), work('Español')], next: [] } : { enabled: false, days: [] }));
  const desk = { url: '/', homeWaits: false, comments: 0, waiting: [], more: 0, messages: { forms: 0, unread: 0 } };
  const state = { desk, failed: false, reload: () => {} } as unknown as Parameters<typeof Home>[0]['state'];
  await act(() => render(<Home siteId="s" collections={[]} state={state} asked={null} newPage={() => {}} />, host));
  const notes = () => [...host.querySelectorAll('.rows li p')].map((note) => note.textContent!.split(' · ')[1]);
  await vi.waitFor(() => expect(notes()).toEqual(['English', 'Español']));
});

it('tells whoever looks after the site that new work is in no backup, and nothing while all is well', async () => {
  globalThis.__gesso!.permissions = ['edit', 'manageSettings'];
  document.body.append(host);
  let backup: object | undefined;
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/home') ? { drafts: [], next: [], backup } : url.endsWith('/sites') ? { sites: [{ timeZone: 'UTC', effectiveUrl: null }] } : { enabled: false, days: [] }));
  const desk = { url: '/', homeWaits: false, comments: 0, waiting: [], more: 0, messages: { forms: 0, unread: 0 } };
  const state = { desk, failed: false, reload: () => {} } as unknown as Parameters<typeof Home>[0]['state'];
  const show = () => act(() => render(<Home key={JSON.stringify(backup ?? '')} siteId="s" collections={[]} state={state} asked={null} newPage={() => {}} />, host));
  await show();
  await vi.waitFor(() => expect(host.textContent).toContain('appears here'));
  expect(host.textContent).not.toContain('backup');
  backup = { problem: 'space', lastAt: null };
  await show();
  await vi.waitFor(() => expect(host.textContent).toContain('the disk of the server is nearly full. There is no backup of this site on this server.'));
  expect([...host.querySelectorAll('a')].map((a) => a.getAttribute('href'))).toContain('?tab=Backups');
});

it('leads from a site that only this computer opens to the ways online', async () => {
  globalThis.__gesso!.permissions = ['edit', 'manageSettings'];
  document.body.append(host);
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/home') ? { drafts: [], next: [] } : url.endsWith('/sites') ? { sites: [{ timeZone: 'UTC', effectiveUrl: null }] } : { enabled: false, days: [] }));
  const show = async (onlyHere?: boolean) => {
    const desk = { url: '/', homeWaits: false, onlyHere, comments: 0, waiting: [], more: 0, messages: { forms: 0, unread: 0 } };
    const state = { desk, failed: false, reload: () => {} } as unknown as Parameters<typeof Home>[0]['state'];
    await act(() => render(<Home key={String(onlyHere)} siteId="s" collections={[]} state={state} asked={null} newPage={() => {}} />, host));
    await vi.waitFor(() => expect(host.textContent).toContain('Add the web address'));
  };
  await show(true);
  expect(host.querySelector('.home-ask button')?.textContent).toBe('Put your site on the internet');
  await show();
  expect(host.querySelector('.home-ask button')).toBeNull();
});
