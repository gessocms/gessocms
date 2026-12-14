import { afterEach, describe, expect, it, vi } from 'vitest';
import { pageIdFromSearch, syncPageUrl } from './nav';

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
