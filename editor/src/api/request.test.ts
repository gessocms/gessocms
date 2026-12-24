import { afterEach, expect, it, vi } from 'vitest';
import { messageOf } from './message';
import { request, RequestError } from './request';

afterEach(() => vi.unstubAllGlobals());

it('says that the server did not answer, not what the browser calls it', async () => {
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Failed to fetch')));
  const cause = await request('/x').catch((e: unknown) => e);
  expect(messageOf(cause)).toBe('Couldn’t reach the server. Check your connection.');
  expect(messageOf(new RequestError('Choose another name.', 400))).toBe('Choose another name.');
  expect(messageOf(null)).toBe('That didn’t work. Try again.');
});

it('never shows what broke inside the server', async () => {
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', () => Promise.resolve(new Response(JSON.stringify({ error: 'internal', message: 'no such column: x' }), { status: 500 })));
  const cause = await request('/x').catch((e: unknown) => e);
  expect(messageOf(cause)).not.toContain('column');
});
