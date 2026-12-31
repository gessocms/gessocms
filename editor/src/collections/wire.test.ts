import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { beforeOf, wasOf, type Was } from '../api/was';
import type { ItemDoc } from './model';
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

  const text = (value: string, before: string): ItemOp => ({ id: 'one', prop: 'body', value, was: wasOf(before, value) });
  const beforeIn = (body: Record<string, unknown> | undefined) => {
    const { set, was } = body as { set: Record<string, string>; was: Record<string, Was> };
    return beforeOf(was.body!, set.body!);
  };

  it('says what a text was before all that is sent at once', async () => {
    const q = make();
    q.push([text('One two', 'One')]);
    q.push([text('One two three', 'One two')]);
    await q.flush();
    expect(beforeIn(sent[0])).toBe('One');
    q.push([text('One', 'One two three')]);
    await q.flush();
    expect(beforeIn(sent[1])).toBe('One two three');
  });

  it('never says that a refused text was there', async () => {
    const q = make();
    answer = ({ set }) => ((set as Record<string, string>)?.body?.includes('bad')
      ? Response.json({ error: 'validation', field: 'body', message: 'No.' }, { status: 422 }) : Response.json({ revision: 5 }));
    q.push([text('One bad', 'One')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(q.refusals).toHaveLength(1);
    q.push([text('One bad good'.replace('bad ', ''), 'One bad')]);
    await q.flush();
    expect(beforeIn(sent.at(-1))).toBe('One');
  });

  it('tells the server what was given up, so that it stays in the history', async () => {
    const q = make();
    const clash = { error: 'conflict', message: 'Bo changed this item.', revision: 7, overlaps: [{ node: 'one', field: 'body', gone: false }], item: { id: 'one' } };
    answer = ({ yields, set }) => (yields === undefined && (set as Record<string, unknown>).body ? Response.json(clash, { status: 409 }) : Response.json({ revision: 8, behind: true }));
    q.push([text('Mine', 'One'), op('title', 'Mine too')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(q.problem?.reason).toBe('conflict');
    q.useTheirs();
    // It is no longer on the screen, although it is still on its way.
    expect(q.shown.flatMap(({ patch }) => patch.map(({ prop }) => prop))).toEqual(['title']);
    await q.flush();
    expect(sent.slice(1)).toMatchObject([{ yields: 7, set: { body: 'Mine' } }, { set: { title: 'Mine too' } }]);
    expect(sent[2]).not.toHaveProperty('yields');
  });

  it('sends large texts one after the other instead of over the limit of a request', async () => {
    const q = make();
    const text = 'x'.repeat(510 * 1024);
    q.push([op('body', text), op('notes', text), op('title', 'A')]);
    await q.flush();
    expect(sent.map(({ set }) => Object.keys(set as object))).toEqual([['body'], ['notes', 'title']]);
  });
});

describe('an answer that leaves out what this tab has', () => {
  const had = { revision: 1, texts: 'aa', data: { title: 'A', body: 'old', notes: 'notes' }, live: { slug: 'a', data: { body: 'seen' } } } as unknown as ItemDoc;
  let urls: string[] = [];
  const save = async (reply: object, doc: () => ItemDoc = () => had, fresh = false) => {
    urls = [];
    vi.stubGlobal('fetch', async (url: string) => (urls.push(url), Response.json({ revision: 2, ...reply })));
    let got: unknown;
    const env = { storage: null, changed: () => {}, behind: () => {}, saved: (body: unknown) => void (got = body) };
    const q = new ItemQueue({ site: 's', page: 'one', name: 'One', user: 'ana', collection: 'c', fresh }, env, undefined, doc);
    q.push([op('body', 'new')]);
    await q.flush();
    return got;
  };
  afterEach(() => vi.unstubAllGlobals());

  it('is made whole again', async () => {
    const reply = { same: ['body', 'notes', '$live'], data: { title: 'B' }, live: { slug: 'a', data: {} } };
    expect(await save(reply)).toEqual({ revision: 2, data: { title: 'B', body: 'new', notes: 'notes' }, live: { slug: 'a', data: { body: 'seen' } } });
    expect(urls).toEqual(['/api/editor/items/one?have=aa']);
  });

  it('is filled from the item as it was when the edit went out', async () => {
    let doc = had;
    const reply = save({ same: ['notes'], data: {} }, () => {
      const now = doc;
      doc = { ...had, data: { notes: 'of a later answer' } } as unknown as ItemDoc;
      return now;
    });
    expect(await reply).toMatchObject({ data: { notes: 'notes' } });
  });

  it('stays as it is when nothing is left out', async () => {
    const reply = { data: { title: 'A', body: 'cleaned', notes: 'theirs' } };
    expect(await save(reply)).toEqual({ revision: 2, ...reply });
  });

  it('is not asked for without an item to fill it from', async () => {
    await save({}, () => ({ ...had, texts: undefined }));
    expect(urls).toEqual(['/api/editor/items/one']);
    await save({}, () => had, true);
    expect(urls).toEqual(['/api/editor/collections/c/items']);
  });
});

it('knows an input by the name the server gives it', () => {
  expect(isAt('details', 'details[0].name')).toBe(true);
  expect(isAt(SLUG, 'slug')).toBe(true);
  expect(isAt('$seo.title', '$seo.title')).toBe(true);
  expect(isAt('title', '$seo.title')).toBe(false);
});
