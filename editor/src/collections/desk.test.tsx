// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { HIDDEN_POLL_MS, POLL_MS } from '../api/tabs';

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
