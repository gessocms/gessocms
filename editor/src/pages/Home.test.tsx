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
