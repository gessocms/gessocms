// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import type { Data } from './Appearance';
import { LookHistory, partsThatDiffer } from './LookHistory';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

HTMLElement.prototype.scrollIntoView ??= () => {};

const look = (more: Partial<Data> = {}): Data => ({ revision: 3, look: 1, links: [{ label: 'Home', href: '/', depth: 0 }], theme: null, ...more });

it('names the parts of a look that differ', () => {
  expect(partsThatDiffer(look(), look({ revision: 9 }))).toEqual([]);
  expect(partsThatDiffer(look(), look({ links: [], footer: { show: true, text: 'Hi', menu: false } }))).toEqual(['Footer']);
  const around = { header: [], footer: ['p'] }, design = { space: [{ id: 'wide', name: 'Wide', value: '96px' }] };
  expect(partsThatDiffer(look(), look({ around, design }))).toEqual(['Names and styles (Wide)', 'Shared parts at the top and bottom']);
});

it('goes through earlier looks with the keyboard and brings one back', async () => {
  globalThis.__gesso!.permissions = ['manageAppearance'];
  const versions = ['c', 'b', 'a'].map((id, i) => ({ id, name: '', kind: 'published', author: 'Ana', created_at: 1000 - i }));
  const looks: Record<string, Data> = {
    a: look({ links: [] }), b: look({ links: [], footer: { show: true, text: 'Old line', menu: false } }), c: look(),
  };
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'POST') {
      sent.push([url, JSON.parse(init.body as string)]);
      return Response.json(look({ revision: 4 }));
    }
    const id = url.split('/').pop()!;
    return Response.json(id === 'versions' ? { versions } : looks[id]);
  });
  const restored = vi.fn(), host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<LookHistory siteId="s" now={look()} restored={restored} close={() => {}} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('[role=option]')).toHaveLength(3));
  const list = host.querySelector<HTMLElement>('[role=listbox]')!;
  await vi.waitFor(() => expect(document.activeElement).toBe(list));
  await vi.waitFor(() => expect(host.querySelector('.look-samples')).toBeTruthy());
  expect([...host.querySelectorAll('button')].some((b) => b.textContent === 'Bring this look back')).toBe(false);
  const press = (key: string) => act(() => void list.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })));
  expect(host.querySelector('[role=option] .g-badge')!.textContent).toBe('Visitors see now');
  await press('ArrowDown');
  expect(host.querySelector('[aria-selected=true]')!.id).toBe(list.getAttribute('aria-activedescendant'));
  await vi.waitFor(() => expect(host.textContent).toContain('Old line'));
  expect(host.textContent).toContain('Different: Footer');
  // The menu stays, so it is shown as it is today.
  expect(host.querySelectorAll('.look-sample li')).toHaveLength(2);
  await press('End');
  await vi.waitFor(() => expect(host.textContent).toContain('This is the first version'));
  await press('Home');
  await press('ArrowUp');
  await press('ArrowDown');
  await vi.waitFor(() => expect(host.textContent).toContain('Old line'));
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Bring this look back')!.click());
  await vi.waitFor(() => expect(restored).toHaveBeenCalled());
  expect(sent).toEqual([['/api/editor/sites/s/appearance/versions/b/restore', { revision: 3 }]]);
  render(null, host);
  vi.unstubAllGlobals();
});
