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
  const craft = { id: 'craft', seen: 'c1', title: 'Craft', kind: 'item', collection: 'Tags', suggested: true, ready: true, findings: [] };
  const home = { id: 'home', seen: 'h1', title: 'Home', kind: 'page', path: '/', suggested: true, ready: true, findings: [] };
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    sent.push([url, JSON.parse(init.body as string)]);
    const ok = { ok: true }, no = { ok: false, error: { message: 'It has no title.' } };
    const body = url.endsWith('/drafts') ? { drafts: [craft, home], chosen: [
      { id: 'a', title: 'A', seen: 'a1', waiting: [{ name: 'Ben', agent: false, edits: 2, at: 1 }], plan: null, review: false },
      { id: 'b', title: 'B', seen: 'b1', waiting: [], plan: null, review: false },
    ] }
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
  expect(host.textContent).toContain('In 1 of them others have changed something: Ben.');
  await act(async () => button('Publish all 4').click());
  await vi.waitFor(() => expect(host.textContent).toContain('2 published, with 1 more draft. 1 could not be.'));
  expect(sent[1][1]).toEqual({ action: 'publish', ids: ['a', 'b'], seen: { a: 'a1', b: 'b1' }, with: [{ id: 'craft', seen: 'c1' }, { id: 'home', seen: 'h1' }] });
  expect(host.querySelector('.referrers a')!.getAttribute('href')).toBe('?page=home');
  expect(host.querySelector('.referrers')!.textContent).toContain('It has no title.');
  vi.unstubAllGlobals();
});

it('names the plans that end before it takes anything off the site', async () => {
  const sent: [string, Record<string, unknown>][] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (!init?.body) return Response.json({ sites: [{ timeZone: 'UTC' }] });
    sent.push([url, JSON.parse(init.body as string)]);
    return Response.json(url.endsWith('/drafts') ? { drafts: [], chosen: [
      { id: 'a', title: 'A', seen: 'a1', waiting: [], plan: { publishAt: '2099-05-07T07:00:00Z', by: 'Ben', you: false, current: true }, review: false },
      { id: 'b', title: 'B', seen: 'b1', waiting: [], plan: null, review: false },
    ] } : { done: 2, failed: 0, results: [{ id: 'a', ok: true }, { id: 'b', ok: true }] });
  });
  const host = document.body.appendChild(document.createElement('div'));
  const button = (text: string) => [...host.querySelectorAll('button')].filter((b) => b.textContent === text).at(-1)!;
  act(() => render(<BulkBar {...({
    collection: { id: 'c', name: 'Posts', singular_name: 'Post', fields: [] }, siteId: 's', actions: ['unpublish'],
    selection: { all: false, ids: new Set(['a', 'b']) }, total: 2, source: { total: 0, row: () => undefined }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0])} />, host));
  await act(async () => button('Unpublish').click());
  await vi.waitFor(() => expect(host.textContent).toContain('1 is planned for a date. That plan ends.'));
  await act(async () => button('Unpublish').click());
  await vi.waitFor(() => expect(sent.at(-1)![1]).toEqual({ action: 'unpublish', ids: ['a', 'b'], plans: { a: '2099-05-07T07:00:00Z' } }));
  vi.unstubAllGlobals();
});

