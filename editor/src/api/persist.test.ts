import { NEW } from '../state/standing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyPatch } from '../state/patch';
import type { Node, Op, Patch } from '../state/types';
import { fixturePage } from './fixtures';
import { fieldLabel, overlapLabel } from './fieldLabels';
import { copyText } from './pageEdits';
import { fieldOf, JOURNAL, overlay, readJournals, SaveQueue, split, type Journal } from './persist';
import { OTHER_ACCOUNT } from './queue';

class Memory implements Storage {
  private map = new Map<string, string>();
  get length() {
    return this.map.size;
  }
  key = (i: number) => [...this.map.keys()][i] ?? null;
  getItem = (k: string) => this.map.get(k) ?? null;
  setItem = (k: string, v: string) => void this.map.set(k, v);
  removeItem = (k: string) => void this.map.delete(k);
  clear = () => this.map.clear();
}

const text = (value: string, id = 'h1'): Op => ({ op: 'set', id, prop: 'text', value });
const target = { site: 'site', page: 'page', name: 'Home', user: 'ana' };
const ok = (revision: number, more = {}) => Response.json({ revision, behind: false, repeated: false, ...more });
const refuse = (status: number, body = {}, headers = {}) => Response.json(body, { status, headers });

type Sent = { patch: Patch; batch: string; client: string; base?: number; accept?: number; user?: string; keep: boolean };

