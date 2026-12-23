import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { isAt, ItemQueue, SLUG, writeOf, type ItemOp } from './wire';

const op = (prop: string, value: ItemOp['value']): ItemOp => ({ id: 'one', prop, value });
const long = 'x'.repeat(520 * 1024);

describe('ItemQueue', () => {
  let sent: Record<string, unknown>[];
  let answer: (body: Record<string, unknown>) => Response;
  const make = (fresh = false) => {
    const target = { site: 's', page: 'one', name: 'One', user: 'ana', collection: 'c', fresh };
    const q = new ItemQueue(target, { storage: null, changed: () => {}, behind: () => {} });
    if (!fresh) q.base = 1;
    return q;
  };
  beforeEach(() => {
    vi.useFakeTimers();
    sent = [];
    answer = () => Response.json({ revision: sent.length + 1 });
    vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>;
      sent.push(body);
      return answer(body);
    });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it.each([false, true])('saves the title although the text is too long (new item: %s)', async (fresh) => {
    const q = make(fresh);
    q.push([op('body', long)]);
    q.push([op('title', 'Bread')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent).toMatchObject([fresh ? { data: { title: 'Bread' } } : { set: { title: 'Bread' } }]);
    expect(q.refusals).toMatchObject([{ field: 'body', message: expect.stringContaining('520 KB of at most 512 KB') }]);
    q.push([op('excerpt', 'Later')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent[1]).toMatchObject({ set: { excerpt: 'Later' } });
    q.push([op('body', 'Short')]);
    await q.flush();
    expect(sent[2]).toMatchObject({ set: { body: 'Short' } });
    expect(q.idle).toBe(true);
  });

  it('keeps back only the field the server names', async () => {
    const q = make();
    answer = (body) =>
      body.slug === 'taken' ? Response.json({ error: 'conflict', field: 'slug', message: 'Taken.' }, { status: 409 }) : Response.json({ revision: 5 });
    q.push([op('title', 'A'), op(SLUG, 'taken'), op('excerpt', 'B'), op('body', 'C')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent.slice(1).map(({ set, slug }) => ({ set, slug }))).toEqual([
      { set: { title: 'A', excerpt: 'B', body: 'C' }, slug: undefined },
      { set: undefined, slug: 'taken' },
    ]);
    expect(q.waiting.map((batch) => writeOf(batch.patch))).toEqual([{ slug: 'taken' }]);
  });

  it('sends large texts one after the other instead of over the limit of a request', async () => {
    const q = make();
    const text = 'x'.repeat(510 * 1024);
    q.push([op('body', text), op('notes', text), op('title', 'A')]);
    await q.flush();
    expect(sent.map(({ set }) => Object.keys(set as object))).toEqual([['body'], ['notes', 'title']]);
  });
});

it('knows an input by the name the server gives it', () => {
  expect(isAt('details', 'details[0].name')).toBe(true);
  expect(isAt(SLUG, 'slug')).toBe(true);
  expect(isAt('$seo.title', '$seo.title')).toBe(true);
  expect(isAt('title', '$seo.title')).toBe(false);
});
