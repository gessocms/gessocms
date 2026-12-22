// @vitest-environment jsdom
import { act } from 'preact/test-utils';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { write, type Place, type Writing } from './inPlace';

let open: Writing | undefined;
const tools = () => document.querySelector('#tools')!.shadowRoot!;
const change = vi.fn();
const undo = vi.fn();
const leave = vi.fn();

async function start(html: string, more: Partial<Place> = {}) {
  document.body.innerHTML = `<div id="page"><div data-node-id="t" class="gesso-rich" style="color:red">${html}</div></div><div id="tools"></div>`;
  const block = document.querySelector<HTMLElement>('[data-node-id]')!;
  await act(() => {
    open = write({
      block, html, at: null, change, undo, leave,
      tools: document.querySelector<HTMLElement>('#tools')!,
      frame: () => Object.assign(document.createElement('div'), { className: 'gesso-embed' }),
      ask: async () => null,
      upload: async () => ({ src: '/media/x.png' }) as never,
      settled: () => {},
      ...more,
    });
  });
  return block;
}
const type = (block: HTMLElement, text: string) => act(() => block.querySelector('p')!.append(text));
const press = (on: EventTarget, key: string, init: KeyboardEventInit = {}) => {
  const e = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, composed: true, ...init });
  void act(() => void on.dispatchEvent(e));
  return e;
};

beforeAll(() => {
  HTMLElement.prototype.showPopover ??= function (this: HTMLElement) {
    this.removeAttribute('popover');
  };
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});
afterEach(() => {
  void act(() => open?.stop());
  vi.clearAllMocks();
});

describe('writing in the place of the text', () => {
  it('uses the element of the page and keeps the tools apart from it', async () => {
    const block = await start('<p>One</p><h2>Two</h2>');
    expect(block.isConnected && block.getAttribute('role')).toBe('textbox');
    expect(block.className).toContain('gesso-rich');
    expect(block.querySelector('h2')?.textContent).toBe('Two');
    expect(document.querySelectorAll('.rt')).toHaveLength(0);
    expect(tools().querySelector('.rt--page')).not.toBeNull();
    // It has no window of its own to grow into.
    expect(press(block, 'f', { ctrlKey: true, shiftKey: true }).defaultPrevented).toBe(false);
  });

  it('shows one line as the paragraph it is published as, until there is more', async () => {
    const block = await start('One <b>line</b>');
    expect(block.className).toContain('rt-line');
    expect(block.className).not.toContain('gesso-rich');
    await type(block, '!');
    await vi.waitFor(() => expect(change).toHaveBeenCalledWith('One <strong>line!</strong>', 9));
    void act(() => open!.show('<p>One</p><p>Two</p>'));
    expect(block.className).toContain('gesso-rich');
    expect(change).toHaveBeenCalledOnce();
  });

  it('leaves undo to the page, but not while an address is typed', async () => {
    const block = await start('<p>One</p>');
    expect(press(block, 'z', { ctrlKey: true }).defaultPrevented).toBe(true);
    press(block, 'z', { ctrlKey: true, shiftKey: true });
    expect(undo.mock.calls).toEqual([[false], [true]]);
    press(block, 'k', { ctrlKey: true });
    const input = tools().querySelector('input[type=text], input:not([type])')!;
    press(input, 'z', { ctrlKey: true });
    expect(undo).toHaveBeenCalledTimes(2);
  });

  it('is left with Escape, which first closes what is open', async () => {
    const block = await start('<p>One</p>');
    press(block, 'k', { ctrlKey: true });
    press(tools().querySelector('input:not([type=file])')!, 'Escape');
    expect(tools().querySelector('form')).toBeNull();
    expect(leave).not.toHaveBeenCalled();
    press(block, 'Escape');
    await vi.waitFor(() => expect(leave).toHaveBeenCalledOnce());
  });

  it('sends its forms, which the sandbox of the canvas would drop', async () => {
    const block = await start('<p>One</p>');
    press(block, 'k', { ctrlKey: true });
    const form = tools().querySelector('form')!;
    const native = vi.fn();
    form.addEventListener('submit', native);
    expect(press(form.querySelector('input')!, 'Enter').defaultPrevented).toBe(true);
    expect(native).toHaveBeenCalledOnce();
  });

  it('takes nothing with it when it stops', async () => {
    const block = await start('<p>One</p>');
    void act(() => open!.stop());
    expect(tools().childNodes).toHaveLength(0);
    expect(block.isConnected).toBe(true);
  });
});
