// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { ItemList } from './ItemList';

it('does not call a list new while its only post is in the trash', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  const collection = { id: 'c', site_id: 's', name: 'Posts', singular_name: 'Post', route: 'blog', fields: [] };
  const counts = { total: 0, live: 0, draft: 0, published: 0, changed: 0, scheduled: 0, trashed: 1 };
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.includes('/rows') ? { rows: [], total: 0, counts, refs: [], media: [] } : /collections\/c$/.test(url) ? collection : { people: [], views: [] }));
  history.replaceState(null, '', '?collection=c');
  const host = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<ItemList siteId="s" id="c" />, host));
  await vi.waitFor(() => expect(host.querySelector('.list-empty')).not.toBeNull());
  const empty = host.querySelector('.list-empty')!;
  expect(empty.textContent).toContain('One is in the trash. You can bring it back.');
  expect(empty.textContent).not.toContain('yet');
  await act(async () => empty.querySelector('button')!.click());
  expect(new URLSearchParams(location.search).get('state')).toBe('trashed');
  await act(() => render(null, host));
  vi.unstubAllGlobals();
});
