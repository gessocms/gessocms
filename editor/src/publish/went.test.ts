import { afterEach, expect, it, vi } from 'vitest';
import { putBack } from './went';
import type { Subject } from './subject';

afterEach(() => vi.unstubAllGlobals());

it('puts back exactly the version that went online, and loads the draft again', async () => {
  const sent: unknown[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    sent.push([url, JSON.parse(init.body as string)]);
    return Response.json({ staticExport: 'ok', error: null, path: '/a/', url: null, noticesLeft: false });
  });
  const refresh = vi.fn(async () => {});
  const subject = { kind: 'page', id: 'p', name: 'Prices', refresh } as unknown as Subject;
  await putBack({ what: 'online', subject, done: { staticExport: 'ok', error: null, path: '/a/', url: null, version: 'v2' } });
  expect(sent).toEqual([['/api/editor/pages/p/put-back', { version: 'v2' }]]);
  expect(refresh).toHaveBeenCalled();
});
