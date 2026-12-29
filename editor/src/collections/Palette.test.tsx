// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { keepTyping } from '../ui/early';
import { inMenu } from './commands';
import { Palette } from './Palette';

it('has what was typed before it was there', async () => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  Element.prototype.scrollIntoView = () => {};
  vi.stubGlobal('fetch', async () => Response.json({ items: [], collections: [], hits: [], next: null, searched: { read: 0, all: 0 } }));
  const press = (key: string, more = {}) => dispatchEvent(new KeyboardEvent('keydown', { key, cancelable: true, ...more }));
  const shortcut = vi.fn();
  addEventListener('keydown', shortcut);
  const typed = keepTyping();
  for (const key of ['Shift', 'P', 'r', 'i']) press(key);
  press('c', { metaKey: true });
  const host = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<Palette siteId="s" close={() => {}} newPage={() => {}} typed={typed} />, host));
  expect(host.querySelector('input')!.value).toBe('Pri');
  expect(shortcut.mock.calls.map(([event]) => event.key)).toEqual(['Shift', 'c']);
  press('x');
  expect(shortcut).toHaveBeenCalledTimes(3);
  await act(() => render(null, host));
  vi.unstubAllGlobals();
});

it('knows from the menu which screens somebody has', () => {
  expect(inMenu('s', 'Other sites')).toBe(false);
  localStorage.setItem('gesso:menu:s', JSON.stringify({ name: 'Bea', entries: [{ id: 'Overview' }, { id: 'Other sites' }] }));
  expect([inMenu('s', 'Other sites'), inMenu('t', 'Other sites')]).toEqual([true, false]);
  localStorage.clear();
});
