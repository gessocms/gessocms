// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { PlaygroundBar } from './PlaygroundBar';

let place: HTMLElement;
beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 0, 1, 13, 32) }));
afterEach(() => { act(() => render(null, place)); place.remove(); vi.useRealTimers(); });

it('says this is a playground and how soon it resets, with install and cloud', () => {
  place = document.body.appendChild(document.createElement('div'));
  act(() => render(<PlaygroundBar until={Date.now() + 3_600_000} />, place));
  expect(place.textContent).toContain('This is a playground. It resets in 60 minutes.');
  const links = [...place.querySelectorAll<HTMLAnchorElement>('.button')];
  expect(links.map((a) => [a.textContent, a.href])).toEqual([
    ['Install free', 'https://github.com/gessocms/gessocms'],
    ['Get GessoCMS Cloud', 'https://gessocms.com/'],
  ]);
});

it('says the playground has ended when the time is over', () => {
  place = document.body.appendChild(document.createElement('div'));
  act(() => render(<PlaygroundBar until={Date.now() + 3_600_000} />, place));
  act(() => void vi.advanceTimersByTime(3_600_000));
  expect(place.textContent).toContain('This playground has ended.');
});
