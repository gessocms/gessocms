// @vitest-environment jsdom
import { render, type ComponentChild } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '../state';
import { invitedAs } from '../auth/roles';
import { TeamKey } from '../panels/ai/TeamKey';
import { held, OwnRoles } from './OwnRoles';
import { SignInRules } from './SignInRules';
import { asksWhere, choices, givesOf, type Roles } from './roleChoice';
import { Team } from './Team';

const permission = (name: string, needs: string[] = [], wholeSite = false) => ({ name, needs, wholeSite });
const all: Roles = {
  roles: [
    { id: 'r1', name: 'Branch manager', holds: ['edit', 'publish'], reach: 'person', places: [], people: 1, mayGive: true },
    { id: 'r2', name: 'Chief', holds: ['edit', 'manageTeam'], reach: 'everywhere', places: [], people: 0, mayGive: false },
  ],
  builtIn: ['owner', 'editor', 'contributor', 'reviewer', 'viewer'].map((role) => ({ role, holds: [], mayGive: role !== 'owner', mayGiveDesign: false })),
  permissions: [permission('edit'), permission('publish', ['edit']), permission('bypassApproval', ['publish']), permission('manageSettings', [], true)],
};

let host: HTMLElement;
const sent: [string, unknown][] = [];
const show = (what: ComponentChild) => act(() => render(what, host));
const button = (name: string | RegExp) => [...document.querySelectorAll('button')].find((b) => {
  const said = b.getAttribute('aria-label') ?? b.textContent!;
  return typeof name === 'string' ? said === name : name.test(said);
})!;
const click = (name: string | RegExp) => act(async () => button(name).click());
const box = (label: string) => [...document.querySelectorAll('label')].find((l) => l.textContent!.trim().startsWith(label))!.querySelector('input')!;
const type = (input: HTMLInputElement, value: string) => act(async () => {
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
const choose = (select: HTMLSelectElement, value: string) => act(async () => {
  select.value = value;
  select.dispatchEvent(new Event('change', { bubbles: true }));
});
const answers = (by: (path: string, method: string) => unknown) => vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
  const method = init?.method ?? 'GET';
  const path = url.replace(/^\/api\/(auth|editor)/, '');
  if (method !== 'GET') sent.push([`${method} ${path}`, init?.body ? JSON.parse(init.body as string) : undefined]);
  return Response.json(by(path, method));
});

beforeEach(() => {
  // jsdom draws no dialogs.
  HTMLDialogElement.prototype.showModal ??= () => {};
  HTMLDialogElement.prototype.close ??= () => {};
  sent.length = 0;
  host = document.body.appendChild(document.createElement('div'));
});
afterEach(() => {
  act(() => render(null, host));
  host.remove();
  vi.unstubAllGlobals();
});

describe('a role', () => {
  it('takes along what a permission needs, and lets go of what needs it', () => {
    expect(held([], 'bypassApproval', true, all.permissions)).toEqual(['edit', 'publish', 'bypassApproval']);
    expect(held(['edit', 'publish', 'bypassApproval'], 'publish', false, all.permissions)).toEqual(['edit']);
  });

  it('is offered by its name to whoever may give it', () => {
    expect(choices(all).map(({ value }) => value).sort()).toEqual(['contributor', 'editor', 'r1', 'reviewer', 'viewer']);
    expect(choices(all, { owner: true }).some(({ value }) => value === 'owner' || value === 'r2')).toBe(false);
    // Somebody who has it keeps it on screen.
    expect(choices(all, { with: 'r2' }).some(({ value }) => value === 'r2')).toBe(true);
    expect(givesOf('r1', all)).toEqual({ role: 'custom', roleId: 'r1' });
    expect(givesOf('editor', all)).toEqual({ role: 'editor' });
    expect([asksWhere('r1', all), asksWhere('r2', all), asksWhere('editor', all)]).toEqual([true, false, false]);
  });

  it('for a part of the site holds nothing that is about all of it', async () => {
    answers(() => all);
    await show(<OwnRoles changed={() => {}} />);
    await vi.waitFor(() => expect(host.textContent).toContain('Branch manager'));
    expect(host.textContent).toContain('One person has it');
    await click('New role');
    await type(document.querySelector('.own-role input')!, 'Shop');
    await act(async () => box('Change settings').click());
    await act(async () => box('Publish').click());
    expect(box('Change settings').checked).toBe(true);
    await act(async () => box('In a part that you choose for each person').click());
    expect([box('Change settings').checked, box('Change settings').disabled]).toEqual([false, true]);
    await click('Save');
    await vi.waitFor(() => expect(sent).toEqual([['POST /roles', { name: 'Shop', holds: ['edit', 'publish'], reach: 'person', places: [] }]]));
    await vi.waitFor(() => expect(host.textContent).toContain('Shop is saved.'));
  });

  it('that somebody has is not deleted', async () => {
    answers(() => all);
    await show(<OwnRoles changed={() => {}} />);
    await vi.waitFor(() => expect(host.textContent).toContain('Chief'));
    await click('Delete Branch manager');
    expect(document.body.textContent).toContain('One person still has this role.');
    expect(button('Delete')).toBeUndefined();
  });
});

