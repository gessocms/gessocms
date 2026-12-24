import { afterEach, describe, expect, it, vi } from 'vitest';
import { signed, watchInput } from '../api/signed';
import { choices } from '../pages/SignInRules';
import { duration } from '../pages/signInRulesWords';
import { takeReason } from './reason';
import { send } from './send';
import { reasonText } from './ssoWords';

afterEach(() => vi.unstubAllGlobals());

it('marks requests a minute after the last input, and not before', async () => {
  const page = new EventTarget();
  let time = 0;
  const net = vi.fn<typeof fetch>(async () => new Response());
  const sent = (call: number) => new Headers(net.mock.calls[call]?.[1]?.headers);
  const get = signed(net, () => 'u1', watchInput(page, () => time));
  time = 60_000;
  await get('/api/x');
  expect(sent(0).has('x-gesso-unattended')).toBe(false);
  time = 60_001;
  await get('/api/x');
  await get('/api/x', { method: 'PATCH' });
  expect(sent(1).get('x-gesso-unattended')).toBe('1');
  expect(sent(2).get('x-gesso-unattended')).toBe('1');
  expect(sent(2).get('x-gesso-user')).toBe('u1');
  page.dispatchEvent(new Event('keydown'));
  await get('/api/x');
  expect(sent(3).has('x-gesso-unattended')).toBe(false);
});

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
