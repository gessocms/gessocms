// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import type { OpenReset } from './memberSessionsWords';
import { Team } from './Team';

afterEach(() => vi.unstubAllGlobals());

const member = (id: string, name: string, reset: OpenReset | null) =>
  ({ id, name, role: 'owner', createdAt: 1, twoFactor: false, passkeys: 0, email: id + '@x.test', reset });

it('shows links that open an account, the own one too, and ends them', async () => {
  const sent: string[] = [];
  const link = { by: 'Rex', removesTwoFactor: true, expiresAt: Date.now() + 3_600_000 };
  const users = [
    member('olga', 'Olga', link),
    member('vic', 'Vic', { by: null, removesTwoFactor: false, expiresAt: Date.now() + 60_000 }),
    member('ned', 'Ned', null),
  ];
  vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
    if (init?.method === 'DELETE') {
      sent.push(path);
      users.find((u) => path.includes(u.id))!.reset = null;
    }
    const body = path.endsWith('/status') ? { setupRequired: false, user: { id: 'olga', name: 'Olga', role: 'owner', permissions: [] } }
      : path.endsWith('/users') ? { users } : path.endsWith('/policy') ? { roles: [] } : { invites: [], more: false };
    return new Response(JSON.stringify(body));
  });
  HTMLDialogElement.prototype.showModal ??= () => {};
  HTMLDialogElement.prototype.close ??= () => {};
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Team />, host));
  await vi.waitFor(() => expect(host.textContent).toContain('Open reset link by Rex, also turns off two-step sign-in'));
  expect(host.textContent).toContain('Open reset link, made on the server');
  const button = (name: string) =>
    [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;
  expect(button('End the reset link of Ned')).toBeUndefined();

  // Whoever goes could have one of the links that are open.
  const remove = [...host.querySelectorAll('button')].filter((b) => b.textContent === 'Remove');
  await act(() => remove[1].click());
  expect(document.body.textContent).toContain('Open invitations and reset links end too');
  await act(() => button('Cancel').click());

  await act(() => button('End the reset link of Olga').click());
  await act(() => button('End link').click());
  await vi.waitFor(() => expect(host.textContent).toContain('Reset link ended.'));
  expect(sent).toEqual(['/api/auth/users/olga/reset']);
  expect(host.textContent).not.toContain('by Rex');
  act(() => render(null, host));
  host.remove();
});
