import { expect, it, vi } from 'vitest';
import { signed } from './signed';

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
