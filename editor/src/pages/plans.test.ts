import { expect, it, vi } from 'vitest';
import { isAhead, keepTime, localInput, stopped } from './plans';

const at = '2099-03-20T09:05:00.000Z';

it('keeps the time for the draft as it is now', async () => {
  const sent: [string, unknown][] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    sent.push([url, init?.body ? JSON.parse(init.body as string) : undefined]);
    const body = init?.body ? { publish_at: at, status: 'pending' } : { revision: 'now' };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  });
  const kept = await keepTime('item', 'i', { publish_at: at, status: 'stale', reason: null });
  expect(kept).toEqual({ publish_at: at, status: 'pending', reason: null });
  expect(sent).toEqual([
    ['/api/editor/items/i/approval', undefined],
    ['/api/editor/items/i/schedule', { revision: 'now', publish_at: at }],
  ]);
});

it('fills in the planned time as the clock here shows it', () => {
  const time = new Date(2099, 2, 20, 9, 5);
  expect(localInput(time.toISOString())).toBe('2099-03-20T09:05');
  expect(localInput('soon')).toBe('');
});

it('says why a plan stopped, and blames no approval for it', () => {
  expect(stopped({ reason: null }, 'today')).toBe('It was edited, so it will not go live today as planned.');
  expect(stopped({ reason: 'a backup was restored after that time' }, 'today'))
    .toBe('It did not go live today as planned: a backup was restored after that time.');
});

it('knows whether a time can still be kept', () => {
  const plan = { publish_at: at, status: 'stale' as const, reason: null };
  expect(isAhead(plan, Date.parse(at) - 1)).toBe(true);
  expect(isAhead(plan, Date.parse(at))).toBe(false);
});
