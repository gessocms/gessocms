import { afterEach, describe, expect, it, vi } from 'vitest';
import { fixturePage } from './api/fixtures';
import { openPage, pageIdFromSearch, showPage, syncPageUrl } from './nav';
import { store } from './state';

const recover = vi.fn(async (_page: string) => {});
vi.mock('./api/saves', () => ({ startSaves: () => ({ recover }) }));

describe('pageIdFromSearch', () => {
  it('reads a page id and ignores empty', () => {
    expect(pageIdFromSearch('?page=page_about')).toBe('page_about');
    expect(pageIdFromSearch('?tab=content')).toBeNull();
    expect(pageIdFromSearch('?page=')).toBeNull();
  });
});

describe('syncPageUrl', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('pushes a new page id and keeps the hash', () => {
    const pushed: string[] = [];
    vi.stubGlobal('location', {
      href: 'http://localhost/editor/#content',
      pathname: '/editor/',
      search: '',
      hash: '#content',
    });
    vi.stubGlobal('history', {
      pushState: (_s: unknown, _t: string, url: string) => {
        pushed.push(url);
      },
      replaceState: vi.fn(),
    });
    syncPageUrl('page_about', 'push');
    expect(pushed).toEqual(['/editor/?page=page_about#content']);
  });

  it('does not replace when the id is already in the URL', () => {
    const replace = vi.fn();
    vi.stubGlobal('location', {
      href: 'http://localhost/editor/?page=page_about#design',
      pathname: '/editor/',
      search: '?page=page_about',
      hash: '#design',
    });
    vi.stubGlobal('history', { pushState: vi.fn(), replaceState: replace });
    syncPageUrl('page_about', 'replace');
    expect(replace).not.toHaveBeenCalled();
  });
});

describe('openPage', () => {
  afterEach(() => {
    recover.mockClear();
    vi.unstubAllGlobals();
  });

  function stubUrl(search = '') {
    const pushed: string[] = [];
    vi.stubGlobal('location', {
      href: `http://localhost/editor/${search}`,
      pathname: '/editor/',
      search,
      hash: '',
    });
    vi.stubGlobal('history', {
      pushState: (_s: unknown, _t: string, url: string) => {
        pushed.push(url);
      },
      replaceState: vi.fn(),
    });
    return pushed;
  }

  it('loads a page through the host and updates the URL', async () => {
    const pushed = stubUrl();
    const page = await openPage('page_about', 'push');
    expect(page?.id).toBe('page_about');
    expect(store.getState().page?.id).toBe('page_about');
    expect(globalThis.__gesso?.openPage).toBe(openPage);
    expect(pushed).toEqual(['/editor/?page=page_about']);
  });

  it('sends edits left on this device before it reads the page', async () => {
    stubUrl();
    store.load(structuredClone(fixturePage));
    recover.mockImplementationOnce(async (page) => {
      expect(page).toBe('page_about');
      expect(store.getState().page?.id).toBe('page_home');
    });
    await openPage('page_about', 'push');
    expect(recover).toHaveBeenCalledTimes(1);
  });

  it('stays on the page when its edits cannot be saved', async () => {
    stubUrl();
    store.load(structuredClone(fixturePage));
    const h = globalThis.__gesso!;
    const { flushPersist } = h;
    h.flushPersist = () => Promise.reject(new Error('Your edits aren’t saved yet.'));
    try {
      await expect(openPage('page_about', 'push')).rejects.toThrow('aren’t saved');
      expect(store.getState().page?.id).toBe('page_home');
    } finally {
      h.flushPersist = flushPersist;
    }
  });

  it('skips a fetch when that page is already loaded', async () => {
    stubUrl('?page=page_home');
    store.load(structuredClone(fixturePage));
    const loaded = store.getState().page;
    const get = vi.fn();
    vi.stubGlobal('fetch', get);
    const page = await openPage('page_home', 'push');
    expect(page).toBe(loaded);
    expect(get).not.toHaveBeenCalled();
  });

  it('showPage loads through the host', async () => {
    stubUrl();
    await showPage(structuredClone(fixturePage), 'replace');
    expect(store.getState().page?.id).toBe('page_home');
    expect(globalThis.__gesso?.showPage).toBe(showPage);
  });
});
