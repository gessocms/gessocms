import { describe, expect, it, vi } from 'vitest';
import { csrfFromCookie } from '../api/csrf';
import {
  deleteVersion,
  restoreVersion,
  saveVersion,
  versionsUrl,
} from './api';

describe('versions api', () => {
  it('reads the csrf cookie', () => {
    expect(csrfFromCookie('gesso_csrf=abc; other=1')).toBe('abc');
    expect(csrfFromCookie('')).toBe('');
  });

  it('saves and restores', async () => {
    const post = vi.fn(async () => new Response(JSON.stringify({ id: '2', name: 'v2', created_at: 3 }), { status: 201 }));
    const saved = await saveVersion('site', 'page', 'v2', 'gesso_csrf=tok', post);
    expect(saved.name).toBe('v2');
    expect(post).toHaveBeenCalledWith(versionsUrl('site', 'page'), {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
      body: JSON.stringify({ name: 'v2' }),
    });

    const restore = vi.fn(
      async () =>
        new Response(
          JSON.stringify({
            id: 'page',
            name: 'Home',
            siteId: 'site',
            root: { id: 'root', kind: 'page', props: {}, children: [] },
          }),
        ),
    );
    const page = await restoreVersion('site', 'page', '2', { base: 4, client: 'tab', user: 'ana' }, ['b1'], 'gesso_csrf=tok', restore);
    expect(page.siteId).toBe('site');
    expect(restore).toHaveBeenCalledWith(
      `${versionsUrl('site', 'page')}/2/restore`,
      expect.objectContaining({ body: JSON.stringify({ base: 4, client: 'tab', user: 'ana', only: ['b1'] }) }),
    );

    const del = vi.fn(async () => new Response(null, { status: 200 }));
    await deleteVersion('site', 'page', '2', 'gesso_csrf=tok', del);
    expect(del).toHaveBeenCalledWith(`${versionsUrl('site', 'page')}/2`, {
      method: 'DELETE',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
    });
  });
});
