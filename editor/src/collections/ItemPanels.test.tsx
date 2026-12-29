// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { Notices } from '../ui/notice';
import { ItemChanges, ItemPanel } from './ItemPanels';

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
  await act(() => render(<ItemPanel {...({ what: 'note', item, people: [{ id: 'r', name: 'Rita' }], send, close() {} } as unknown as Parameters<typeof ItemPanel>[0])} />, host));
  const note = host.querySelector('textarea')!;
  expect([document.activeElement, note.labels![0].textContent]).toEqual([note, 'Note for the reviewer']);
  const button = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Send for review')!;
  expect(button.disabled).toBe(false);
  await act(() => host.querySelector<HTMLInputElement>('input[type=checkbox]')!.click());
  await act(() => {
    note.value = ' Is the price right? ';
    note.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await act(async () => void host.querySelector('form')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })));
  expect(send).toHaveBeenCalledWith('Is the price right?', { reviewers: ['r'], due: '' });
  expect(host.querySelector('[role=alert]')!.textContent).toBe('The connection was lost.');
  expect(host.querySelector('textarea')!.value).toBe(' Is the price right? ');
  await act(() => render(null, host));
});

it('offers to publish a live post again that comes back from the trash as a draft', async () => {
  Object.assign(HTMLDialogElement.prototype, { showModal(this: HTMLDialogElement) { this.open = true; }, close() {} });
  globalThis.__gesso!.permissions = ['delete', 'publish'];
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => (init?.method === 'DELETE' ? new Response(null, { status: 204 }) : Response.json({ referrers: [] })));
  const host = document.body.appendChild(document.createElement('div'));
  const item = { id: 'i', doc: { title: 'Soup', live: true }, collection: { id: 'c', site_id: 's', name: 'Posts', singular_name: 'Post' } };
  const show = (more: object) => act(async () => render(<><ItemPanel {...({ what: 'trash', item, trashed() {}, close() {}, ...more } as unknown as Parameters<typeof ItemPanel>[0])} /><Notices /></>, host));
  await show({});
  const press = (name: string) => act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === name)!.click());
  await vi.waitFor(() => expect(host.querySelector<HTMLButtonElement>('.g-button--danger')!.disabled).toBe(false));
  await press('Move to trash');
  await vi.waitFor(() => expect(host.querySelector('.notice')!.textContent).toContain('Undo'));
  await press('Undo');
  await vi.waitFor(() => expect(host.querySelector('.notice')!.textContent).toContain('is back as a draft. Visitors do not see it.'));
  await press('Publish it again');
  expect(location.search).toBe('?item=i&review=1');
  await act(() => render(null, host));
  vi.unstubAllGlobals();
});

it('compares a draft with what is online, and with what somebody approved last', async () => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/looked') ? null : url.endsWith('/approved') ? { slug: 'soup', data: { title: 'Soup of the day' }, seo: {}, by: 'Cem', at: 1 } : {}));
  const host = document.body.appendChild(document.createElement('div'));
  const doc = { title: 'Best soup', slug: 'soup', data: { title: 'Best soup' }, seo: {}, revision: 3, live: { slug: 'soup', data: { title: 'Soup' }, seo: {} } };
  const item = { id: 'i', doc, refs: new Map(), media: new Map(), collection: { id: 'c', site_id: 's', name: 'Posts', singular_name: 'Post', fields: [{ key: 'title', label: 'Title', type: 'text' }] } };
  await act(async () => render(<ItemChanges item={item as unknown as Parameters<typeof ItemChanges>[0]['item']} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('[role=tab]')).toHaveLength(2));
  expect(host.querySelector('del, ins')!.closest('li')!.textContent).not.toContain('of the day');
  await act(() => host.querySelectorAll<HTMLElement>('[role=tab]')[1]!.click());
  expect(host.querySelectorAll('[role=tab]')[1]!.textContent).toBe('What Cem approved');
  expect(host.querySelector('h3')!.textContent).toBe('One change since it was approved');
  expect(host.querySelector('.differences')!.textContent).toContain('of the day');
  await act(() => render(null, host));
  vi.unstubAllGlobals();
});

it('starts a second round with what is new since the last look, beside what was asked for', async () => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/looked') ? { slug: 'soup', data: { title: 'Soup' }, seo: {}, by: 'Bea', you: true, note: 'Which soup?', at: 1 } : null));
  const host = document.body.appendChild(document.createElement('div'));
  const doc = { title: 'Leek soup', slug: 'soup', data: { title: 'Leek soup' }, seo: {}, revision: 3, live: null };
  const item = { id: 'i', doc, refs: new Map(), media: new Map(), collection: { id: 'c', site_id: 's', name: 'Posts', singular_name: 'Post', fields: [{ key: 'title', label: 'Title', type: 'text' }] } };
  await act(async () => render(<ItemChanges item={item as unknown as Parameters<typeof ItemChanges>[0]['item']} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('[role=tab]')).toHaveLength(2));
  expect(host.querySelector('[role=tab][aria-selected=true]')!.textContent).toBe('Since your last look');
  expect(host.querySelector('.changes-asked')!.textContent).toBe('You asked for changes: Which soup?');
  expect(host.querySelector('ins')!.textContent).toContain('Leek');
  expect(host.querySelector('h3')!.textContent).toBe('One change since then');
  // Nobody sees it yet: there is nothing online to hold it beside.
  await act(() => host.querySelectorAll<HTMLElement>('[role=tab]')[1]!.click());
  expect(host.textContent).toContain('everything in it is new');
  await act(() => render(null, host));
  vi.unstubAllGlobals();
});
