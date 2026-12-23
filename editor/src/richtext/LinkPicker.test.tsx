// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { LinkPicker } from './LinkPicker';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => { render(null, host); vi.unstubAllGlobals(); });

it('finds a page by name with the keyboard, or leaves room for another address', async () => {
  vi.stubGlobal('fetch', async (url: string) => Response.json(
    url.includes('/find') ? { items: [{ id: 'i', title: 'Tides', path: '/blog/tides/', state: 'draft' }] }
      : url.includes('/pages') ? { pages: [['h', 'Start', ''], ['a', 'About us', 'about']].map(([id, title, slug]) => ({ id, title, slug, site_id: 's', updated_at: 1 })), next_after: null }
      : { sites: [{ id: 's', name: 'Site', domain: 'x', created_at: 1 }] },
  ));
  const pick = vi.fn(), type = vi.fn();
  await act(() => render(<LinkPicker onPick={pick} onClose={() => {}} onType={type} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('li button')).toHaveLength(3));
  expect(host.querySelector('li')!.textContent).toBe('Start (home page)/');
  const press = (key: string) => act(() => void document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
  await press('ArrowDown');
  await press('ArrowDown');
  await press('ArrowDown');
  await press('ArrowDown');
  expect(document.activeElement!.textContent).toBe('Tides (draft)/blog/tides/');
  await press('ArrowUp');
  act(() => (document.activeElement as HTMLElement).click());
  expect(pick).toHaveBeenCalledWith({ href: '/about', label: 'About us' });
  act(() => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Type an address')!.click());
  expect(type).toHaveBeenCalled();
});
