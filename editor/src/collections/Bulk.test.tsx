// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { BulkBar, changeOf } from './Bulk';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

it('adds to a field that holds several values, and says what a replacement loses', async () => {
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (_: string, init: RequestInit) => {
    sent.push(JSON.parse(init.body as string));
    return Response.json({ done: 2, failed: 0, results: [] });
  });
  const field = (key: string, name: string, options = {}) => ({ id: key, key, name, type: 'select', required: false, help: '', options: { options: [{ value: 'Slow', label: 'Slow' }], ...options } });
  const props = {
    collection: { id: 'c', name: 'Posts', singular_name: 'Post', fields: [field('tags', 'Tags', { multiple: true }), field('topic', 'Topic')] },
    siteId: 's', actions: ['set'], selection: { all: false, ids: new Set(['a', 'b']) }, total: 5, source: { names: { refs: new Map(), media: new Map() } }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0];
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<BulkBar {...props} />, host));
  await act(() => host.querySelector<HTMLElement>('button')!.click());
  const choose = (value: string, at = 0) => act(() => {
    const select = host.querySelectorAll('select')[at];
    select.value = value;
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await choose('topic');
  expect(host.querySelectorAll('select'), 'one value can only become another one').toHaveLength(2);
  await choose('tags');
  expect(host.querySelectorAll('select')[1].value).toBe('add');
  const go = () => host.querySelector<HTMLButtonElement>('.confirm-actions button:last-child')!;
  expect(go().disabled, 'nothing to add yet').toBe(true);
  await choose('set', 1);
  expect(host.textContent).toContain('Tags is emptied in the drafts of 2 posts.');
  await act(() => host.querySelector<HTMLElement>('[type=checkbox]')!.click());
  expect(host.textContent).toContain('The drafts of 2 posts lose what they have in Tags now.');
  await choose('add', 1);
  expect(host.textContent).not.toContain('lose');
  await act(async () => go().click());
  await vi.waitFor(() => expect(sent).toEqual([{ action: 'set', ids: ['a', 'b'], add: { tags: ['Slow'] } }]));
  vi.unstubAllGlobals();
});

it('never empties a field unless it is to be replaced', () => {
  expect(changeOf('add', 'tags', undefined)).toBeUndefined();
  expect(changeOf('remove', 'tags', [])).toBeUndefined();
  expect(changeOf('set', 'tags', [])).toEqual({ unset: ['tags'] });
  expect(changeOf('remove', 'tags', ['a'])).toEqual({ remove: { tags: ['a'] } });
});

it('asks about the drafts that many posts name, like for one post', async () => {
  const sent: [string, Record<string, unknown>][] = [];
  const craft = { id: 'craft', title: 'Craft', kind: 'item', collection: 'Tags', suggested: true, ready: true, findings: [] };
  const home = { id: 'home', title: 'Home', kind: 'page', path: '/', suggested: true, ready: true, findings: [] };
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
  expect(sent).toEqual([['/api/editor/collections/c/items/drafts', { ids: ['a', 'b'], known: [] }]]);
  await act(async () => button('Publish all 4').click());
  await vi.waitFor(() => expect(host.textContent).toContain('2 published, with 1 more draft. 1 could not be.'));
  expect(sent[1][1]).toEqual({ action: 'publish', ids: ['a', 'b'], with: ['craft', 'home'] });
  expect(host.querySelector('.referrers a')!.getAttribute('href')).toBe('?page=home');
  expect(host.querySelector('.referrers')!.textContent).toContain('It has no title.');
  vi.unstubAllGlobals();
});
