// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import type { Collection } from './model';
import { CollectionSettings } from './Settings';

vi.mock('../state/role', async (all) => ({ ...(await all<object>()), can: () => true }));

const was = {
  id: 'c', site_id: 's', name: 'Posts', slug: 'posts', singular_name: 'Post', description: '', route: 'blog', template_page_id: null, title_field: null,
  settings: { seo: { title: null, description: null, image: null }, sort: [], feed: false, feed_full: false, public_api: true }, fields: [], items: 0, live: 0,
} as unknown as Collection;

it('sends what was changed here and leaves what a colleague saved meanwhile', async () => {
  const sent: unknown[] = [];
  // Since this screen was opened a colleague changed the description and closed the API.
  const now = { ...was, description: 'By Dana', settings: { ...was.settings, public_api: false } };
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'PATCH') sent.push(JSON.parse(String(init.body)));
    return Response.json(url.includes('templates') ? { templates: [] } : now);
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<CollectionSettings collection={was} saved={() => {}} deleted={() => {}} />, host));
  const feed = [...host.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].find((box) => /RSS|feed/i.test(box.closest('label')!.textContent!))!;
  act(() => feed.click());
  await act(async () => { host.querySelector('form')!.requestSubmit(); await new Promise((done) => setTimeout(done, 20)); });
  expect(sent).toEqual([{ settings: { ...was.settings, public_api: false, feed: true } }]);
  render(null, host);
  vi.unstubAllGlobals();
});