it('asks where somebody works before they get a role for a part of the site', async () => {
  const user = (id: string, more: object) => ({ id, name: id, design: false, createdAt: 0, twoFactor: false, passkeys: 0, ...more });
  const users = [user('Olga', { role: 'owner' }), user('Bia', { role: 'custom', roleId: 'r1', roleName: 'Branch manager', places: [{ kind: 'page', id: 'p1' }] })];
  answers((path, method) => path === '/status' ? { setupRequired: false, user: { ...users[0], permissions: [] } }
    : path === '/users' ? { users } : path === '/roles' ? all : path === '/two-factor/policy' ? { roles: [] }
    : path === '/roles/places' ? { names: ['Porto'] } : path === '/sites' ? { sites: [{ id: 's' }] }
    : path === '/sites/s/collections' ? { collections: [{ id: 'c1', name: 'News' }] }
    : path.startsWith('/sites/s/find') ? { hits: [{ kind: 'page', id: 'p2', title: 'Braga', path: '/braga/' }, { kind: 'item', id: 'i1', title: 'Braga shop', collectionId: 'c2' }] }
    : path === '/invites' && method === 'POST' ? { token: 'key', role: 'custom' } : { invites: [], more: false });
  await show(<Team />);
  await vi.waitFor(() => expect(host.textContent).toContain('Works on: Page Porto'));

  await choose(host.querySelector('.invite-box select')!, 'r1');
  await click('Create invite link');
  await vi.waitFor(() => expect(document.querySelector('.places')).toBeTruthy());
  expect(button('Save').disabled).toBe(true);
  await act(async () => box('News').click());
  await type(document.querySelector('.places input[type=search]')!, 'bra');
  await vi.waitFor(() => expect(button('Add with every page below: Braga')).toBeTruthy());
  await click('Add with every page below: Braga');
  await click(/: Braga shop$/);
  await click('Save');
  const places = [{ kind: 'collection', id: 'c1' }, { kind: 'folder', at: 'braga' }, { kind: 'item', id: 'i1', collection: 'c2' }];
  await vi.waitFor(() => expect(sent).toContainEqual(['POST /invites', { role: 'custom', roleId: 'r1', places, design: false }]));
  await vi.waitFor(() => expect(host.querySelector<HTMLInputElement>('.invite-box input')!.value).toContain('?invite=key'));

  // The places of somebody who is there, by their names.
  await click('Where they work: Bia');
  await vi.waitFor(() => expect(document.querySelector('.places-chosen')!.textContent).toContain('Page Porto'));
  await click('Remove Page Porto');
  await act(async () => box('News').click());
  await click('Save');
  await vi.waitFor(() => expect(sent).toContainEqual(['PATCH /users/Bia', { role: 'custom', roleId: 'r1', places: [{ kind: 'collection', id: 'c1' }] }]));
});

