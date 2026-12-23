// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { BulkBar } from './Bulk';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

it('asks about the drafts that many posts name, like for one post', async () => {
  const sent: [string, Record<string, unknown>][] = [];
  const craft = { id: 'craft', title: 'Craft', kind: 'item', collection: 'Tags', suggested: true };
  const home = { id: 'home', title: 'Home', kind: 'page', path: '/', suggested: true };
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    sent.push([url, JSON.parse(init.body as string)]);
    const ok = { ok: true }, no = { ok: false, error: { message: 'It has no title.' } };
    const body = url.endsWith('/drafts') ? { drafts: [craft, home] }
      : { done: 2, failed: 0, results: [{ id: 'a', ...ok }, { id: 'b', ...ok }], with: [{ id: 'craft', ...ok }, { id: 'home', ...no }] };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  });
  const host = document.body.appendChild(document.createElement('div'));
  const collection = { id: 'c', name: 'Posts', singular_name: 'Post', fields: [] };
  const button = (text: string) => [...host.querySelectorAll('button')].filter((b) => b.textContent === text).at(-1)!;
  act(() => render(<BulkBar {...({
    collection, siteId: 's', actions: ['publish'], selection: { all: false, ids: new Set(['a', 'b']) }, total: 2,
    source: { total: 0, row: () => undefined }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0])} />, host));
  await act(async () => button('Publish').click());
  await vi.waitFor(() => expect(button('Publish all 4')).toBeTruthy());
  expect(sent).toEqual([['/api/editor/collections/c/items/drafts', { ids: ['a', 'b'] }]]);
  await act(async () => button('Publish all 4').click());
  await vi.waitFor(() => expect(host.textContent).toContain('2 published, with 1 more draft. 1 could not be.'));
  expect(sent[1][1]).toEqual({ action: 'publish', ids: ['a', 'b'], with: ['craft', 'home'] });
  expect(host.querySelector('.referrers a')!.getAttribute('href')).toBe('?page=home');
  expect(host.querySelector('.referrers')!.textContent).toContain('It has no title.');
});
