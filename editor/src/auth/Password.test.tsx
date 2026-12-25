// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { Password } from './Password';

let host: HTMLElement;
afterEach(() => { render(null, host); host.remove(); vi.unstubAllGlobals(); });

it('offers the provider only while the reset link still works', async () => {
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify({ recoveryKey: 'made-up-key', signInAs: 'ed@x.test' })));
  host = document.body.appendChild(document.createElement('div'));
  const instead = <button type="button">Connect Corp instead</button>;
  act(() => render(<Password mode="recover" resetKey="made-up" instead={instead} back={() => {}} refused={() => {}} />, host));
  expect(host.querySelector('h1')!.textContent).toBe('Choose a new password');
  expect(host.textContent).toContain('Connect Corp instead');
  for (const name of ['password', 'confirm']) host.querySelector<HTMLInputElement>(`[name=${name}]`)!.value = 'long enough for this test';
  await act(async () => { host.querySelector('form')!.dispatchEvent(new Event('submit', { cancelable: true })); });
  await vi.waitFor(() => expect(host.querySelector('h1')!.textContent).toBe('Save your recovery key'));
  expect(host.textContent).not.toContain('Connect Corp instead');
});

it('sends a link by mail, says nothing about who has an account, and keeps the recovery key as a way', async () => {
  const asked: unknown[] = [];
  vi.stubGlobal('fetch', async (path: string, init: RequestInit) => {
    asked.push([path, JSON.parse(String(init.body))]);
    return new Response(JSON.stringify({ ok: true }), { status: 202 });
  });
  host = document.body.appendChild(document.createElement('div'));
  const show = (byMail?: string) => act(() => render(<Password key={String(byMail)} mode="recover" resetKey="" byMail={byMail} back={() => {}} refused={() => {}} />, host));
  show();
  expect(host.querySelector('[name=key]')).not.toBeNull();
  show('eve@x.test');
  expect(host.querySelector('[name=key]')).toBeNull();
  await act(async () => { host.querySelector('form')!.dispatchEvent(new Event('submit', { cancelable: true })); });
  await vi.waitFor(() => expect(host.querySelector('h1')!.textContent).toBe('Look into your mail'));
  expect(asked).toEqual([['/api/auth/password/forgot', { email: 'eve@x.test' }]]);
  expect(host.textContent).toContain('If eve@x.test has an account here');
  show('');
  const other = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Use a recovery key')!;
  act(() => other.click());
  expect(host.querySelector('[name=key]')).not.toBeNull();
});
