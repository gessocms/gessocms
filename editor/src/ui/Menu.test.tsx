// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Menu } from './Menu';

let host: HTMLElement;
beforeEach(() => { host = document.body.appendChild(document.createElement('div')); });
afterEach(() => { render(null, host); host.remove(); vi.unstubAllGlobals(); });

it('goes to its first entry, unless somebody is in the list already', () => {
  const frames: (() => void)[] = [];
  vi.stubGlobal('requestAnimationFrame', (then: () => void) => frames.push(then));
  const frame = () => frames.splice(0).forEach((then) => then());
  act(() => render(<Menu label="More"><button type="button">One</button><button type="button">Two</button></Menu>, host));
  // jsdom has no popovers, and focuses nothing in one that is closed.
  host.querySelector('.menu')!.removeAttribute('popover');
  const open = () =>
    act(() => { host.querySelector('.menu')!.dispatchEvent(Object.assign(new Event('toggle'), { newState: 'open' })); });
  const [, one, two] = (open(), host.querySelectorAll('button'));
  frame();
  expect(document.activeElement).toBe(one);
  one!.blur();
  open();
  two!.focus();
  frame();
  expect(document.activeElement).toBe(two);
});
