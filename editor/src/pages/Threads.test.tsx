// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Threads } from './Threads';

const host = document.body.appendChild(document.createElement('div'));
const close = vi.fn();
vi.mock('../state/role', async (real) => ({ ...(await real<object>()), can: () => true }));

beforeEach(async () => {
  Element.prototype.scrollTo ??= () => {};
  vi.stubGlobal('requestAnimationFrame', (go: () => void) => (go(), 0));
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/people') ? { people: ['Ann', 'Anna Lee', 'Bo Andersson'].map((name) => ({ name })) } : { threads: [] }));
  const about = { url: '/threads', noun: 'page', part: 'block', labelOf: () => 'x', reveal: () => {}, save: async () => {}, hint: '' };
  await act(async () => render(<Threads about={about} onClose={close} />, host));
  await vi.waitFor(() => expect(host.querySelector('footer button')).toBeTruthy());
  await act(() => host.querySelector<HTMLElement>('footer button')!.click());
});
afterEach(() => { render(null, host); vi.unstubAllGlobals(); close.mockReset(); });

const box = () => host.querySelector('textarea')!;
const type = (text: string) => act(() => {
  box().value = text;
  box().setSelectionRange(text.length, text.length);
  box().dispatchEvent(new InputEvent('input', { bubbles: true }));
});
/** Whether the text box may still do what it does with this key. */
async function press(key: string, more: KeyboardEventInit = {}): Promise<boolean> {
  let free = true;
  await act(() => void (free = box().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...more }))));
  return free;
}
const marked = () => host.querySelector('[aria-selected=true]')?.textContent;

it('puts the highlighted person in with Enter or Tab', async () => {
  await type('Hi @an');
  expect(marked()).toBe('@Ann');
  expect(document.getElementById(box().getAttribute('aria-activedescendant')!)!.textContent).toBe('@Ann');
  expect(await press('Enter')).toBe(false);
  expect(box().value).toBe('Hi @Ann ');
  expect(host.querySelector('[role=listbox]')).toBeNull();
  expect(await press('Enter'), 'a new line again').toBe(true);

  await type('Hi @an');
  await press('ArrowDown');
  await press('ArrowDown');
  expect(marked()).toBe('@Bo Andersson');
  await press('ArrowDown');
  await press('ArrowUp');
  expect(await press('Tab')).toBe(false);
  expect(box().value).toBe('Hi @Bo Andersson ');
});

it('leaves keys alone that are not for the list', async () => {
  await type('Hi @Ann');
  expect(host.querySelector('[role=option]')!.textContent, 'a longer name is offered').toBe('@Anna Lee');
  expect(await press('Enter'), 'but the one that is there stays').toBe(true);
  await type('Hi @bo');
  expect(await press('Tab', { shiftKey: true })).toBe(true);
  expect(await press('Enter', { isComposing: true })).toBe(true);
  await press('Escape');
  expect(close, 'Escape closes the list first').not.toHaveBeenCalled();
  expect(host.querySelector('[role=listbox]')).toBeNull();
  expect(await press('Enter')).toBe(true);
  expect(box().value).toBe('Hi @bo');
});
