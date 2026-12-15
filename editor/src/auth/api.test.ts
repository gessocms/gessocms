import { afterEach, describe, expect, it, vi } from 'vitest';
import { createInvite, fetchStatus, isStatus } from './api';

const user = { id: 'u1', name: 'Ann', role: 'editor' };

describe('isStatus', () => {
  it('accepts valid shapes', () => {
    expect(isStatus({ setupRequired: true, user: null })).toBe(true);
    expect(isStatus({ setupRequired: false, user })).toBe(true);
    for (const role of ['owner', 'editor', 'viewer']) expect(isStatus({ setupRequired: false, user: { ...user, role } })).toBe(true);
  });

  it('rejects bad shapes', () => {
    expect(isStatus(null)).toBe(false);
    expect(isStatus([])).toBe(false);
    expect(isStatus({ user: null })).toBe(false); // missing setupRequired
    expect(isStatus({ setupRequired: 'yes', user: null })).toBe(false);
    expect(isStatus({ setupRequired: false })).toBe(false); // user undefined
    expect(isStatus({ setupRequired: false, user: undefined })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { ...user, role: 'admin' } })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { id: 'u1', name: 'Ann' } })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { ...user, id: 1 } })).toBe(false);
  });
});

describe('fetchStatus', () => {
  afterEach(() => vi.unstubAllGlobals());

  const reply = (json: unknown, ok = true) => {
    vi.stubGlobal('document', { cookie: '' });
    vi.stubGlobal('fetch', vi.fn(async () => ({ ok, status: ok ? 200 : 500, json: async () => json })));
  };

  it('returns a well-formed status', async () => {
    reply({ setupRequired: false, user });
    await expect(fetchStatus()).resolves.toEqual({ setupRequired: false, user });
  });

  it('rejects malformed JSON shapes', async () => {
    reply({ setupRequired: false, user: { ...user, role: 'root' } });
    await expect(fetchStatus()).rejects.toThrow();
    reply({ nope: true });
    await expect(fetchStatus()).rejects.toThrow();
    reply('ok');
    await expect(fetchStatus()).rejects.toThrow();
  });

  it('rejects HTTP errors', async () => {
    reply({ setupRequired: true, user: null }, false);
    await expect(fetchStatus()).rejects.toThrow();
  });
});

describe('createInvite', () => {
  afterEach(() => vi.unstubAllGlobals());

  function mockInvite(role: string) {
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    vi.stubGlobal('location', { origin: 'https://cms.example' });
    const post = vi.fn(async () => Response.json({ role, token: 'abc-123' }));
    vi.stubGlobal('fetch', post);
    return post;
  }

  it('creates a link for the current site with the requested role', async () => {
    const post = mockInvite('editor');
    expect(await createInvite('editor')).toBe('https://cms.example/editor/?invite=abc-123');
    expect(post).toHaveBeenCalledWith('/api/auth/invites', expect.objectContaining({
      method: 'POST',
      body: JSON.stringify({ role: 'editor' }),
      headers: expect.objectContaining({ 'x-csrf-token': 'test' }),
    }));
  });

  it('rejects a link granting a different role', async () => {
    mockInvite('editor');
    await expect(createInvite('viewer')).rejects.toThrow('unexpected invite');
  });
});