describe('SaveQueue', () => {
  let storage: Memory;
  let sent: Sent[];
  let answers: ((body: Sent) => Response | Promise<Response>)[];
  let behind: ReturnType<typeof vi.fn<() => void>>;

  const make = (left?: ConstructorParameters<typeof SaveQueue>[2]) => {
    const q = new SaveQueue(target, { storage, changed: () => {}, behind }, left);
    q.base = 1;
    return q;
  };
  const journal = () => readJournals(storage, 'ana')[0];

  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(Math, 'random').mockReturnValue(0.5);
    storage = new Memory();
    sent = [];
    answers = [];
    behind = vi.fn();
    vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' });
    vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
      expect(url).toBe('/api/editor/sites/site/pages/page/changes');
      expect(init.headers).toEqual({ 'content-type': 'application/json', 'x-csrf-token': 'tok' });
      const body = JSON.parse(String(init.body)) as Sent;
      sent.push(body);
      const answer = answers.shift();
      return answer ? answer(body) : ok(sent.length + 1);
    });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('sends one request after a pause in typing and keeps a copy until it is saved', async () => {
    const q = make();
    for (const value of ['H', 'He', 'Hey']) {
      q.push([text(value)]);
      await vi.advanceTimersByTimeAsync(200);
    }
    expect(sent).toHaveLength(0);
    expect(q.status.kind).toBe('saving');
    expect(journal().items[0].patch).toEqual([text('Hey')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(sent).toMatchObject([{ patch: [text('Hey')], keep: true, base: 1, client: q.client }]);
    expect(q.status.kind).toBe('saved');
    expect(q.base).toBe(2);
    expect(storage.length).toBe(0);
  });

  it('sends steady typing every few seconds', async () => {
    const q = make();
    for (let i = 0; i < 60; i++) {
      q.push([text('x'.repeat(i + 1))]);
      await vi.advanceTimersByTimeAsync(200);
    }
    expect(sent.length).toBeGreaterThanOrEqual(2);
    expect(sent.length).toBeLessThanOrEqual(3);
  });

  it('sends a drag once, at its end', async () => {
    const q = make();
    q.gesture(true);
    for (let i = 0; i < 300; i++) {
      q.push([{ op: 'set_style', id: 'h1', prop: 'font-size', value: `${i}px` }]);
      await vi.advanceTimersByTimeAsync(16);
    }
    expect(sent).toHaveLength(0);
    q.gesture(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(sent.map((s) => s.patch)).toEqual([[{ op: 'set_style', id: 'h1', prop: 'font-size', value: '299px' }]]);
  });

  it('folds repeated writes of a device style and of a collection binding', async () => {
    const q = make();
    const limit = (n: number) => ({ op: 'set_binding', id: 'l1', binding: { collection: 'posts', list: { limit: n } } }) as const;
    const size = (value: string) => ({ op: 'set_style', id: 'h1', prop: 'mobile:font-size', value }) as const;
    q.push([limit(1)]);
    q.push([{ op: 'set_style', id: 'h1', prop: 'font-size', value: '40px' }]);
    q.push([size('20px')]);
    q.push([limit(3), size('24px')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(sent.map((s) => s.patch)).toEqual([
      [limit(3), { op: 'set_style', id: 'h1', prop: 'font-size', value: '40px' }, size('24px')],
    ]);
    expect([limit(1), size('1px')].map(fieldOf)).toEqual(['binding', 'style.mobile:font-size']);
    expect(['binding', 'style.mobile:font-size', 'style.gap', 'block'].map(fieldLabel)).toEqual([
      'collection',
      'font size (mobile)',
      'gap',
      'position',
    ]);
    expect(overlapLabel('text', 'text')).toBe('Paragraph text');
    // Two people can change the same connection, so it has to say more than its collection.
    const binding = { collection: 'posts', props: { href: '$url' }, list: { sort: [{ field: 'published', dir: 'desc' as const }], per_page: 6 } };
    expect(copyText([{ patch: [{ op: 'set_binding', id: 'l', binding }] }] as unknown as Parameters<typeof copyText>[0])).toBe(
      'collection: posts / $url / sort: published desc / per page: 6',
    );
    expect(overlapLabel('collection-list', 'style.mobile:gap')).toBe('List of posts gap (mobile)');
  });

  it.each([
    ['a lost connection', () => Promise.reject(new TypeError('offline')), true],
    ['a server error', () => refuse(503), false],
    ['a page that is not the API', () => new Response('<html>'), false],
  ])('keeps going after %s, with the same batch id and the edits made meanwhile', async (_name, fail, offline) => {
    const q = make();
    answers = [fail, fail];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toEqual({ kind: 'waiting', offline });
    q.push([text('Two')]);
    q.push([text('Other', 'p1')]);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(q.status.kind).toBe('saved');
    expect(sent.map((s) => s.patch)).toEqual([
      [text('One')],
      [text('One')],
      [text('One')],
      [text('Two'), text('Other', 'p1')],
    ]);
    expect(new Set(sent.map((s) => s.batch)).size).toBe(2);
    expect(storage.length).toBe(0);
  });

  it('says why when the server has no room, and saves when it has', async () => {
    const q = make();
    const message = 'You have used all the room that one visitor gets.';
    answers = [() => refuse(507, { error: 'insufficient_storage', message })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toEqual({ kind: 'waiting', offline: false, why: message });
    q.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(q.status.kind).toBe('saved');
    // The next trouble has its own reason.
    answers = [() => refuse(503)];
    q.push([text('Two')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toEqual({ kind: 'waiting', offline: false });
  });

  it('tells the end of the demo from a sign-in that ran out', async () => {
    const q = make();
    const message = 'The demo starts over every hour.';
    answers = [() => refuse(401, { error: 'demo_over', message })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toEqual({ kind: 'stopped', problem: { reason: 'signin', message, over: true } });
    answers = [() => refuse(401, { error: 'unauthorized', message: 'no' })];
    q.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(q.status).toMatchObject({ problem: { message: expect.stringContaining('Sign in again') } });
  });

  it('waits as long as the server asks', async () => {
    const q = make();
    answers = [() => refuse(429, {}, { 'retry-after': '7' })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(7000);
    expect(sent).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent).toHaveLength(2);
    expect(q.status.kind).toBe('saved');
  });

  it('retries at once when the connection is back', async () => {
    const q = make();
    answers = Array(6).fill(() => Promise.reject(new TypeError('offline')));
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(40_000);
    const tries = sent.length;
    answers = [];
    q.wake();
    await vi.advanceTimersByTimeAsync(0);
    expect(sent).toHaveLength(tries + 1);
    expect(q.idle).toBe(true);
  });

  it('flush sends without waiting, and rejects when the edit is not saved', async () => {
    const q = make();
    q.push([text('One')]);
    await q.flush();
    expect(sent).toHaveLength(1);
    answers = [() => refuse(500)];
    q.push([text('Two')]);
    await expect(q.flush()).rejects.toThrow('aren’t saved yet');
    await q.flush();
    expect(q.idle).toBe(true);
  });

  it('runs other writes to the page between earlier and later edits', async () => {
    const q = make();
    const order: string[] = [];
    let release = () => {};
    answers = [(b) => (order.push('edit'), ok(2, b && {})), () => (order.push('later'), ok(4))];
    q.push([text('One')]);
    const run = q.run(async (seen) => {
      order.push('keep');
      expect(seen).toMatchObject({ base: 2, client: q.client });
      await new Promise<void>((done) => (release = done));
      return { revision: 3, behind: false };
    });
    await vi.advanceTimersByTimeAsync(0);
    q.push([text('Two')]);
    await vi.advanceTimersByTimeAsync(2000);
    expect(order).toEqual(['edit', 'keep']);
    release();
    await run;
    await q.flush();
    expect(order).toEqual(['edit', 'keep', 'later']);
    expect(q.base).toBe(4);
  });

  it('stops only at the edit the server refuses and saves the rest of the batch', async () => {
    const q = make();
    const bad = (b: Sent) =>
      b.patch.some((op) => op.op === 'set' && op.id === 'gone') ? refuse(422, { message: 'invalid patch' }) : ok(9);
    answers = Array(20).fill(bad);
    q.push([text('One', 'a'), text('Two', 'b'), text('Bad', 'gone'), text('Three', 'c'), text('Four', 'd')]);
    await vi.advanceTimersByTimeAsync(600);
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'rejected' } });
    expect(q.waiting.map((b) => b.patch)).toEqual([[text('Bad', 'gone')]]);
    q.push([text('Later', 'e')]);
    expect(journal().items.length).toBe(q.waiting.length);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent.at(-1)?.patch).toEqual([text('Later', 'e')]);
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'rejected' } });
    await expect(q.flush()).rejects.toThrow('invalid patch');
    const refused = sent.length;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent).toHaveLength(refused);
    q.discard();
    await vi.advanceTimersByTimeAsync(1000);
    expect(q.idle).toBe(true);
    const saved = sent.filter((s) => !s.patch.some((op) => op.op === 'set' && op.id === 'gone')).flatMap((s) => s.patch);
    expect(saved.map((op) => (op.op === 'set' ? op.value : ''))).toEqual(['One', 'Two', 'Three', 'Four', 'Later']);
    // The refused edit is still on screen until the page is loaded again.
    expect(behind).toHaveBeenCalled();
  });

  it('goes on after an edit that needs the permission to change the design', async () => {
    const q = make();
    const message = 'Only people who may change the design can add this here: Section “Hi”.';
    answers = [() => refuse(403, { error: 'needs_design', message })];
    q.push([text('Red')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'rejected' } });
    q.push([text('Later', 'e')]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent.at(-1)?.patch).toEqual([text('Later', 'e')]);
    await expect(q.flush()).rejects.toThrow(message);
  });

  it('sends a better value for a refused field at once', async () => {
    const q = make();
    answers = [() => refuse(422)];
    q.push([text('Bad')]);
    await vi.advanceTimersByTimeAsync(500);
    q.push([text('Good')]);
    expect(q.status.kind).toBe('saving');
    await vi.advanceTimersByTimeAsync(500);
    expect(sent.at(-1)?.patch).toEqual([text('Good')]);
    expect(q.idle).toBe(true);
    expect(storage.length).toBe(0);
  });

  it('says when edits have arrived that somebody was told are not saved', async () => {
    const heard = vi.fn();
    vi.stubGlobal('dispatchEvent', (event: CustomEvent) => heard(event.type, event.detail));
    answers = [() => Promise.reject(new TypeError('offline'))];
    const q = make();
    q.push([text('Kept')]);
    const said = await q.flush().catch((cause: Error) => cause.message);
    expect(said).toContain('Your edits aren’t saved yet');
    expect(heard).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(5000);
    expect(q.status.kind).toBe('saved');
    expect(heard.mock.calls).toEqual([['gesso:arrived', said]]);

    // Nobody was told, so there is nothing to take away.
    answers = [() => refuse(503)];
    q.push([text('Again')]);
    await vi.advanceTimersByTimeAsync(9000);
    expect(q.status.kind).toBe('saved');
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it('keeps a refused edit for the next tab and tries it again on request', async () => {
    const q = make();
    answers = [() => refuse(422)];
    q.push([text('Bad')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(journal().items).toMatchObject([{ patch: [text('Bad')] }]);
    q.retry();
    await vi.advanceTimersByTimeAsync(0);
    expect(sent).toHaveLength(2);
    expect(q.idle).toBe(true);
  });

  it('forgets what was done to a block the server never accepted', async () => {
    const q = make();
    answers = [() => refuse(422)];
    const node: Node = { id: 'new', kind: 'text', props: { text: '' }, children: [] };
    q.push([{ op: 'insert', parent: 'root', index: 0, node }]);
    await vi.advanceTimersByTimeAsync(500);
    q.push([text('Typed', 'new'), text('Kept', 'h1')]);
    q.discard();
    await vi.advanceTimersByTimeAsync(500);
    expect(sent.at(-1)?.patch).toEqual([text('Kept', 'h1')]);
  });

  describe('conflicts', () => {
    const clash = (overlaps: object[]) => () =>
      refuse(409, {
        error: 'conflict',
        message: 'Bo changed this page.',
        by: { name: 'Bo', you: false },
        revision: 5,
        overlaps,
        page: { id: 'page', root: fixturePage.root },
      });
    const conflicted = async (overlaps: object[]) => {
      const q = make();
      answers = [clash(overlaps)];
      q.push([text('Mine'), text('Other', 'p1')]);
      await vi.advanceTimersByTimeAsync(500);
      expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'conflict', clash: { revision: 5 } } });
      expect(q.waiting).toHaveLength(1);
      return q;
    };

    it('asks, then overwrites only the revision the user was shown', async () => {
      const q = await conflicted([{ node: 'h1', field: 'text', gone: false }]);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(sent).toHaveLength(1);
      await expect(q.flush()).rejects.toThrow('Bo changed this page.');
      answers = [() => ok(6, { behind: true })];
      q.keepMine();
      q.push([text('Mine again')]);
      await vi.advanceTimersByTimeAsync(500);
      expect(sent.slice(1)).toMatchObject([
        { base: 1, accept: 5, batch: sent[0].batch },
        { base: 1, accept: 5, patch: [text('Mine again')] },
      ]);
      expect(behind).toHaveBeenCalled();
      q.synced(7);
      q.push([text('Next')]);
      expect(q.waiting[0]).toMatchObject({ base: 7, accept: undefined });
    });

    it('does not overwrite what the question was not about', async () => {
      const q = await conflicted([{ node: 'h1', field: 'text', gone: false }]);
      // Typed while the panel was open: more of the same, and something Bo changed as well.
      q.push([text('Mine too'), text('Unseen', 'p2')]);
      answers = [() => ok(6, { behind: true }), () => ok(7, { behind: true }), clash([{ node: 'p2', field: 'text', gone: false }])];
      q.keepMine();
      await vi.advanceTimersByTimeAsync(1000);
      expect(sent.slice(1).map((s) => [s.patch, s.accept])).toEqual([
        [[text('Mine'), text('Other', 'p1')], 5],
        [[text('Mine too')], 5],
        [[text('Unseen', 'p2')], undefined],
      ]);
      expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'conflict' } });
    });

    it('accepts everything that waits when nothing could be compared', async () => {
      const q = await conflicted([]);
      q.push([text('Unseen', 'p2')]);
      q.keepMine();
      await vi.advanceTimersByTimeAsync(1000);
      expect(sent.slice(1).map((s) => s.accept)).toEqual([5, 5]);
    });

    it('treats text typed on the dropped version as made on the old page', async () => {
      const q = await conflicted([{ node: 'h1', field: 'text', gone: false }]);
      q.useTheirs();
      await vi.advanceTimersByTimeAsync(0);
      expect(q.status.kind).toBe('loading');
      q.push([text('Mine next')]);
      await vi.advanceTimersByTimeAsync(500);
      expect(sent.at(-1)).toMatchObject({ patch: [text('Mine next')], base: 1 });
      expect(sent.at(-1)?.accept).toBeUndefined();
      q.synced(6);
      expect(q.status.kind).toBe('saved');
    });

    it('can take theirs and still save edits that do not overlap', async () => {
      const q = await conflicted([{ node: 'h1', field: 'text', gone: false }]);
      q.useTheirs();
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(0);
      // The server keeps what was given up in the history, and does not store it in the page.
      expect(sent.slice(1)).toMatchObject([{ patch: [text('Mine')], yields: 5 }, { patch: [text('Other', 'p1')] }]);
      expect(sent[2]).not.toHaveProperty('yields');
      expect(new Set(sent.map(({ batch }) => batch)).size).toBe(3);
      expect(behind).toHaveBeenCalled();
    });

    it('drops edits to a deleted block', async () => {
      const q = await conflicted([{ node: 'h1', field: 'text', gone: true }]);
      q.useTheirs();
      await vi.advanceTimersByTimeAsync(0);
      expect(sent[1].patch).toEqual([text('Other', 'p1')]);
      expect(q.idle).toBe(true);
    });
  });

  it('waits for a new sign-in and then sends', async () => {
    const q = make();
    answers = [() => refuse(401)];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'signin' } });
    q.wake();
    await vi.advanceTimersByTimeAsync(0);
    expect(q.idle).toBe(true);
  });

  it('asks for a stronger sign-in instead of saying that something is forbidden', async () => {
    const q = make();
    const message = 'Your role needs two-step sign-in now.';
    answers = [() => refuse(403, { error: 'two_factor_required', message })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'signin', message } });
    q.wake();
    await vi.advanceTimersByTimeAsync(0);
    expect(q.idle).toBe(true);
  });

  it('names who made an edit, and keeps it when the server says somebody else is signed in', async () => {
    const q = make();
    answers = [() => refuse(409, { error: 'other_account', message: 'This edit was made by someone else.' })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(sent[0].user).toBe('ana');
    expect(q.status).toMatchObject({ kind: 'stopped', problem: { reason: 'signin', message: OTHER_ACCOUNT } });
    expect(journal().items[0].patch).toEqual([text('One')]);
    q.wake();
    await q.run(async (seen) => {
      expect(seen.user).toBe('ana');
      return { revision: 3 };
    });
    expect(q.idle).toBe(true);
  });

  it('sends nothing while someone else is signed in here', async () => {
    const q = make();
    q.push([text('One')]);
    q.stop({ reason: 'signin', message: 'You’re signed out.' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent).toHaveLength(0);
    await expect(q.flush()).rejects.toThrow('signed out');
    q.wake();
    await vi.advanceTimersByTimeAsync(0);
    expect(q.idle).toBe(true);
  });

  it('asks for the page when others changed it', async () => {
    const q = make();
    answers = [() => ok(3, { behind: true })];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    expect(behind).toHaveBeenCalledTimes(1);
    expect(q.base).toBe(1);
    q.synced(3);
    q.notice(3);
    expect(behind).toHaveBeenCalledTimes(1);
    q.notice(4);
    expect(behind).toHaveBeenCalledTimes(2);
  });

  it('asks again for the page until a dropped edit is off the screen', async () => {
    const q = make();
    answers = [() => refuse(422)];
    q.push([text('Bad')]);
    await vi.advanceTimersByTimeAsync(500);
    q.discard();
    expect(q.status.kind).toBe('loading');
    expect(behind).toHaveBeenCalledTimes(1);
    // Nobody else wrote, so the revision is the one the screen started from.
    q.notice(1);
    expect(behind).toHaveBeenCalledTimes(2);
    q.synced(1);
    q.notice(1);
    expect(behind).toHaveBeenCalledTimes(2);
    expect(q.status.kind).toBe('saved');
  });

  it('a tab that closed or crashed leaves everything needed to finish the save', async () => {
    const q = make();
    answers = [() => new Promise<Response>(() => {})];
    q.push([text('One')]);
    await vi.advanceTimersByTimeAsync(500);
    q.push([text('Two')]);
    q.close();
    const left: Journal = journal();
    expect(left).toMatchObject({ ...target, client: q.client, closed: true });
    expect(left.items.map((i) => i.patch)).toEqual([[text('One')], [text('Two')]]);
    expect(readJournals(storage, 'bo')).toEqual([]);

    const next = make(left);
    next.push([text('Three')]);
    await next.flush();
    expect(sent.slice(1).map((s) => [s.patch, s.client])).toEqual([
      [[text('One')], q.client],
      [[text('Two')], q.client],
      [[text('Three')], q.client],
    ]);
    expect(sent[1].batch).toBe(sent[0].batch);
    expect(storage.length).toBe(0);
  });

  it('sends the last edit while the tab closes', () => {
    const q = make();
    const spy = vi.fn(async (_url: string, _init: RequestInit) => ok(2));
    vi.stubGlobal('fetch', spy);
    q.push([text('One')]);
    q.close();
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy.mock.calls[0][1]).toMatchObject({ keepalive: true });
    expect(storage.key(0)).toBe(`${JOURNAL}page:${q.client}`);
  });
});

