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
