import { afterEach, expect, it, vi } from 'vitest';
import { addressHint, loadAddresses, unknownIn, type Addresses } from './addresses';

const known: Addresses = new Map([['work', 'live'], ['journal/first-post', 'live'], ['soon', 'draft'], ['nope', 'nothing']]);

it('says when a link leads to no live page', () => {
  expect(addressHint('/nope', known)).toBe('No page has the address /nope, so visitors who follow this link find nothing.');
  expect(addressHint('/nope/?a=1#b', known)).toContain('/nope/');
  expect(addressHint('/soon', known)).toContain('is a draft');
  for (const href of ['/', '/#team', '/work', '/work/#top', '/journal/first-post', '/media/a.png', '/forms/01AB', '/feed.xml', 'https://a.test/nope', 'work', '']) {
    expect(addressHint(href, known), href).toBe('');
  }
  expect(addressHint('/not-asked-yet', known)).toBe('');
});

it('asks once for each address of this site', () => {
  expect(unknownIn(['/', '/work', '/about/', '/about#team', '/media/a.png', 'https://a.test/x', '', '/blog/first?a=1'], known))
    .toEqual(['about', 'blog/first']);
});

afterEach(() => vi.unstubAllGlobals());

it('asks only for the addresses of the links', async () => {
  const asked: string[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(url);
    return Response.json({ live: ['about'], drafts: ['blog/first'] });
  });
  const found = await loadAddresses('s', ['about', 'blog/first', 'none'], new AbortController().signal);
  expect(asked).toEqual(['/api/editor/sites/s/addresses?at=about,blog/first,none']);
  expect([...found]).toEqual([['about', 'live'], ['blog/first', 'draft'], ['none', 'nothing']]);
});
