// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import type { SiteForm } from './Forms';
import { MessageList } from './Messages';

const host = document.createElement('div');
const form = { id: 'f', title: 'Contact', active: true, settings: null, fields: [{ label: 'Your name', kind: 'text', required: true }, { label: 'Email or telephone', kind: 'text', required: true }] } as SiteForm;
let asked: [string, any][] = [];
let mail = 'none';
let answers = ['Tom', 'tom@example.test'];

async function show(count: number, forms = [form]) {
  asked = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    asked.push([`${init?.method ?? 'GET'} ${url.replace('/api/editor/sites/s', '')}`, init?.body && JSON.parse(init.body as string)]);
    if (init?.method === 'POST') return new Response(null, { status: 204 });
    return Response.json({ messages: Array.from({ length: count }, (_, at) => ({ id: count - at, form: 'f', createdAt: 1, answers, read: false })), nextBefore: null, mail });
  });
  await act(() => render(<MessageList siteId="s" forms={forms} />, host));
  await vi.waitFor(() => expect(host.querySelector('.messages-mail')).not.toBeNull());
}
beforeEach(() => document.body.append(host));
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});
const click = (el: Element | null | undefined) => act(async () => (el as HTMLElement).click());

it('offers an answer by mail or a call for what came through the form of a starter', async () => {
  await show(1);
  await click(host.querySelector('.message-open'));
  expect(host.querySelector<HTMLAnchorElement>('.message-actions a')!.getAttribute('href')).toBe('mailto:tom@example.test');
  // Deleting stays the quiet one of the two.
  expect(host.querySelector('.message-actions button')!.className).toContain('ghost');
  render(null, host);
  answers = ['Tom', '0221 555 014'];
  await show(1);
  await click(host.querySelector('.message-open'));
  const call = host.querySelector<HTMLAnchorElement>('.message-actions a')!;
  expect([call.textContent, call.getAttribute('href')]).toEqual(['Call 0221 555 014', 'tel:0221555014']);
});

it('marks more messages as read than one request takes', async () => {
  await show(501);
  await click(host.querySelector('.messages-tools input'));
  await click([...host.querySelectorAll('.bulk-bar button')].find((one) => one.textContent === 'Mark as read'));
  await vi.waitFor(() => expect(host.querySelector('.is-new')).toBeNull());
  expect(asked.filter(([what]) => what.endsWith('/read')).map(([, body]) => body.ids.length)).toEqual([500, 1]);
});

it('says whether somebody hears of a message by mail', async () => {
  const said = () => host.querySelector('.messages-mail')!.textContent!.trim();
  await show(1);
  expect(said()).toBe('You get no mail when a message arrives. Set up mail');
  expect(host.querySelector('.messages-mail a')!.getAttribute('href')).toBe('?tab=Mail');
  render(null, host);
  mail = 'off';
  await show(1);
  expect(host.querySelector('.messages-mail a')!.getAttribute('href')).toBe('?tab=Account');
  render(null, host);
  const settings = { notifyEmail: 'shop@example.test', smtpHost: 'mail.example.test' } as SiteForm['settings'];
  await show(1, [{ ...form, settings }]);
  expect(said()).toBe('Each new message is mailed to shop@example.test.');
  render(null, host);
  await show(1, [{ ...form, settings }, { ...form, id: 'g', settings: { ...settings!, smtpHost: '' } }]);
  expect(said()).toContain('Each new message of “Contact” is mailed to shop@example.test.');
  expect(said()).toContain('You get no mail');
});
