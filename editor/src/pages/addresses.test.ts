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

it('asks in several requests when the addresses are long', async () => {
  const asked: string[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(url);
    const at = url.split('?at=')[1].split(',');
    return Response.json({ live: at.filter((slug) => slug.endsWith('0')), drafts: at.filter((slug) => slug.endsWith('1')) });
  });
  const slugs = Array.from({ length: 41 }, (_, i) => `${'long-'.repeat(38)}${i}`);
  const found = await loadAddresses('s', slugs, new AbortController().signal);
  expect(asked).toHaveLength(5);
  for (const url of asked) expect(url.length).toBeLessThan(2100);
  expect(asked.flatMap((url) => url.split('?at=')[1].split(','))).toEqual(slugs);
  expect([...found.values()]).toEqual(slugs.map((slug) => (slug.endsWith('0') ? 'live' : slug.endsWith('1') ? 'draft' : 'nothing')));
  // One that is too long by itself is asked about all the same.
  asked.length = 0;
  await loadAddresses('s', ['a', 'b'.repeat(3000), 'c'], new AbortController().signal);
  expect(asked.map((url) => url.split('?at=')[1].length)).toEqual([1, 3000, 1]);
});
