// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '../state';
import { HIDDEN_POLL_MS, POLL_MS } from '../api/tabs';
import { beforeOf } from '../api/was';

// The server tells this tab what happens to the item.
vi.mock('../api/stream', () => ({ hears: () => true, hearDraft: () => () => {} }));

const host = document.body.appendChild(document.createElement('div'));
let user = 'u1';
let asked = 0;
let saved = 0;
const answer = (status: number, body: object) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

beforeEach(() => {
  vi.useFakeTimers();
  globalThis.__gesso!.user = 'u1';
  vi.stubGlobal('fetch', vi.fn(async (url: string) => {
    if (url.includes('/presence')) {
      asked++;
      return answer(200, { revision: 1, user, people: [], editedBy: null });
    }
    if (user !== 'u1') return answer(409, { error: 'other_account', message: 'This edit was made by someone else.' });
    saved++;
    return answer(200, { revision: 2 });
  }));
});
afterEach(() => {
  render(null, host);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('sends what waits soon after the person who wrote it is back', async () => {
  const { OpenItem, useItem } = await import('./desk');
  const doc = { id: 'i1', title: 'Hello', revision: 1, collection_id: 'c1', slug: 'hello', data: { title: 'Hello' }, seo: {}, standing: {} };
  const item = new OpenItem(doc as never, { id: 'c1', site_id: 's', title_field: 'title', fields: [] } as never, {});
  const Follow = () => { useItem(item); return null; };
  await act(() => render(<Follow />, host));
  await vi.advanceTimersByTimeAsync(10);
  expect(asked).toBe(1);

  // Somebody else signs in in this browser, and the next save says so.
  user = 'u2';
  item.queue.push([{ id: 'i1', prop: 'title', value: 'Hello again' }]);
  await vi.advanceTimersByTimeAsync(POLL_MS);
  expect(item.queue.problem?.reason).toBe('signin');
  expect(saved).toBe(0);

  user = 'u1';
  await vi.advanceTimersByTimeAsync(POLL_MS + 1000);
  expect(saved).toBe(1);

  // All is well again, so it is rarely asked.
  const before = asked;
  await vi.advanceTimersByTimeAsync(HIDDEN_POLL_MS - POLL_MS - 1000);
  expect(asked - before).toBeLessThanOrEqual(1);
});

describe('two people in one article', () => {
  const doc = (body: string, revision: number) => ({ id: 'i2', title: 'A', revision, collection_id: 'c1', slug: 'a', data: { title: 'A', body }, seo: {}, standing: {}, updated_at: 5 });
  let stored = doc('<p>One</p><p>Two</p>', 1);
  const open = async () => {
    const { OpenItem } = await import('./desk');
    const fields = [{ key: 'title', name: 'Title', type: 'text' }, { key: 'body', name: 'Text', type: 'richtext' }];
    return new OpenItem({ id: 'c1', site_id: 's', title_field: 'title', fields } as never, stored as never, {});
  };
  beforeEach(() => {
    stored = doc('<p>One</p><p>Two</p>', 1);
  });

  it('takes in the paragraph of the other one while the cursor is in the text', async () => {
    const item = await open();
    item.focus('body');
    // The server puts both together and says that there is more than this screen shows.
    vi.stubGlobal('fetch', vi.fn(async () => answer(200, { ...doc('<p>One by Ana</p><p>Two, mine</p>', 3), behind: true })));
    item.set('body', '<p>One</p><p>Two, mine</p>');
    await vi.advanceTimersByTimeAsync(1000);
    expect(item.content.data.body).toBe('<p>One by Ana</p><p>Two, mine</p>');
    expect(item.queue.base).toBe(3);
  });

  it('goes on writing on answers that leave the text out', async () => {
    stored = { ...stored, texts: 't1' } as never;
    const item = await open();
    item.focus('body');
    const asked: { url: string; body: { set: { body: string }; was: Record<string, never> } }[] = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      asked.push({ url, body: JSON.parse(String(init.body)) });
      const n = asked.length + 1;
      return answer(200, { ...doc('', n), data: { title: 'A' }, same: ['body'], texts: 't' + n });
    }));
    item.set('body', '<p>One</p><p>Two!</p>');
    await vi.advanceTimersByTimeAsync(1000);
    expect(item.doc.data.body).toBe('<p>One</p><p>Two!</p>');
    item.set('body', '<p>One</p><p>Two!!</p>');
    await vi.advanceTimersByTimeAsync(1000);
    expect(asked.map(({ url }) => url)).toEqual(['/api/editor/items/i2?have=t1', '/api/editor/items/i2?have=t2']);
    expect(beforeOf(asked[1]!.body.was.body as never, asked[1]!.body.set.body)).toBe('<p>One</p><p>Two!</p>');
    expect(item.content.data.body).toBe('<p>One</p><p>Two!!</p>');
    expect(item.note).toBe('');
  });

  it('says when somebody else kept their own words, and brings back what stood here', async () => {
    const item = await open();
    // It loads when it is first needed, and the clock of this test does not wait for that.
    await import('../api/lost');
    const asked: [string, unknown][] = [];
    let now = { ...doc('<p>One by Bea</p><p>Two</p>', 2), updated_at: 9 };
    vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
      if (init?.body) asked.push([url, JSON.parse(init.body as string)]);
      if (url.endsWith('/versions?limit=3')) return answer(200, { versions: [{ id: 'v1', created_by: 'u1', created_at: 8, decided_by: 'Bea' }] });
      if (url.endsWith('/restore')) now = { ...stored, revision: 3, updated_at: 10 } as never;
      return answer(200, now);
    }));
    await item.pull();
    expect(item.content.data.body).toBe('<p>One by Bea</p><p>Two</p>');
    await vi.waitFor(() => expect(item.lost).toBeDefined());
    (item.lost!.props as unknown as { bringBack: () => void }).bringBack();
    await vi.waitFor(() => expect(item.note).toBe('Your version is back. The other one is in the history.'));
    expect(asked).toEqual([['/api/editor/sites/s/items/i2/versions/v1/restore', expect.objectContaining({ base: 2, only: ['body'] })]]);
    expect(item.content.data.body).toBe('<p>One</p><p>Two</p>');
    expect(item.lost).toBeUndefined();
  });

  it('keeps a word that was typed meanwhile, and sends it as made on the older text', async () => {
    const item = await open();
    item.focus('body');
    const bodies: { set: { body: string }; was: Record<string, never>; base: number }[] = [];
    vi.stubGlobal('fetch', vi.fn(async (_: string, init: RequestInit) => {
      bodies.push(JSON.parse(String(init.body)));
      if (bodies.length === 1) item.set('body', '<p>One</p><p>Two, mine again</p>');
      return answer(200, { ...doc(bodies.length === 1 ? '<p>One by Ana</p><p>Two, mine</p>' : '<p>One by Ana</p><p>Two, mine again</p>', 2 + bodies.length), behind: true });
    }));
    item.set('body', '<p>One</p><p>Two, mine</p>');
    await vi.advanceTimersByTimeAsync(3000);
    expect(bodies).toHaveLength(2);
    expect(bodies[1]!.base).toBe(1);
    expect(beforeOf(bodies[1]!.was.body as never, bodies[1]!.set.body)).toBe('<p>One</p><p>Two, mine</p>');
    expect(item.content.data.body).toBe('<p>One by Ana</p><p>Two, mine again</p>');
  });

  it('asks only about the paragraph that both changed', async () => {
    const item = await open();
    const clash = {
      error: 'conflict', message: 'Ana changed this item.', by: { name: 'Ana', you: false }, revision: 4, overlaps: [{ node: 'i2', field: 'body', gone: false }],
      meetings: [{ node: 'i2', field: 'body', places: [{ ours: '<p>Mine</p>', theirs: '' }] }], item: doc('<p>Two</p>', 4),
    };
    vi.stubGlobal('fetch', vi.fn(async () => answer(409, clash)));
    item.set('body', '<p>Mine</p><p>Two</p>');
    await vi.advanceTimersByTimeAsync(1000);
    expect(item.sides()).toEqual([{ what: 'Text', mine: 'Mine', theirs: 'Taken out' }]);
  });
});

