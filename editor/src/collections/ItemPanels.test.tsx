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

it('leads whoever may change it to the menu for a link that is not in the item', async () => {
  const message = 'The menu, header or footer of the site links to missing pages (/x/).';
  const host = await show(200, { path: null, drafts: [], findings: [{ code: 'site_links', level: 'note', title: 'Site menu', message }] });
  expect(host.querySelector('li a')).toBeNull();
  vi.stubGlobal('__gesso', { permissions: ['manageAppearance'] });
  const allowed = await show(200, { path: null, drafts: [], findings: [{ code: 'site_links', level: 'note', title: 'Site menu', message }] });
  vi.stubGlobal('__gesso', undefined);
  expect(allowed.querySelector('li a')!.getAttribute('href')).toBe('?tab=Navigation');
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

it('sends a draft with a note, and keeps the note when that fails', async () => {
  Object.assign(HTMLDialogElement.prototype, { showModal(this: HTMLDialogElement) { this.open = true; }, close() {} });
  const send = vi.fn(async (_: string) => 'The connection was lost.' as string | undefined);
  const host = document.body.appendChild(document.createElement('div'));
  const item = { id: 'i', collection: { name: 'Posts', singular_name: 'Post' } };
  await act(() => render(<ItemPanel {...({ what: 'note', item, send, close() {} } as unknown as Parameters<typeof ItemPanel>[0])} />, host));
  const note = host.querySelector('textarea')!;
  expect([document.activeElement, note.labels![0].textContent]).toEqual([note, 'Note for the reviewer']);
  const button = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Send for review')!;
  expect(button.disabled).toBe(true);
  await act(() => {
    note.value = ' Is the price right? ';
    note.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await act(async () => void host.querySelector('form')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })));
  expect(send).toHaveBeenCalledWith('Is the price right?');
  expect(host.querySelector('[role=alert]')!.textContent).toBe('The connection was lost.');
  expect(host.querySelector('textarea')!.value).toBe(' Is the price right? ');
  await act(() => render(null, host));
});
