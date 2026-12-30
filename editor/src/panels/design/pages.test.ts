import { describe, expect, it } from 'vitest';
import '../../state';
import { isPagePath, listPages, pageHref, pagesAt, pagesFromList } from './pages';

it('maps a page slug to a site path', () => {
  expect(pageHref('')).toBe('/');
  expect(pageHref('about')).toBe('/about');
});

describe('pagesFromList', () => {
  it('keeps only well-shaped rows', () => {
    expect(
      pagesFromList({
        pages: [
          { id: '1', site_id: 's', slug: 'about', title: 'About', updated_at: 1 },
          { id: 2 },
        ],
      }),
    ).toEqual([{ id: '1', title: 'About', slug: 'about' }]);
    expect(pagesFromList(null)).toEqual([]);
  });
});

describe('the pages a link can lead to', () => {
  const page = (id: string) => ({ id, title: id.toUpperCase(), slug: id });
  const serve = (answers: Record<string, unknown>) => {
    const urls: string[] = [];
    return { urls, get: async (url: string) => (urls.push(url), answers[url]) };
  };

  it('lists all of them with one question', async () => {
    const url = '/api/editor/sites/small/pages?limit=200';
    const { urls, get } = serve({ [url]: { pages: [page('a'), page('b')], next_after: null } });
    expect(await listPages('small', get)).toEqual([page('a'), page('b')]);
    expect((await listPages('small', get))!.length, 'a page that was made meanwhile is there').toBe(2);
    expect(urls).toEqual([url, url]);
  });

  it('lists none when they are too many, and remembers that', async () => {
    const url = '/api/editor/sites/large/pages?limit=200';
    const { urls, get } = serve({ [url]: { pages: [page('a')], next_after: 'a' } });
    expect(await listPages('large', get)).toBeNull();
    expect(await listPages('large', get)).toBeNull();
    expect(urls).toEqual([url]);
  });

  it('looks up the one at an address', async () => {
    const { urls, get } = serve({ '/api/editor/sites/s/pages?at=pt%2Fsobre': { pages: [page('p')], next_after: null } });
    expect(await pagesAt('s', '/pt/sobre', get)).toEqual([page('p')]);
    expect(await pagesAt('s', '/', get)).toEqual([]);
    expect(urls[1]).toBe('/api/editor/sites/s/pages?at=');
    expect(['/', '/about', '#top', 'https://x.example/', '/media/a.pdf', ''].filter(isPagePath)).toEqual(['/', '/about']);
  });
});