describe('opening an article', () => {
  const posts = { id: 'c1', site_id: 's', title_field: 'title', fields: [] };
  let paths: string[] = [];
  beforeEach(() => {
    paths = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      paths.push(url.replace('/api/editor', ''));
      if (url.endsWith('/sites/s/collections')) return answer(200, { collections: [posts] });
      if (url.endsWith('/collections/c1')) return answer(200, posts);
      const id = url.split('/').pop()!;
      return answer(200, { id, title: 'A', revision: 1, collection_id: 'c1', slug: 'a', data: { title: 'A' }, seo: {}, standing: {}, updated_at: 5 });
    }));
  });

  it('takes the collection from the list of the menu while the editor opens, and asks for it later', async () => {
    const { openItem } = await import('./desk');
    const { allCollections } = await import('./collectionList');
    const since = vi.spyOn(performance, 'now').mockReturnValue(300);
    void allCollections('s');
    expect((await openItem('early')).collection.id).toBe('c1');
    expect(paths).toEqual(['/sites/s/collections', '/items/early']);

    since.mockReturnValue(60_000);
    expect((await openItem('later')).collection.id).toBe('c1');
    expect(paths.slice(2)).toEqual(['/items/later', '/collections/c1']);
    since.mockRestore();
  });

  it('does not say that something changed when nothing was left to send', async () => {
    const { sweepItems } = await import('./desk');
    const { onCollections } = await import('./changed');
    const heard = vi.fn();
    const stop = onCollections(heard);
    await sweepItems();
    stop();
    expect(heard).not.toHaveBeenCalled();
  });
});
