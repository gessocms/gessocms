// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Account } from './Account';

let host: HTMLElement;
beforeEach(() => { host = document.body.appendChild(document.createElement('div')); });
afterEach(() => { render(null, host); host.remove(); vi.unstubAllGlobals(); });

const links = async (more: object) => {
  const account = {
    name: 'ana', displayName: 'Ana', role: 'editor', email: null, keys: [], devices: [], sso: { label: 'Corp', connected: false }, ...more,
  };
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(account)));
  await act(async () => render(<Account inline close={() => {}} />, host));
  await vi.waitFor(() => expect(host.querySelector('.security-link')).not.toBeNull());
  return [...host.querySelectorAll('.security-link')].map((link) => link.firstChild!.textContent!.replace(/ →|\s+$/g, ''));
};

it('offers no way to sign in where the note says that there is none', async () => {
  expect(await links({})).toEqual(['Passkeys', 'Devices', 'Corp', 'Password and recovery', 'Two-step sign-in', 'Email notifications']);
  render(null, host);
  expect(await links({ demo: 'Accounts are switched off in the demo.' })).toEqual(['Devices', 'Email notifications']);
  expect(host.textContent).toContain('Accounts are switched off in the demo.');
});

it('leads whoever writes to their own key for the AI', async () => {
  vi.stubGlobal('__gesso', { permissions: ['edit'] });
  expect(await links({ connections: 2 })).toContain('AI settings');
  // The number has the keys of scripts too.
  expect(host.textContent).toContain('AI apps and keys 2');
  render(null, host);
  expect(await links({ connections: 2, demo: 'Not in the demo.' })).not.toContain('AI settings');
});
