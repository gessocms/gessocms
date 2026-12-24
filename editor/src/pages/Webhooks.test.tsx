// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Webhooks } from './Webhooks';

let box: HTMLElement;
const hook = (more: object) => ({
  id: 'h1', url: 'https://hooks.slack.com/…9x7K', format: 'slack', events: ['page.published'], enabled: true, createdAt: 1, updatedAt: 1, ...more,
});

async function open(hooks: object[]) {
  vi.stubGlobal('fetch', async () => Response.json({ webhooks: hooks }));
  await act(() => render(<Webhooks />, box));
  await vi.waitFor(() => expect(box.textContent).not.toContain('Loading'));
  const label = hooks.length ? 'Edit' : 'New webhook';
  await act(() => [...box.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
}
beforeEach(() => { box = document.body.appendChild(document.createElement('div')); });
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const type = (url: string) => act(() => {
  const field = box.querySelector<HTMLInputElement>('input[type=url]')!;
  field.value = url;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
});
const format = () => box.querySelector('select')!;

it('follows the address until somebody chooses what is sent', async () => {
  await open([]);
  await type('https://hooks.slack.com/services/T/B/x');
  expect(format().value).toBe('slack');
  await type('https://shop.test/hook');
  expect(format().value, 'an address of no known room').toBe('gesso');
  await act(() => { format().value = 'discord'; format().dispatchEvent(new Event('change', { bubbles: true })); });
  await type('https://hooks.slack.com/services/T/B/x');
  expect(format().value, 'chosen by hand').toBe('discord');
});

it('sends events again when a chat room gives way to a service', async () => {
  await open([hook({})]);
  await type('https://shop.test/hook');
  expect(format().value).toBe('gesso');
  expect(box.querySelector('form')?.textContent).toContain('From the next event on');
});

it('keeps a format that was chosen earlier for another address', async () => {
  await open([hook({ url: 'https://chat.studio.test/…9x7K' })]);
  await type('https://chat.studio.test/new');
  expect(format().value).toBe('slack');
});
