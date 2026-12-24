// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { Team } from './Team';

it('lets an owner decide which editors may change the design', async () => {
  const person = (id: string, role: string, design: boolean) => ({ id, name: id, role, design, createdAt: 0, twoFactor: false, passkeys: 0 });
  const users = [person('Olga', 'owner', true), person('Ed', 'editor', false), person('Cora', 'contributor', false)];
  const sent: [string, unknown][] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) as { design?: boolean } : undefined;
    if (body) sent.push([`${init!.method} ${url}`, body]);
    if (init?.method === 'PATCH') users[1]!.design = !!body!.design;
    return Response.json(url.endsWith('/status') ? { setupRequired: false, user: { ...users[0], permissions: [] } }
      : url.endsWith('/users') ? { users } : url.endsWith('/policy') ? { roles: [] }
      : init?.method === 'POST' ? { token: 't', role: 'editor' } : { invites: [], more: false });
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Team />, host));
  const switches = () => [...host.querySelectorAll<HTMLInputElement>('.member .may-design input')];
  await vi.waitFor(() => expect(switches()).toHaveLength(1));
  expect(switches()[0]!.checked).toBe(false);
  await act(async () => switches()[0]!.click());
  await vi.waitFor(() => expect(sent).toContainEqual(['PATCH /api/auth/users/Ed', { role: 'editor', design: true }]));
  await vi.waitFor(() => expect(host.textContent).toContain('Ed may change the design from now on.'));
  expect(switches()[0]!.checked).toBe(true);

  // An invitation asks for it only where it means something.
  expect(host.querySelector('.invite-box .may-design')).toBeNull();
  const role = host.querySelector<HTMLSelectElement>('.invite-box select')!;
  role.value = 'editor';
  await act(async () => void role.dispatchEvent(new Event('change', { bubbles: true })));
  await act(async () => host.querySelector<HTMLInputElement>('.invite-box .may-design input')!.click());
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Create invite link')!.click());
  await vi.waitFor(() => expect(sent).toContainEqual(['POST /api/auth/invites', { role: 'editor', design: true }]));
  vi.unstubAllGlobals();
});
