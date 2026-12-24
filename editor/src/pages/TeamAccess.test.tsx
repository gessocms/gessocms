// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { removal } from './memberSessionsWords';
import { SignInRules } from './SignInRules';
import { ResetLink, resetLink, withRole } from './TeamAccess';

afterEach(() => vi.unstubAllGlobals());


describe('team access', () => {
  it('keeps the reset key out of what the browser sends', () => {
    const url = new URL(resetLink('https://cms.example', 'secret-key'));
    expect(url.pathname + url.search).toBe('/editor/?reset');
    expect(url.hash).toBe('#secret-key');
  });

  it('changes one role and keeps the rest', () => {
    expect(withRole(['owner'], 'editor', true)).toEqual(['owner', 'editor']);
    expect(withRole(['owner', 'editor'], 'owner', false)).toEqual(['editor']);
    expect(withRole(['owner'], 'owner', true)).toEqual(['owner']);
  });

  it('says what a reset link is for while the provider is required', async () => {
    const status = { setupRequired: false, user: null, sso: { label: 'Corp', required: true } };
    vi.stubGlobal('fetch', async () => new Response(JSON.stringify(status)));
    // jsdom draws no dialogs.
    HTMLDialogElement.prototype.showModal ??= () => {};
    HTMLDialogElement.prototype.close ??= () => {};
    const host = document.body.appendChild(document.createElement('div'));
    await act(() => render(<ResetLink id="u" name="Ed" twoFactor={false} close={() => {}} />, host));
    await vi.waitFor(() => expect(document.body.textContent).toContain('lets Ed connect Corp to this account'));
    act(() => render(null, host));
    host.remove();
  });

  it('says that a removed person stays out, and what it can’t promise', () => {
    const ed = { name: 'Ed', email: 'ed@example.test' };
    expect(removal(ed, false)).toMatch(/They stay out, also with an identity provider, until an owner/);
    expect(removal(ed, false)).not.toMatch(/links end|email address/);
    expect(removal(ed, true)).toMatch(/Open invitations and reset links end too/);
    expect(removal({ name: 'Ed', email: null }, false)).toMatch(/no email address of them/);
    expect(removal({ name: 'Ed', hasAddress: true }, false)).not.toMatch(/no email address of them/);
    const tied = (how: string) => removal({ ...ed, ties: [{ name: 'Eve', how }] }, false);
    expect(tied('account')).toMatch(/opens the account of Eve\. Removing Ed does not change that/);
    expect(tied('address')).toMatch(/Eve has the same email address as Ed/);
  });

  const rules = {
    scopes: '', groupsClaim: 'groups', groups: [{ group: 'writers', role: 'editor' }], create: true, newcomerRole: null,
    domains: [], matchEmail: false, secondStep: false, askAgainHours: 12,
  };
  const provider = {
    label: 'Corp', issuer: 'https://id.example.test', clientId: 'c', hasSecret: true, rules,
    proven: true, required: false, connected: 3, byGroup: 2,
  };
  const removed = [{ id: 'r', name: 'Mia', email: 'mia@example.test', at: 1, ties: [{ name: 'Ivo', how: 'removed' }] }];
  async function rulesPage(provided: object | null) {
    const setup = { provider: provided, owners: [], removed, redirectUri: 'https://cms.example/x' };
    vi.stubGlobal('fetch', async (path: string) =>
      new Response(JSON.stringify(path.includes('policy') ? { idleMinutes: 60, longestMinutes: 720 } : setup)));
    const host = document.body.appendChild(document.createElement('div'));
    await act(() => render(<SignInRules me="me" />, host));
    await vi.waitFor(() => expect(host.textContent).toContain('Let your team sign in'));
    await vi.waitFor(() => expect(host.textContent).toMatch(/Not set up|Corp/));
    return host;
  }
  const button = (host: Element, name: string) =>
    [...host.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;

  it('lists whom an owner removed, also without a provider', async () => {
    const host = await rulesPage(null);
    expect(host.textContent).toContain('mia@example.test');
    expect(host.textContent).toContain('at the provider with Ivo');
    await act(() => button(host, 'Let Mia in again').click());
    await vi.waitFor(() => expect(host.textContent).toContain('stays out until Ivo may come back too'));
    act(() => render(null, host));
    host.remove();
  });

  it('says how many people lose their way in with the last group', async () => {
    const host = await rulesPage(provider);
    await act(() => button(host, 'Edit').click());
    expect(host.textContent).not.toContain('2 people have a role from a group');
    await act(() => button(host, 'Remove writers').click());
    expect(host.textContent).toContain('2 people have a role from a group');
    act(() => render(null, host));
    host.remove();
  });
});
