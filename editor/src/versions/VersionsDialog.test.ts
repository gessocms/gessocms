import { afterEach, describe, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import type { Seen } from '../api/queue';
import type { GessoHost } from '../state';
import { NEW } from '../state/standing';
import { restoreInto } from './VersionsDialog';

const load = vi.fn(() => true);
const host = (enqueuePersist: GessoHost['enqueuePersist']) =>
  ({ store: { replace: load }, isNode: () => true, enqueuePersist }) as unknown as GessoHost;

describe('restoreInto', () => {
  afterEach(() => {
    load.mockClear();
    vi.unstubAllGlobals();
  });

  it('restores after waiting edits and shows the page with its publish state', async () => {
    vi.stubGlobal('document', { cookie: '' });
    const page = { ...fixturePage, siteId: 'site', slug: 'home', standing: { ...NEW, public: true }, revision: 8 };
    const fetchMock = vi.fn(async (_url: string, _init: RequestInit) => Response.json({ ...page, changeId: 'c1' }));
    vi.stubGlobal('fetch', fetchMock);
    await restoreInto(host((work) => work({ base: 7, client: 'tab', batch: 'b' } satisfies Seen)), 'site', 'page_home', 'v1');
    expect(JSON.parse(String(fetchMock.mock.calls[0][1].body))).toEqual({ base: 7, client: 'tab' });
    // Undo asks the server to take this change back, so the title and the settings come along.
    expect(load).toHaveBeenCalledWith(page, 'c1');
  });

  it('does not restore when an edit could not be saved', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const failed = host(() => Promise.reject(new Error('Your edits aren’t saved yet.')));
    await expect(restoreInto(failed, 'site', 'page_home', 'v1')).rejects.toThrow('aren’t saved');
    expect(fetchMock).not.toHaveBeenCalled();
    expect(load).not.toHaveBeenCalled();
  });

  it('says who changed the page when it moved on', async () => {
    vi.stubGlobal('document', { cookie: '' });
    vi.stubGlobal('fetch', async () =>
      Response.json({ error: 'conflict', message: 'Ana changed this page.', page: {} }, { status: 409 }),
    );
    await expect(restoreInto(host((work) => work({})), 'site', 'page_home', 'v1')).rejects.toThrow(
      /^Ana changed this page\. .*Restore again/,
    );
    expect(load).not.toHaveBeenCalled();
  });
});
