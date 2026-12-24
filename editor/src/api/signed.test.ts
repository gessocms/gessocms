import { afterEach, describe, expect, it, vi } from 'vitest';
import { signed, tellUse } from './signed';

afterEach(() => vi.unstubAllGlobals());

const sent = async (id: string | undefined, input: string, init?: RequestInit) => {
  const send = vi.fn<typeof fetch>(async () => new Response());
  await signed(send, () => id)(input, init);
  const [url, options] = send.mock.calls[0]!;
  expect(url).toBe(input);
  return new Headers(options?.headers);
};

it('says with every write who the page was loaded for, and keeps what was sent', async () => {
  for (const method of ['POST', 'PUT', 'PATCH', 'DELETE']) {
    const headers = await sent('ann', '/api/editor/pages/p/seo', { method, headers: { 'x-csrf-token': 't' } });
    expect(headers.get('x-gesso-user')).toBe('ann');
    expect(headers.get('x-csrf-token')).toBe('t');
  }
  const body = new FormData();
  expect([...(await sent('ann', '/api/editor/media', { method: 'POST', body })).keys()]).toEqual(['x-gesso-user']);
});

it('stays silent for reads, before sign-in and to other places', async () => {
  const post = { method: 'POST' };
  expect((await sent('ann', '/api/editor/pages')).has('x-gesso-user')).toBe(false);
  expect((await sent('ann', '/api/editor/pages', { method: 'GET' })).has('x-gesso-user')).toBe(false);
  expect((await sent('', '/api/auth/password/login', post)).has('x-gesso-user')).toBe(false);
  expect((await sent('ann', 'https://example.test/api/', post)).has('x-gesso-user')).toBe(false);
});

describe('telling that somebody is there', () => {
  const MINUTE = 60_000;
  const open = (user = 'ann') => {
    const net = vi.fn<typeof fetch>(async () => new Response());
    vi.stubGlobal('fetch', net);
    const on: Record<string, (e: object) => void> = {};
    const frame = { contentWindow: {} };
    const document = { querySelectorAll: () => [frame], activeElement: null as null | { matches(css: string): boolean } };
    const page = { document, addEventListener: (kind: string, run: (e: object) => void) => { on[kind] = run; } };
    const time = { now: 0 };
    tellUse(page as unknown as Window, () => user, () => time.now);
    const hand = (type: string, more = {}) => on[type]!({ type, isTrusted: true, ...more });
    return { net, on, frame, document, time, hand };
  };

  it('tells of the first input and then once a minute, for as long as there is some', () => {
    const { net, time, hand } = open();
    expect(net).not.toHaveBeenCalled();
    hand('keydown');
    expect(net).toHaveBeenCalledWith('/api/auth/me', { headers: { 'x-gesso-in-use': '1' } });
    time.now = MINUTE - 1;
    hand('wheel');
    expect(net).toHaveBeenCalledTimes(1);
    time.now = MINUTE;
    hand('pointermove', { movementX: 1, movementY: 0 });
    expect(net).toHaveBeenCalledTimes(2);
    time.now = 60 * MINUTE;
    expect(net).toHaveBeenCalledTimes(2);
  });

  it('counts nothing that a script or the page does', () => {
    const { net, on, hand, frame, document } = open();
    on.keydown!({ type: 'keydown', isTrusted: false });
    hand('pointermove', { movementX: 0, movementY: 0 });
    hand('message', { data: { type: 'gesso:used' }, source: {} });
    hand('message', { data: { type: 'gesso:ready' }, source: frame.contentWindow });
    hand('message', { data: null, source: frame.contentWindow });
    hand('blur');
    document.activeElement = { matches: () => false };
    hand('blur');
    expect(net).not.toHaveBeenCalled();
  });

  it('counts what happens in the canvas and in a preview', () => {
    const { net, hand, frame, document, time } = open();
    hand('message', { data: { type: 'gesso:used' }, source: frame.contentWindow });
    expect(net).toHaveBeenCalledTimes(1);
    time.now = MINUTE;
    document.activeElement = { matches: () => true };
    hand('blur');
    expect(net).toHaveBeenCalledTimes(2);
  });

  it('has nothing to tell before sign-in', () => {
    const { net, hand } = open('');
    hand('keydown');
    expect(net).not.toHaveBeenCalled();
  });
});
