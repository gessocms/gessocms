// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Schedule } from './Schedule';
import type { Plan } from './plans';

const at = '2099-03-20T12:00:00.000Z';
let plan: Plan | null;
let sent: [string, string, unknown][];
let host: HTMLElement;
const close = vi.fn(), done = vi.fn();

beforeEach(() => {
  sent = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const method = init?.method ?? 'GET';
    if (method !== 'GET') sent.push([method, url, init?.body ? JSON.parse(init.body as string) : undefined]);
    if (method === 'DELETE') return new Response(null, { status: 204 });
    return new Response(JSON.stringify(method === 'POST' ? { publish_at: at, status: 'pending' } : plan), { headers: { 'content-type': 'application/json' } });
  });
  host = document.body.appendChild(document.createElement('div'));
});
afterEach(() => { render(null, host); host.remove(); vi.clearAllMocks(); });

const show = async (also: string[] = [], refused = false) => {
  await act(() => render(
    <Schedule id="i" kind="item" revision="r" busy={false} wait={() => {}} also={new Set(also)} direct={{ refused, close, done }} />, host));
  await vi.waitFor(() => expect(host.querySelector('input')).toBeTruthy());
};
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text)!;

it('begins with tomorrow morning, and plans the chosen drafts for the same moment', async () => {
  plan = null;
  await show(['ada']);
  const time = new Date(host.querySelector('input')!.value);
  expect(time.getHours()).toBe(9);
  expect(time.getTime()).toBeGreaterThan(Date.now());
  expect(host.querySelector('details')).toBeNull();
  await act(async () => button('Schedule all 2').click());
  await vi.waitFor(() => expect(done).toHaveBeenCalled());
  expect(sent).toEqual([['POST', '/api/editor/items/i/schedule', { publish_at: time.toISOString(), revision: 'r', with: ['ada'] }]]);
});

it('names what else is planned for that moment, and calls off one or all', async () => {
  plan = { publish_at: at, status: 'pending', reason: null, with: [{ id: 'ada', title: 'Ada' }] };
  await show();
  expect(host.textContent).toContain('Planned for the same time: “Ada”.');
  await act(async () => button('Cancel all 2').click());
  await vi.waitFor(() => expect(done).toHaveBeenCalledWith(null));
  expect(sent[0].slice(0, 2)).toEqual(['DELETE', '/api/editor/items/i/schedule?with=true']);
});

it('waits until nothing keeps it from being published', async () => {
  plan = null;
  await show([], true);
  expect(button('Schedule').disabled).toBe(true);
  act(() => button('Close').click());
  expect(close).toHaveBeenCalled();
});
