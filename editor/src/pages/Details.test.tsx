// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Details } from './Details';

const host = document.createElement('div');
let known: object;
let sent: unknown[];
let waiting: string[];

beforeEach(() => {
  sent = [];
  waiting = [];
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  document.body.append(host);
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url.includes('dashboard/pages?status=changed')) return Response.json({ pages: waiting.map((id) => ({ id })), more: false });
    if (init?.method === 'POST') sent.push(JSON.parse(init.body as string));
    return Response.json(known);
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});
const show = () => act(async () => render(<Details siteId="s" />, host));

it('changes a detail in every place after the site went online', async () => {
  known = { own: [{ what: 'phone', text: '0555 0100', now: '0221 555 0142' }], facts: [{ what: 'hours', text: 'Every day' }] };
  await show();
  await vi.waitFor(() => expect(host.querySelectorAll('input')).toHaveLength(2));
  const [phone, hours] = host.querySelectorAll('input');
  expect([phone.value, hours.value]).toEqual(['0221 555 0142', '']);
  const button = host.querySelector<HTMLButtonElement>('button')!;
  const type = (input: HTMLInputElement, value: string) => act(() => {
    input.value = value;
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  // Emptied, it stays what visitors read.
  await type(phone, '');
  expect(button.disabled).toBe(true);
  await type(phone, '0221 555 0777');
  known = { own: [{ what: 'phone', text: '0555 0100', now: '0221 555 0777' }], facts: [] };
  await act(async () => host.querySelector('form')!.requestSubmit());
  await vi.waitFor(() => expect(host.querySelector('[role=status]')).not.toBeNull());
  expect(sent).toEqual([{ facts: [{ what: 'phone', was: '0555 0100', now: '0221 555 0777' }] }]);
  expect(host.querySelector('[role=status]')!.textContent).toContain('Visitors read it once you publish');
});

it('offers to publish the pages that wait for nothing else', async () => {
  known = { own: [{ what: 'phone', text: '0555 0100', now: '0221 555 0142' }], facts: [] };
  waiting = ['half-written'];
  await show();
  await vi.waitFor(() => expect(host.querySelectorAll('input')).toHaveLength(1));
  const phone = host.querySelector('input')!;
  await act(() => {
    phone.value = '0221 555 0777';
    phone.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  const { fetch } = globalThis;
  vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
    if (init?.method === 'POST') waiting = ['half-written', 'home', 'contact'];
    return fetch(url, init);
  });
  await act(async () => host.querySelector('form')!.requestSubmit());
  await vi.waitFor(() => expect(host.textContent).toContain('Publish these 2 pages'));
});

it('has a field for a mail address that the example has not got', async () => {
  const own = [{ what: 'phone', text: '0555 0100', now: '0221 555 0142' }];
  const mail = { what: 'mail', text: 'Your mail address' };
  known = { own, facts: [], asks: [mail] };
  await show();
  await vi.waitFor(() => expect(host.querySelectorAll('input')).toHaveLength(2));
  expect(host.textContent).toContain('Pages that say “Your mail address” get it');
  const field = host.querySelectorAll('input')[1];
  await act(() => {
    field.value = 'rosa@flowers.test';
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  known = { own: [...own, { ...mail, now: 'rosa@flowers.test' }], facts: [], asks: [] };
  await act(async () => host.querySelector('form')!.requestSubmit());
  // No draft has to have changed.
  await vi.waitFor(() => expect(host.querySelector('[role=status]')?.textContent).toBe('Saved for your pages and for every section you add.'));
  expect(sent).toEqual([{ facts: [{ what: 'mail', was: 'Your mail address', now: 'rosa@flowers.test' }] }]);
  expect([...host.querySelectorAll('input')].map(({ value }) => value)).toEqual(['0221 555 0142', 'rosa@flowers.test']);
});

it('is not there on a site without such details', async () => {
  known = { own: [], facts: [] };
  await show();
  await act(async () => {});
  expect(host.textContent).toBe('');
});