it('sends the rest again when the server answered in time, and says when no answer came', async () => {
  const sent: Record<string, unknown>[] = [];
  const answers = [
    { done: 0, failed: 0, results: [], with: [{ id: 'd', ok: true }], more: true },
    { done: 1, failed: 1, results: [{ id: 'a', ok: true }, { id: 'b', ok: false, error: { message: 'It has no title.' } }], with: [], more: true },
  ];
  const draft = (id: string) => ({ id, seen: id + '1', title: id, kind: 'item', suggested: true, ready: true, findings: [] });
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url.endsWith('/drafts')) return Response.json({ drafts: [draft('d'), draft('e')], chosen: ['a', 'b', 'c', 'f'].map((id) => ({ id, title: id, seen: id + '1', waiting: [], plan: null, review: false })) });
    sent.push(JSON.parse(init!.body as string));
    const next = answers.shift();
    return next ? Response.json(next) : new Response(null, { status: 408 });
  });
  const host = document.body.appendChild(document.createElement('div'));
  const button = (text: string) => [...host.querySelectorAll('button')].filter((b) => b.textContent === text).at(-1)!;
  act(() => render(<BulkBar {...({
    collection: { id: 'c', name: 'Posts', singular_name: 'Post', fields: [] }, siteId: 's', actions: ['publish'],
    selection: { all: false, ids: new Set(['a', 'b', 'c', 'f']) }, total: 4, source: { total: 0, row: () => undefined }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0])} />, host));
  await act(async () => button('Publish').click());
  await vi.waitFor(() => expect(button('Publish all 6')).toBeTruthy());
  await act(async () => button('Publish all 6').click());
  await vi.waitFor(() => expect(host.textContent).toContain('1 published, with 1 more draft. 1 could not be.'));
  const asked = (ids: string[], also: string[]) => ({ action: 'publish', ids, seen: Object.fromEntries(ids.map((id) => [id, id + '1'])), ...(also.length ? { with: also.map((id) => ({ id, seen: id + '1' })) } : {}) });
  expect(sent).toEqual([asked(['a', 'b', 'c', 'f'], ['d', 'e']), asked(['a', 'b', 'c', 'f'], ['e']), asked(['c', 'f'], ['e'])]);
  // Two posts and a draft: nobody can say what became of them.
  expect(host.querySelector('[role=alert]')!.textContent).toBe('No answer came for the last 3, and some of them may be done. The list shows how they are now.');
  expect(host.textContent).not.toContain('left as they were');
  vi.unstubAllGlobals();
});

it('says what is still as the example has it before all of it goes online', async () => {
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (!init?.body) return Response.json({ sites: [{ timeZone: 'UTC' }] });
    return Response.json(url.endsWith('/drafts') ? { drafts: [], chosen: [
      { id: 'a', title: 'Austin', seen: 'a1', waiting: [], plan: null, review: false, sample: true },
      { id: 'b', title: 'Reno', seen: 'b1', waiting: [], plan: null, review: false, sample: false },
    ] } : { done: 2, failed: 0, results: [] });
  });
  const host = document.body.appendChild(document.createElement('div'));
  act(() => render(<BulkBar {...({
    collection: { id: 'c', name: 'Shops', singular_name: 'Shop', fields: [] }, siteId: 's', actions: ['publish'],
    selection: { all: false, ids: new Set(['a', 'b']) }, total: 2, source: { total: 0, row: () => undefined }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0])} />, host));
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Publish')!.click());
  await vi.waitFor(() => expect(host.textContent).toContain('1 still is as the example has it, and nobody has changed it.'));
  expect(host.textContent).toContain('Austin');
  vi.unstubAllGlobals();
});

it('puts the posts that are ticked into a release, and names those that stay out', async () => {
  const sent: [string, unknown][] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.body) sent.push([url.replace(/^\/api\/editor/, ''), JSON.parse(init.body as string)]);
    if (url.endsWith('/entries')) return Response.json({ entries: [], left: ['Visitors see “B” as it is already.'] });
    if (url.endsWith('/releases') && init?.body) return Response.json({ id: 'r1', name: 'Spring' });
    return Response.json({ releases: [], sites: [{ timeZone: 'UTC' }] });
  });
  const host = document.body.appendChild(document.createElement('div'));
  act(() => render(<BulkBar {...({
    collection: { id: 'c', name: 'Posts', singular_name: 'Post', fields: [] }, siteId: 's', actions: ['release'],
    selection: { all: false, ids: new Set(['a', 'b']) }, total: 2, source: { total: 0, row: () => undefined }, clear() {}, done() {},
  } as unknown as Parameters<typeof BulkBar>[0])} />, host));
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Put in a release')!.click());
  const dialog = () => document.querySelector<HTMLElement>('.later-dialog')!;
  await vi.waitFor(() => expect(dialog().querySelector('input')).toBeTruthy());
  const name = dialog().querySelector('input')!;
  await act(async () => {
    name.value = 'Spring';
    name.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await act(async () => dialog().querySelector<HTMLButtonElement>('[type=submit]')!.click());
  await vi.waitFor(() => expect(dialog().textContent).toContain('One is in Spring now.'));
  expect(dialog().textContent).toContain('Visitors see “B” as it is already.');
  expect(sent).toEqual([['/sites/s/releases', { name: 'Spring' }], ['/releases/r1/entries', { ticked: ['a', 'b'] }]]);
  vi.unstubAllGlobals();
});
