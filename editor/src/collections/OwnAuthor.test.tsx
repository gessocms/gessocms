// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { beforeEach, expect, it, vi } from 'vitest';
import '../state';
import type { Choice, Collection, Field } from './model';
import { begins } from './own';
import { OwnAuthor } from './OwnAuthor';

const author = { id: 'f', key: 'author', name: 'Author', type: 'ref', options: { collection: 'authors' } } as unknown as Field;
const ana: Choice = { id: 'ana', collection_id: 'people', title: 'Ana', slug: 'ana', state: 'published' };
const bo: Choice = { ...ana, id: 'bo', title: 'Bo' };
const refs = new Map([['ana', ana], ['bo', bo]]);
let sent: [string, unknown][] = [];
let mine: Choice | null;

beforeEach(() => {
  sent = [];
  mine = null;
  globalThis.__gesso!.permissions = ['edit'];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method && init.method !== 'GET') sent.push([`${init.method} ${url.replace('/api/editor', '')}`, JSON.parse(String(init.body))]);
    if (url.endsWith('/own')) return Response.json({ name: 'Ana', fields: { author: { collection: 'people', item: mine } } });
    if (url.endsWith('/items')) return Response.json({ ...ana, id: 'new' });
    return Response.json({ collections: [{ id: 'people', slug: 'authors', title_field: 'name', fields: [{ id: 'n', key: 'name', type: 'text' }] }] });
  });
});

const field = async (value: string | undefined) => {
  const host = document.body.appendChild(document.createElement('div'));
  const pick = vi.fn();
  const draw = (now: string | undefined) => act(async () => render(<OwnAuthor siteId="s" collection="posts" field={author} value={now} refs={refs} pick={pick} />, host));
  await draw(value);
  await act(async () => {});
  return { host, pick, draw, press: () => act(async () => host.querySelector('button')!.click()) };
};

it('starts a new item with the author that stands for the account', async () => {
  const posts = { id: 'posts', fields: [author] } as unknown as Collection;
  expect(await begins(posts)).toEqual({});
  mine = ana;
  expect(await begins(posts)).toEqual({ start: { author: 'ana' }, refs: [ana] });
  // Without such a field nobody is asked.
  vi.stubGlobal('fetch', () => Promise.reject(new Error('asked')));
  expect(await begins({ id: 'x', fields: [{ ...author, key: 'related' }] } as unknown as Collection)).toEqual({});
  // It does not keep anybody from writing.
  expect(await begins(posts)).toEqual({});
});

it('adds whoever has no author yet', async () => {
  const { host, pick, press } = await field(undefined);
  await vi.waitFor(() => expect(host.textContent).toBe('Add yourself: Ana'));
  await press();
  await vi.waitFor(() => expect(sent).toEqual([['POST /collections/people/items', { data: { name: 'Ana' } }], ['PUT /collections/people/own', { item: 'new' }]]));
  expect(pick).toHaveBeenCalledWith(expect.objectContaining({ id: 'new', title: 'Ana' }));
});

it('offers to keep somebody else only right after they were chosen', async () => {
  mine = ana;
  const { host, draw } = await field('bo');
  expect(host.textContent).toBe('');
  await draw('ana');
  await act(async () => {});
  expect(host.textContent).toBe('');
  await draw(undefined);
  await vi.waitFor(() => expect(host.textContent).toBe('Choose yourself: Ana'));
  const other = await field('ana');
  await other.draw('bo');
  await act(async () => {});
  await vi.waitFor(() => expect(other.host.textContent).toBe('Always begin with Bo'));
  await other.press();
  await vi.waitFor(() => expect(sent).toEqual([['PUT /collections/people/own', { item: 'bo' }]]));
  await vi.waitFor(() => expect(other.host.textContent).toBe(''));
});
