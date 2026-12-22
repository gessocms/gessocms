import { afterEach, expect, it, vi } from 'vitest';
import { addressHint, loadAddresses } from './addresses';

const known = { live: new Set(['', 'work', 'journal/first-post']), drafts: new Set(['soon']) };

it('says when a link leads to no live page', () => {
  expect(addressHint('/nope', known)).toBe('No page has the address /nope, so visitors who follow this link find nothing.');
  expect(addressHint('/nope/?a=1#b', known)).toContain('/nope/');
  expect(addressHint('/soon', known)).toContain('is a draft');
  for (const href of ['/', '/#team', '/work', '/work/#top', '/journal/first-post', '/media/a.png', '/forms/01AB', '/feed.xml', 'https://a.test/nope', 'work', '']) {
    expect(addressHint(href, known), href).toBe('');
  }
  expect(addressHint('/nope', undefined)).toBe('');
});

afterEach(() => vi.unstubAllGlobals());

it('knows every live page, also the one it asks the server about', async () => {
  const answers: Record<string, unknown> = {
    '/api/editor/dashboard/pages': { pages: [{ id: 'p1' }, { id: 'p2' }] },
    '/api/editor/pages/p1/live': { path: '/old-name/' },
    '/api/editor/pages/p1/link-targets': { current: 'new-name', published: ['', 'work'], drafts: ['soon'], redirects: ['before'] },
  };
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => new Response(JSON.stringify(answers[url])));
  const { live, drafts } = await loadAddresses(new AbortController().signal);
  expect([...live].sort()).toEqual(['', 'before', 'old-name', 'work']);
  expect([...drafts].sort()).toEqual(['new-name', 'soon']);
});
