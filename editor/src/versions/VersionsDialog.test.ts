import { describe, expect, it, vi } from 'vitest';
import { flushPersist, persistPatch, resetPersist } from '../api/persist';
import { restoreAfterFlush } from './VersionsDialog';

const patch = [{ op: 'set' as const, id: 'h1', prop: 'text' as const, value: 'Hi' }];

describe('restoreAfterFlush', () => {
  it('does not restore when an earlier persist failed', async () => {
    resetPersist();
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('nope', { status: 429 })),
    );
    await expect(persistPatch('s', 'p', patch, 'gesso_csrf=tok')).rejects.toThrow();
    const restore = vi.fn(async () => ({ id: 'page' }));
    await expect(restoreAfterFlush(flushPersist, restore)).rejects.toThrow();
    expect(restore).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });

  it('does not restore when flushPersist rejects', async () => {
    const restore = vi.fn(async () => ({ id: 'page' }));
    await expect(
      restoreAfterFlush(() => Promise.reject(new Error("Your last change wasn't saved. Reload to continue.")), restore),
    ).rejects.toThrow("Your last change wasn't saved. Reload to continue.");
    expect(restore).not.toHaveBeenCalled();
  });
});
