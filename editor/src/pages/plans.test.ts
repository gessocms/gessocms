import { expect, it, vi } from 'vitest';
import { isAhead, keepTime, stopped, tomorrowIn } from './plans';

const at = '2099-03-20T09:05:00.000Z';

it('keeps the time for the draft as it was shown', async () => {
  const sent: [string, unknown][] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    sent.push([url, init?.body ? JSON.parse(init.body as string) : undefined]);
    const body = init?.body ? { publish_at: at, status: 'pending' } : { revision: 'now' };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  });
  const kept = await keepTime('item', 'i', { publish_at: at, status: 'stale', reason: null }, '3.0.0.0');
  expect(kept).toEqual({ publish_at: at, status: 'pending', reason: null });
  expect(sent).toEqual([
    ['/api/editor/items/i/approval', undefined],
    ['/api/editor/items/i/schedule', { revision: 'now', seen: '3.0.0.0', publish_at: at }],
  ]);
});

it('begins with tomorrow at nine on the clocks of the site', () => {
  const evening = Date.parse('2026-12-31T23:30:00Z');
  expect(tomorrowIn('UTC', evening)).toBe('2027-01-01T09:00');
  // It is the next year there already.
  expect(tomorrowIn('Asia/Tokyo', evening)).toBe('2027-01-02T09:00');
  expect(tomorrowIn('America/New_York', Date.parse('2027-01-01T03:00:00Z'))).toBe('2027-01-01T09:00');
});

it('says why a plan stopped, and blames no approval for it', () => {
  expect(stopped({ reason: null }, 'today')).toBe('It was changed, so it does not go online today.');
  expect(stopped({ reason: 'a backup was restored after that time' }, 'today'))
    .toBe('It did not go online today as planned: a backup was restored after that time.');
});

it('knows whether a time can still be kept', () => {
  const plan = { publish_at: at, status: 'stale' as const, reason: null };
  expect(isAhead(plan, Date.parse(at) - 1)).toBe(true);
  expect(isAhead(plan, Date.parse(at))).toBe(false);
});
