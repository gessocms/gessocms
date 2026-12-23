// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { Findings, ItemPanel } from './ItemPanels';

const show = async (status: number, body: unknown) => {
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } }));
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Findings id="i" revision={3} chosen={new Set()} />, host));
  await vi.waitFor(() => expect(host.textContent).not.toContain('Checking'));
  return host;
};

it('says what a visitor would notice, and leaves what stops it to the fields', async () => {
  const host = await show(200, {
    path: '/blog/soup/',
    drafts: [],
    findings: [
      { code: 'required', level: 'stop', title: 'Title', message: 'This is needed.' },
      { code: 'link_missing', level: 'warn', title: 'Links', message: '/gone/ leads nowhere.' },
    ],
  });
  expect([...host.querySelectorAll('li')].map((li) => li.textContent)).toEqual(['Links /gone/ leads nowhere.']);
  expect(host.querySelector('a')!.getAttribute('href')).toBe('/api/editor/items/i/preview');
});

it('says so when the page could not be checked', async () => {
  expect((await show(500, { error: 'internal', message: 'no' })).textContent).toBe('Couldn’t check the finished page.');
});

it('previews an item in the built-in layout, or says that the collection has no pages', async () => {
  Object.assign(HTMLDialogElement.prototype, { showModal() {}, close() {} });
  const preview = async (route: string | null) => {
    const host = document.body.appendChild(document.createElement('div'));
    const item = { id: 'i', flush: async () => {}, doc: { title: 'Soup' }, collection: { id: 'c', name: 'Posts', singular_name: 'Post', route, fields: [] } };
    await act(() => render(<ItemPanel {...({ what: 'preview', item, close() {} } as unknown as Parameters<typeof ItemPanel>[0])} />, host));
    await act(async () => {});
    return host;
  };
  const frame = (await preview('blog')).querySelector('iframe')!;
  expect([frame.getAttribute('src'), frame.getAttribute('sandbox')]).toEqual(['/api/editor/items/i/preview', '']);
  const none = await preview(null);
  expect(none.querySelector('iframe')).toBeNull();
  expect(none.textContent).toContain('Posts have no pages of their own.');
});