describe('split', () => {
  it('cuts a very large insert into parts that build the same tree', () => {
    const kids: Node[] = Array.from({ length: 40 }, (_, i) => ({
      id: 'k' + i,
      kind: 'text',
      props: { text: 'é'.repeat(4000) },
      children: [],
    }));
    const node: Node = { id: 'big', kind: 'section', props: {}, children: kids };
    const insert: Patch = [{ op: 'insert', parent: 'root', index: 0, node }];
    const parts = split(insert);
    expect(parts.length).toBeGreaterThan(5);
    for (const part of parts) expect(new TextEncoder().encode(JSON.stringify(part)).length).toBeLessThan(64 * 1024);
    expect(parts.reduce(applyPatch, fixturePage.root)).toEqual(applyPatch(fixturePage.root, insert));
    expect(split([text('Hi')])).toEqual([[text('Hi')]]);
  });
});

describe('overlay', () => {
  it('shows waiting edits on a freshly loaded page and skips one that no longer fits', () => {
    const item = (patch: Patch) => ({ batch: 'b', client: 'c', at: 0, patch });
    const page = overlay(
      { ...fixturePage, standing: { ...NEW, public: true } },
      [item([text('x', 'missing')]), item([text('Waiting', 'hero-title')])],
      applyPatch,
    );
    expect(page.root.children[0].children[0].props).toMatchObject({ text: 'Waiting' });
    expect(page.standing?.pending).toBe('changes');
    expect(overlay(fixturePage, [], applyPatch)).toBe(fixturePage);
  });
});
