// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { GessoHost } from '../state';
import { Bar } from './Bar';

let place: HTMLElement;
beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 0, 1, 13, 32) }));
afterEach(() => { act(() => render(null, place)); place.remove(); vi.useRealTimers(); });

function editorAt(page: string, root?: object) {
  let changed = false;
  const listeners = new Set<() => void>();
  const store = { getState: () => ({ page: { id: page, root } }), canUndo: () => changed, subscribe: (fn: () => void) => { listeners.add(fn); return () => listeners.delete(fn); } };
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

it('says this is a playground and how soon it resets, with install and cloud', () => {
  const host = { store: { getState: () => ({ page: { id: 'prices' } }), canUndo: () => false, subscribe: () => () => {} }, useDoc: (pick: (state: unknown) => unknown) => pick({ page: { id: 'prices' } }) } as unknown as GessoHost;
  place = document.body.appendChild(document.createElement('div'));
  act(() => render(<Bar until={Date.now() + 3_600_000} page="prices" host={host} playground />, place));
  expect(place.textContent).toContain('This is a playground. It resets in 60 minutes.');
  expect(place.textContent).not.toContain('Click a price');
  const links = [...place.querySelectorAll<HTMLAnchorElement>('.button')];
  expect(links.map((a) => [a.textContent, a.href])).toEqual([
    ['Install free', 'https://github.com/gessocms/gessocms'],
    ['Get GessoCMS Cloud', 'https://gessocms.com/'],
  ]);
});

describe('on a phone', () => {
  const price = { id: 'n1', type: 'heading', props: { text: '€14', level: 3 }, children: [] };
  const post = vi.fn();
  let frame: HTMLIFrameElement;
  const at = (y: number) => act(() => void dispatchEvent(new MessageEvent('message', { source: frame.contentWindow, data: { type: 'gesso:act', what: 'at', id: 'n1', x: 24, y, width: 40, height: 30 } })));
  beforeEach(() => {
    vi.stubGlobal('matchMedia', () => ({ matches: true }));
    frame = document.body.appendChild(Object.assign(document.createElement('iframe'), { className: 'canvas-frame' }));
    Object.defineProperty(frame, 'contentWindow', { value: { postMessage: post } });
    frame.getBoundingClientRect = () => ({ top: 68 }) as DOMRect;
  });
  afterEach(() => { frame.remove(); post.mockClear(); vi.unstubAllGlobals(); });

  it('brings the first price above the bar, once, and speaks of a finger', () => {
    editorAt('prices', { id: 'r', type: 'page', props: {}, children: [{ id: 't', type: 'text', props: { text: 'From €9' }, children: [] }, price] });
    expect(place.textContent).toContain('Tap a price and change it.');
    place.querySelector<HTMLElement>('.demo-bar')!.getBoundingClientRect = () => ({ top: 700 }) as DOMRect;
    act(() => void vi.advanceTimersByTime(250));
    expect(post).toHaveBeenLastCalledWith({ type: 'gesso:where', id: 'n1' }, '*');
    at(624);
    expect(post).toHaveBeenLastCalledWith({ type: 'gesso:scroll', by: 68 + 624 + 30 + 24 - 700 }, '*');
    const said = post.mock.calls.length;
    act(() => void vi.advanceTimersByTime(5000));
    at(624);
    expect(post).toHaveBeenCalledTimes(said);
  });

  it('leaves the page where it is when the price can be seen', () => {
    editorAt('prices', price);
    place.querySelector<HTMLElement>('.demo-bar')!.getBoundingClientRect = () => ({ top: 700 }) as DOMRect;
    at(300);
    expect(post).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'gesso:scroll' }), '*');
  });
});
