// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import '../state';
import type { OpenReset } from './memberSessionsWords';
import { Team } from './Team';

afterEach(() => vi.unstubAllGlobals());

it('lets an owner decide which editors may change the design and read messages', async () => {
  const person = (id: string, role: string, design: boolean) => ({ id, name: id, role, design, messages: false, createdAt: 0, twoFactor: false, passkeys: 0 });
  const users = [person('Olga', 'owner', true), person('Ed', 'editor', false), person('Cora', 'contributor', false)];
  const sent: [string, unknown][] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) as { design?: boolean; messages?: boolean } : undefined;
    if (body) sent.push([`${init!.method} ${url}`, body]);
    if (init?.method === 'PATCH') Object.assign(users[1]!, body);
    return Response.json(url.endsWith('/status') ? { setupRequired: false, user: { ...users[0], permissions: [] } }
      : url.endsWith('/users') ? { users } : url.endsWith('/policy') ? { roles: [] }
      : init?.method === 'POST' ? { token: 't', role: 'editor' } : { invites: [], more: false });
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Team />, host));
  const switches = () => [...host.querySelectorAll<HTMLInputElement>('.member .may-design input')];
  await vi.waitFor(() => expect(switches()).toHaveLength(2));
  expect(switches()[0]!.checked).toBe(false);
  await act(async () => switches()[0]!.click());
  await vi.waitFor(() => expect(sent).toContainEqual(['PATCH /api/auth/users/Ed', { role: 'editor', design: true }]));
  await vi.waitFor(() => expect(host.textContent).toContain('Ed may change the design from now on.'));
  expect(switches()[0]!.checked).toBe(true);
  expect(switches()[1]!.getAttribute('aria-label')).toBe('May read form messages: Ed');
  await act(async () => switches()[1]!.click());
  await vi.waitFor(() => expect(sent).toContainEqual(['PATCH /api/auth/users/Ed', { role: 'editor', messages: true }]));
  await vi.waitFor(() => expect(switches().map((one) => one.checked)).toEqual([true, true]));

  // An invitation asks for it only where it means something.
  expect(host.querySelector('.invite-box .may-design')).toBeNull();
  const role = host.querySelector<HTMLSelectElement>('.invite-box select')!;
  role.value = 'editor';
  await act(async () => void role.dispatchEvent(new Event('change', { bubbles: true })));
  for (const n of [0, 1]) await act(async () => host.querySelectorAll<HTMLInputElement>('.invite-box .may-design input')[n]!.click());
  await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === 'Create invite link')!.click());
  await vi.waitFor(() => expect(sent).toContainEqual(['POST /api/auth/invites', { role: 'editor', design: true, messages: true }]));
  act(() => render(null, host));
  host.remove();
});

const member = (id: string, name: string, reset: OpenReset | null) =>
  ({ id, name, role: 'owner', design: true, createdAt: 1, twoFactor: false, passkeys: 0, email: id + '@x.test', reset });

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

it('says whom an invitation is for, so that several of one role can be told apart', async () => {
  const sent: unknown[] = [];
  const invites: object[] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method === 'POST') {
      const body = JSON.parse(init.body as string) as { role: string; forWhom?: string };
      sent.push(body);
      invites.push({ id: 'i' + invites.length, role: body.role, design: false, forWhom: body.forWhom ?? null, createdAt: 1, expiresAt: Date.now() + 60_000, usedAt: null, sender: 'Olga' });
      return Response.json({ token: 't', role: body.role });
    }
    return Response.json(url.endsWith('/status') ? { setupRequired: false, user: { id: 'olga', name: 'Olga', role: 'owner', permissions: [] } }
      : url.endsWith('/users') ? { users: [] } : url.endsWith('/policy') ? { roles: [] } : { invites, more: false });
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Team />, host));
  const press = async (name: string) => {
    await vi.waitFor(() => expect([...host.querySelectorAll('button')].some((b) => b.textContent === name && !b.disabled)).toBe(true));
    await act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === name)!.click());
  };
  await vi.waitFor(() => expect(host.textContent).toContain('Create invite link'));
  const field = host.querySelector<HTMLInputElement>('.invite-box input')!;
  expect(host.querySelector(`label[for="${field.id}"]`)!.textContent).toBe('Who is it for? (optional)');
  field.value = ' Ana ';
  await act(async () => void field.dispatchEvent(new Event('input', { bubbles: true })));
  await press('Create invite link');
  await vi.waitFor(() => expect(sent).toEqual([{ role: 'viewer', forWhom: 'Ana', design: false }]));
  await vi.waitFor(() => expect(host.querySelector('.member strong')!.textContent).toMatch(/^Ana · /));
  act(() => render(null, host));
  host.remove();
});
