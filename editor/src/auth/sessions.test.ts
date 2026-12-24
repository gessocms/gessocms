import { afterEach, describe, expect, it, vi } from 'vitest';
import { choices, withGroup, withoutGroup, type Rules } from '../pages/SignInRules';
import { duration } from '../pages/signInRulesWords';
import { takeReason } from './reason';
import { send } from './send';
import { reasonText } from './ssoWords';

afterEach(() => vi.unstubAllGlobals());

describe('the way back from a provider', () => {
  it('takes the reason out of the address and leaves the rest', () => {
    const replaceState = vi.fn();
    vi.stubGlobal('location', { href: 'http://localhost/editor/?sso=taken&view=team#x' });
    vi.stubGlobal('history', { state: null, replaceState });
    expect(takeReason()).toBe('taken');
    expect(replaceState).toHaveBeenCalledWith(null, '', '/editor/?view=team#x');
  });

  it('has words for a reason it does not know', () => {
    expect(reasonText('taken', 'Acme')).toContain('Acme');
    expect(reasonText('constructor', 'Acme')).toBe(reasonText('failed', 'Acme'));
  });
});

it('keeps the words and the field of a refusal, but not those of a failure', async () => {
  const answer = (status: number, body: object) =>
    vi.stubGlobal('fetch', async () => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal('document', { cookie: '' });
  answer(422, { field: 'issuer', message: 'Check it.' });
  await expect(send('/sso', 'PUT', 'No.')).rejects.toMatchObject({ message: 'Check it.', field: 'issuer', status: 422 });
  answer(500, { message: 'internal' });
  await expect(send('/sso', 'PUT', 'No.')).rejects.toMatchObject({ message: 'No.', field: '' });
});

it('says times the way people do', () => {
  expect([15, 60, 90, 1440, 4320].map(duration)).toEqual(['15 minutes', '1 hour', '90 minutes', '1 day', '3 days']);
});

it('offers the stored time whatever it is, and none that is too long', () => {
  expect(choices([30, 60, 240], 45, 60)).toEqual([30, 45, 60]);
  expect(choices([30, 60], 90, 60)).toEqual([30, 60, 90]);
});

it('lets new people in by their group only once there is a group, unless an owner says otherwise', () => {
  const rules = { create: true, newcomerRole: 'viewer', groups: [] as Rules['groups'] } as Rules;
  const first = { ...rules, ...withGroup(rules) };
  expect(first).toMatchObject({ newcomerRole: null, groups: [{ group: '', role: 'viewer' }] });
  expect(withoutGroup(first)).toContain('stay out');
  const chosen = { ...first, newcomerRole: 'editor' };
  expect(withoutGroup(chosen)).toContain('come in as Editor');
  expect(withGroup(chosen)).toMatchObject({ newcomerRole: 'editor', groups: { length: 2 } });
  expect(withoutGroup({ ...chosen, create: false })).toContain('stay out');
});
