// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { BulkBar, changeOf } from './Bulk';

Object.assign(HTMLDialogElement.prototype, { showModal() {}, close() {} });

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
  const choose = (key: string) => act(() => {
    const select = host.querySelector('select')!;
    select.value = key;
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await choose('topic');
  expect(host.querySelector('[type=radio]'), 'one value can only be another one').toBeNull();
  await choose('tags');
  const how = [...host.querySelectorAll<HTMLInputElement>('[type=radio]')];
  expect(how.map((input) => input.checked)).toEqual([true, false, false]);
  const go = () => host.querySelector<HTMLButtonElement>('.confirm-actions button:last-child')!;
  expect(go().disabled, 'nothing to add yet').toBe(true);
  await act(() => how[2].click());
  expect(host.textContent).toContain('Tags is emptied in the drafts of 2 posts.');
  await act(() => host.querySelector<HTMLElement>('[type=checkbox]')!.click());
  expect(host.textContent).toContain('This replaces whatever the drafts of 2 posts have in Tags now.');
  await act(() => how[0].click());
  expect(host.textContent).toContain('get this beside what they have in Tags');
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
