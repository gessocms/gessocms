import { describe, expect, it, vi } from 'vitest';
import { flushPersist, persistPatch, resetPersist } from './persist';

describe('persistPatch', () => {
  it('records then keeps the patch', async () => {
    resetPersist();
    const fetchMock = vi.fn(async (url: string, _init?: RequestInit) => {
      if (String(url).endsWith('/changes')) {
        return new Response(JSON.stringify({ id: 'chg1' }), { status: 201 });
      }
      return new Response(JSON.stringify({ id: 'chg1', status: 'kept' }));
    });
    vi.stubGlobal('fetch', fetchMock);
    await persistPatch('site', 'page', [{ op: 'set', id: 'h1', prop: 'text', value: 'Hi' }], 'gesso_csrf=tok');
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(fetchMock).toHaveBeenNthCalledWith(
      1,
      '/api/editor/sites/site/pages/page/changes',
      expect.objectContaining({
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
      }),
    );
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      '/api/editor/sites/site/pages/page/changes/chg1/keep',
      expect.objectContaining({ method: 'POST' }),
    );
    await flushPersist();
    vi.unstubAllGlobals();
  });
});