it('gives a group of the sign-in provider a role of the site, with where its people work', async () => {
  const rules = { scopes: '', groupsClaim: 'groups', groups: [{ group: 'porto', role: 'editor' }], create: true, newcomerRole: null, domains: [], matchEmail: false, secondStep: false, askAgainHours: 12 };
  const provider = { label: 'Corp', issuer: 'https://id.example.test', clientId: 'c', hasSecret: true, rules, proven: true, required: false, connected: 0, byGroup: 0 };
  answers((path) => path.includes('policy') ? { idleMinutes: 60, longestMinutes: 720 } : path === '/roles' ? all
    : path === '/sites' ? { sites: [{ id: 's' }] } : path === '/sites/s/collections' ? { collections: [{ id: 'c1', name: 'News' }] }
    : { provider, owners: [], removed: [], redirectUri: 'https://cms.example/x' });
  await show(<SignInRules me="me" />);
  await vi.waitFor(() => expect(button('Edit')).toBeTruthy());
  await click('Edit');
  await vi.waitFor(() => expect(host.textContent).toContain('Branch manager'));
  const role = [...host.querySelectorAll('select')].find((select) => select.value === 'editor')!;
  await choose(role, 'r1');
  await click('Where people of porto work');
  await vi.waitFor(() => expect(document.querySelector('.places')).toBeTruthy());
  await act(async () => box('News').click());
  await act(async () => [...document.querySelectorAll<HTMLElement>('dialog button')].find((b) => b.textContent === 'Save')!.click());
  await vi.waitFor(() => expect(host.textContent).toContain('Works on one part of the site'));
  await act(async () => void role.closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
  await vi.waitFor(() => expect(sent.at(-1)).toMatchObject(['PUT /sso', { rules: { groups: [{ group: 'porto', role: 'custom', roleId: 'r1', places: [{ kind: 'collection', id: 'c1' }] }] } }]));
});

it('sets up the key of the team switched off, and never shows it again', async () => {
  const status = { team: null as object | null, roles: [{ id: 'editor' }, { id: 'r1', name: 'Branch manager' }], used: [] as object[], allow_local_ai: false,
    providers: [{ id: 'openai', label: 'OpenAI', default_model: 'm1', models: [{ id: 'm1', label: 'One' }] }] };
  answers((_, method) => method === 'PUT' ? {
    ...status, team: { provider: 'openai', model: 'm1', base_url: null, has_key: true, hint: '0001', on: false, roles: ['editor', 'r1'], each: 5, all: 50 },
    used: [{ id: 'u', name: 'Bia', asked: 3, read: 10, written: 20 }, { id: 'v', name: null, asked: 1, read: 0, written: 0 }],
  } : status);
  await show(<TeamKey />);
  await vi.waitFor(() => expect(button('Set up a key for the team')).toBeTruthy());
  await click('Set up a key for the team');
  await type(host.querySelector('input[type=password]')!, 'a-test-key-0001');
  expect(box('Share this key').checked).toBe(false);
  await act(async () => box('Branch manager').click());
  const [each, together] = host.querySelectorAll<HTMLInputElement>('input[type=number]');
  await type(each!, '5');
  await type(together!, '50');
  await click('Save');
  await vi.waitFor(() => expect(sent).toEqual([['PUT /ai/team', { provider: 'openai', model: 'm1', key: 'a-test-key-0001', on: false, roles: ['editor', 'r1'], each: 5, all: 50 }]]));
  await vi.waitFor(() => expect(host.textContent).toContain('Off. Nobody uses it.'));
  expect(host.innerHTML).not.toContain('a-test-key');
  expect(host.textContent).toContain('4 questions this month');
  expect(host.textContent).toContain('Bia3 questions this month, with 30 tokens.');
  expect(host.textContent).toContain('Somebody who left');
});

describe('the names of what somebody works on', () => {
  const olga = { id: 'olga', name: 'Olga', role: 'owner', permissions: [] };
  const base = { createdAt: 1, twoFactor: false, passkeys: 0, design: false };
  const places = [{ kind: 'folder', at: 'news' }, { kind: 'collection', id: 'c1' }];

  it('stand beside the person and beside the role', async () => {
    const fixed = { ...all.roles[0]!, id: 'r3', name: 'News editor', reach: 'places' as const, places: places as never };
    const roles = { ...all, roles: [fixed] };
    answers((path) => (path === '/status' ? { setupRequired: false, user: olga }
      : path === '/users' ? { users: [{ ...base, ...olga }, { ...base, id: 'ana', name: 'Ana', role: 'custom', roleId: 'r3', roleName: 'News editor', places }] }
      : path === '/roles' ? roles : path === '/roles/places' ? { names: ['Posts'] }
      : path.endsWith('/policy') ? { roles: [] } : { invites: [], more: false }));
    await show(<Team />);
    await vi.waitFor(() => expect(host.textContent).toContain('Works on: /news and every page below it, Posts: every item'));
    // One question for all of it.
    expect(sent).toEqual([['POST /roles/places', { places: [{ kind: 'collection', id: 'c1' }] }]]);
    render(null, host);
    await show(<OwnRoles changed={() => {}} />);
    await vi.waitFor(() => expect(host.querySelector('.member small')!.textContent).toContain('/news and every page below it, Posts: every item'));
  });

  it('writes the name of a role as it is', async () => {
    answers((path, method) => (path === '/status' ? { setupRequired: false, user: olga }
      : path === '/users' ? { users: [{ ...base, ...olga }] } : path === '/roles' ? { ...all, roles: [{ ...all.roles[0]!, reach: 'everywhere', name: 'News editor' }] }
      : path.endsWith('/policy') ? { roles: [] } : method === 'POST' ? { token: 't', role: 'custom' } : { invites: [], more: false }));
    await show(<Team />);
    await vi.waitFor(() => expect(host.querySelector('.invite-box select')).not.toBeNull());
    await vi.waitFor(() => expect([...host.querySelectorAll('.invite-box option')].map((one) => (one as HTMLOptionElement).value)).toContain('r1'));
    await choose(host.querySelector<HTMLSelectElement>('.invite-box select')!, 'r1');
    await click('Create invite link');
    await vi.waitFor(() => expect(host.querySelector('.invite-box')!.textContent).toContain('gets the role News editor.'));
    expect(invitedAs({ site: 'Moinho', sender: 'Ana', role: 'custom', roleName: 'News editor' })).toBe('Ana invites you to Moinho with the role News editor.');
    expect(invitedAs({ site: 'Moinho', sender: 'Ana', role: 'editor' })).toBe('Ana invites you to Moinho as an editor.');
  });
});
