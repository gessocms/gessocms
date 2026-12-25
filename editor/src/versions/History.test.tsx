// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { History, type VersionRow } from './History';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
HTMLElement.prototype.scrollIntoView ??= () => {};

it('leads from a copy to the suggestion that was kept then, and says how the live version comes back', async () => {
  const versions: VersionRow[] = [
    { id: 'c', name: '', kind: 'published', author: 'Rita', created_at: 3000 },
    { id: 'b', name: 'Before a suggestion was kept', kind: 'safety', author: 'Rita', created_at: 2000, suggestion: 'CHANGE' },
  ];
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(
    <History<string>
      rows={async () => ({ versions })} read={async ({ id }) => id} view={(_, after) => after} live now="draft"
      restore={{ label: 'Restore', run: async () => {} }}
      picks={{ of: () => [{ id: 'x', title: 'Heading', said: '' }], label: String }}
      close={() => {}}
    />, host));
  const buttons = () => [...host.querySelectorAll('button')].map((b) => b.textContent);
  await vi.waitFor(() => expect(host.textContent).toContain('Visitors see this version. “Back to what is live”'));
  expect(buttons()).not.toContain('Restore');
  expect(host.querySelector('a')).toBeNull();
  await act(() => void host.querySelector('[role=listbox]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })));
  await vi.waitFor(() => expect(buttons()).toContain('Restore'));
  expect(host.querySelector('a')!.getAttribute('href')).toBe('?change=CHANGE');
  expect(host.textContent).not.toContain('Visitors see this version');
});
