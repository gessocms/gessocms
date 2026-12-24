import { expect, it, vi } from 'vitest';
import { sendForReview } from './api';

it('sends a draft for review in one step, as the server has it at that moment', async () => {
  const sent: [string, string, unknown][] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    sent.push([init.method!, url, init.body && JSON.parse(init.body as string)]);
    return Response.json({ status: init.method === 'POST' ? 'in_review' : 'draft', revision: '7' });
  });
  expect((await sendForReview('a b')).status).toBe('in_review');
  await sendForReview('a b', 'Is the price right?');
  expect(sent).toEqual([
    ['GET', '/api/editor/items/a%20b/approval', undefined],
    ['POST', '/api/editor/items/a%20b/approval', { action: 'submit', revision: '7', note: '' }],
    ['GET', '/api/editor/items/a%20b/approval', undefined],
    ['POST', '/api/editor/items/a%20b/approval', { action: 'submit', revision: '7', note: 'Is the price right?' }],
  ]);
  vi.unstubAllGlobals();
});
