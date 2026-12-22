import { describe, expect, it, vi } from 'vitest';
import type { ContentApi, Item, ItemWrite } from './api';
import { changesTo, isAhead, saveItem } from './save';

const live = { slug: 'hello', data: { title: 'Hello', tags: ['a'] }, seo: {} };
const item: Item = {
  id: 'i', collection_id: 'c', slug: 'hello', data: { title: 'Hello', tags: ['a'] },
  status: 'published', updated_at: 1, revision: 4, live, seo: {},
};

/** A server that answers as if somebody else had already done `meanwhile`. */
function server(meanwhile: Partial<Item> = {}) {
  let stored: Item = { ...item, ...meanwhile };
  const calls: unknown[] = [];
  const api = {
    async patchItem(_: string, { set, unset, slug, ...rest }: ItemWrite) {
      calls.push(['patch', { set, unset, slug, base: rest.base, accept: rest.accept }]);
      const data = { ...stored.data, ...set };
      for (const key of unset ?? []) delete data[key];
      stored = { ...stored, slug: slug ?? stored.slug, data, revision: stored.revision + 1 };
      return stored;
    },
    async publishItem(_: string, revision: number) {
      calls.push(['publish', revision]);
      stored = { ...stored, status: 'published', live: { slug: stored.slug, data: stored.data, seo: {} } };
    },
    async unpublishItem() {
      calls.push(['unpublish']);
      stored = { ...stored, status: 'draft', live: null };
    },
    getItem: async () => stored,
  } as unknown as ContentApi;
  const to = {
    saved: vi.fn(),
    live: async (kind: string, _: unknown, run: (api: ContentApi) => Promise<void>) => {
      calls.push(kind);
      await run(api);
      return true;
    },
  };
  return { api, calls, to };
}
const draft = (data: Item['data'], status = item.status) => ({ slug: 'hello', data: { ...item.data, ...data }, status });

describe('saving an item', () => {
  it('sends only the fields that changed', () => {
    expect(changesTo(item, draft({}))).toBeNull();
    expect(changesTo(item, { slug: 'hi', data: { title: 'Hi', tags: null } })).toEqual({
      slug: 'hi', set: { title: 'Hi' }, unset: ['tags'],
    });
    expect(changesTo(item, draft({ tags: ['a', 'b'] }))).toEqual({ set: { tags: ['a', 'b'] } });
  });

  it('publishes a change of an item that is online', async () => {
    const { api, calls, to } = server();
    const saved = await saveItem(api, item, draft({ title: 'Hi' }), to);
    expect(calls).toEqual([
      ['patch', { set: { title: 'Hi' }, unset: undefined, slug: undefined, base: 4, accept: undefined }],
      'item.update',
      ['publish', 5],
    ]);
    expect(isAhead(saved.item)).toBe(false);
  });

  it('keeps the draft when the change of the site is not made', async () => {
    const { api, calls, to } = server();
    const saved = await saveItem(api, item, draft({ title: 'Hi' }), { ...to, live: async () => undefined });
    expect(calls).toHaveLength(1);
    expect(isAhead(saved.item)).toBe(true);
    expect(to.saved).toHaveBeenCalledWith(saved.item);
  });

  it('never puts an item back online that somebody took down', async () => {
    const { api, calls, to } = server({ status: 'draft', live: null });
    const saved = await saveItem(api, item, draft({ title: 'Hi' }), to);
    expect(saved.offline).toBe(true);
    expect(calls).toHaveLength(1);
  });

  it('takes an item down or puts it online when that is chosen', async () => {
    const down = server();
    expect((await saveItem(down.api, item, draft({}, 'draft'), down.to)).item.status).toBe('draft');
    expect(down.calls).toEqual(['item.unpublish', ['unpublish']]);
    const off: Item = { ...item, status: 'draft', live: null };
    const up = server(off);
    expect((await saveItem(up.api, off, draft({}, 'published'), up.to)).item.status).toBe('published');
    expect(up.calls).toEqual(['item.update', ['publish', 4]]);
  });

  it('leaves edits that wait for publishing alone when only the draft is changed', async () => {
    const { api, calls, to } = server();
    await saveItem(api, item, draft({ title: 'Hi' }), to, { draftOnly: true });
    expect(calls).toHaveLength(1);
  });

  it('replaces what others changed only when asked to', async () => {
    const { api, calls, to } = server();
    await saveItem(api, item, draft({ title: 'Hi' }), to, { accept: 9, draftOnly: true });
    expect(calls).toMatchObject([['patch', { accept: 9 }]]);
  });
});
