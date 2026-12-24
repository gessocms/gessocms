// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { ItemPanel } from './ItemPanels';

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
