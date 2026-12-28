// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { LinkFor } from './Asks';
import { format, link } from './format';
import type { Stage } from './stage';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
afterEach(() => (document.body.replaceChildren(), vi.unstubAllGlobals()));

function line(html: string, writing = 'line', answer: object = {}) {
  const el = document.body.appendChild(document.createElement('p'));
  el.innerHTML = html;
  Object.assign(el, { contentEditable: 'true' });
  const asked: unknown[] = [];
  const stage = {
    now: () => ({ id: 'a', writing }), find: () => el,
    ask: async (...what: unknown[]) => (asked.push(what), answer),
  } as unknown as Stage;
  const ran: unknown[] = [];
  Object.assign(document, { execCommand: (...all: unknown[]) => ran.push(all), queryCommandState: () => false });
  return { el, stage, asked, ran };
}

it('puts the address that somebody chose on the words that were selected', async () => {
  const { el, stage, asked, ran } = line('Bread and rolls', 'line', { value: { href: '/rolls' } });
  getSelection()!.setBaseAndExtent(el.firstChild!, 10, el.firstChild!, 15);
  const going = link(stage);
  // The chooser takes the focus, and the browser may forget the selection.
  getSelection()!.removeAllRanges();
  await going;
  expect(asked).toEqual([['link', { href: '' }]]);
  expect(String(getSelection())).toBe('rolls');
  expect(ran).toEqual([['createLink', false, '/rolls']]);
});

it('names the address of a link, takes it away, and leaves it when nobody chose', async () => {
  const { el, stage, asked, ran } = line('See <a href="/old">the rolls</a>', 'line', { value: { href: '' } });
  getSelection()!.collapse(el.querySelector('a')!.firstChild, 3);
  await link(stage);
  expect(asked).toEqual([['link', { href: '/old' }]]);
  expect(String(getSelection())).toBe('the rolls');
  expect(ran).toEqual([['unlink', false, '']]);
  stage.ask = async () => ({});
  await link(stage);
  expect(ran).toHaveLength(1);
});

it('shows its tools for selected words only, and never in the label of a button', () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false }));
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
  vi.stubGlobal('DOMRect', class {});
  Range.prototype.getBoundingClientRect = () => ({ top: 100, bottom: 120, left: 10, width: 50 }) as DOMRect;
  const { el, stage } = line('Bread');
  const make = (name: string) => Object.assign(document.createElement('button'), { name });
  const { bar, paint } = format(stage, make, () => 1);
  getSelection()!.collapse(el.firstChild, 2);
  paint();
  expect(bar.hidden).toBe(true);
  getSelection()!.selectAllChildren(el);
  paint();
  expect(bar.hidden).toBe(false);
  Object.assign(el, { contentEditable: 'plaintext-only' });
  paint();
  expect(bar.hidden).toBe(true);
});

it('asks for an address in a form of its own, and takes only what can be a link', async () => {
  vi.stubGlobal('fetch', async () => Response.json({ sites: [], pages: [], items: [], media: [] }));
  const replies: object[] = [];
  const host = document.body.appendChild(document.createElement('div'));
  act(() => render(<LinkFor href="https://old.example/" reply={(value) => replies.push(value)} />, host));
  const button = (text: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === text)!;
  const type = async (value: string) => {
    const input = document.querySelector<HTMLInputElement>('input')!;
    await act(async () => void ((input.value = value), input.dispatchEvent(new Event('input', { bubbles: true }))));
    await act(async () => void document.querySelector('form')!.requestSubmit());
  };
  expect(document.querySelector('input')!.value).toBe('https://old.example/');
  await type('javascript:alert(1)');
  expect(document.querySelector('[role=alert]')).toBeTruthy();
  await type('example.org');
  await act(async () => button('Remove link').click());
  expect(replies).toEqual([{ value: { href: 'https://example.org' } }, { value: { href: '' } }]);
  act(() => render(<LinkFor key="new" href="" reply={() => {}} />, host));
  await vi.waitFor(() => expect(document.querySelector('.rt-picker')).toBeTruthy());
  await act(async () => button('Type an address').click());
  expect(document.querySelector('.rt-picker')).toBeNull();
  act(() => render(null, host));
});
