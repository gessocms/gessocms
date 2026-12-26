// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { GessoHost } from '../state';
import { Bar } from './Bar';

let place: HTMLElement;
beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 0, 1, 13, 32) }));
afterEach(() => { act(() => render(null, place)); place.remove(); vi.useRealTimers(); });

function editorAt(page: string) {
  let changed = false;
  const listeners = new Set<() => void>();
  const store = { canUndo: () => changed, subscribe: (fn: () => void) => { listeners.add(fn); return () => listeners.delete(fn); } };
  const host = { store, useDoc: (pick: (state: unknown) => unknown) => pick({ page: { id: page } }) } as unknown as GessoHost;
  place = document.body.appendChild(document.createElement('div'));
  act(() => render(<Bar until={Date.now() + 3_600_000} page="prices" host={host} />, place));
  return { change: () => act(() => { changed = true; listeners.forEach((fn) => fn()); }), listeners };
}

it('says what to try first until something is changed, and when the copy ends', () => {
  const editor = editorAt('prices');
  expect(place.textContent).toContain('Click a price and change it.');
  expect(place.textContent).toMatch(/Only you see this copy\. It is deleted at (2:32\sPM|14:32)\./);
  expect(place.querySelector<HTMLAnchorElement>('.button')!.href).toBe('https://docs.gessocms.com/run/install/');
  editor.change();
  expect(place.textContent).not.toContain('Click a price');
  expect(place.textContent).toContain('Only you see this copy');
});

it('gives the hint only where there are prices', () => {
  editorAt('contact');
  expect(place.textContent).not.toContain('Click a price');
});

it('offers a new copy when the time is over', () => {
  editorAt('prices');
  act(() => void vi.advanceTimersByTime(3_600_000));
  expect(place.textContent).toContain('Your copy of the demo is gone.');
  expect(place.querySelector<HTMLAnchorElement>('.button')!.getAttribute('href')).toBe('/demo?again');
  expect(vi.getTimerCount()).toBe(0);
});
