import { describe, expect, it, vi } from 'vitest';
import { csrfFromCookie } from '../api/csrf';
import {
  deleteVersion,
  getVersionRoot,
  listVersions,
  restoreVersion,
  saveVersion,
  versionNameTooLong,
  versionsUrl,
} from './api';

describe('versions api', () => {
  it('reads the csrf cookie', () => {
    expect(csrfFromCookie('gesso_csrf=abc; other=1')).toBe('abc');
    expect(csrfFromCookie('')).toBe('');
  });

  it('lists, saves and restores', async () => {
    const get = vi.fn(async () => new Response(JSON.stringify({ versions: [{ id: '1', name: 'v1', created_at: 2, author: 'Ana' }, { id: '0', name: 'v0', created_at: 1, author: null }] })));
    const listed = await listVersions('site', 'page', get);
    expect(listed).toEqual([
      { id: '1', name: 'v1', createdAt: 2, author: 'Ana' },
      { id: '0', name: 'v0', createdAt: 1, author: null },
    ]);
    expect(get).toHaveBeenCalledWith(versionsUrl('site', 'page'));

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
    const page = await restoreVersion('site', 'page', '2', { base: 4, client: 'tab', user: 'ana' }, 'gesso_csrf=tok', restore);
    expect(page.siteId).toBe('site');
    expect(restore).toHaveBeenCalledWith(
      `${versionsUrl('site', 'page')}/2/restore`,
      expect.objectContaining({ body: JSON.stringify({ base: 4, client: 'tab', user: 'ana' }) }),
    );

    const del = vi.fn(async () => new Response(null, { status: 200 }));
    await deleteVersion('site', 'page', '2', 'gesso_csrf=tok', del);
    expect(del).toHaveBeenCalledWith(`${versionsUrl('site', 'page')}/2`, {
      method: 'DELETE',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
    });
  });

  it('loads a saved snapshot with a read-only request', async () => {
    const root = { id: 'page', kind: 'page', props: {}, children: [] };
    const get = vi.fn(async () => Response.json({ root }));
    const { signal } = new AbortController();
    await expect(getVersionRoot('site', 'page', 'snapshot/1', signal, get)).resolves.toEqual(root);
    expect(get).toHaveBeenCalledWith(`${versionsUrl('site', 'page')}/snapshot%2F1`, { signal });
  });

  it('counts version name length in UTF-8 bytes', () => {
    expect(versionNameTooLong('a'.repeat(120))).toBe(false);
    expect(versionNameTooLong('é'.repeat(70))).toBe(true);
  });
});
