import { describe, expect, it, vi } from 'vitest';
import { enqueuePersist, flushPersist, persistPatch, resetPersist, saveError, subscribeSaveError } from './persist';

const patch = [{ op: 'set' as const, id: 'h1', prop: 'text' as const, value: 'Hi' }];

describe('persistPatch', () => {
  it('records and keeps the patch in one request', async () => {
    resetPersist();
    const fetchMock = vi.fn(async (_url: string, _init?: RequestInit) => {
      return new Response(JSON.stringify({ id: 'chg1', status: 'kept' }), { status: 201 });
    });
    vi.stubGlobal('fetch', fetchMock);
    await persistPatch('site', 'page', patch, 'gesso_csrf=tok');
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/editor/sites/site/pages/page/changes',
      expect.objectContaining({
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
      }),
    );
    const body = JSON.parse(String((fetchMock.mock.calls[0][1] as RequestInit).body));
    expect(body).toEqual({ patch, keep: true });
    await flushPersist();
    vi.unstubAllGlobals();
  });

  it('keeps the queue broken after a failed write', async () => {
    resetPersist();
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(new Response('nope', { status: 429 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ id: 'ok', status: 'kept' }), { status: 201 }));
    vi.stubGlobal('fetch', fetchMock);
    const noticed = vi.fn();
    const unsub = subscribeSaveError(noticed);
    await expect(persistPatch('s', 'p', patch, 'gesso_csrf=tok')).rejects.toThrow();
    await expect(persistPatch('s', 'p', patch, 'gesso_csrf=tok')).rejects.toThrow();
    await expect(flushPersist()).rejects.toThrow();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(saveError()).toBe("Your last change wasn't saved. Reload to continue.");
    expect(noticed).toHaveBeenCalled();
    unsub();
    vi.unstubAllGlobals();
  });

  it('runs a keep between an in-flight edit and an edit started while keep is in flight', async () => {
    resetPersist();
    const order: string[] = [];
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.stubGlobal('fetch', async (url: string) => {
      order.push(String(url));
      if (order.length === 1) await gate;
      return new Response('{}', { status: 200 });
    });
    const edit = persistPatch('s', 'p', patch, 'gesso_csrf=tok');
    const keep = enqueuePersist(async () => {
      const res = await fetch('/api/editor/sites/s/pages/p/changes/id/keep', { method: 'POST' });
      if (!res.ok) throw new Error('keep failed');
    });
    const later = persistPatch('s', 'p', patch, 'gesso_csrf=tok');
    await Promise.resolve();
    await Promise.resolve();
    expect(order).toEqual(['/api/editor/sites/s/pages/p/changes']);
    release();
    await Promise.all([edit, keep, later]);
    expect(order).toEqual([
      '/api/editor/sites/s/pages/p/changes',
      '/api/editor/sites/s/pages/p/changes/id/keep',
      '/api/editor/sites/s/pages/p/changes',
    ]);
    vi.unstubAllGlobals();
  });
});
