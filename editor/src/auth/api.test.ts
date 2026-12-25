import { afterEach, describe, expect, it, vi } from 'vitest';
import { acceptInvite, createInvite, createOwner, enrollPasskey, fetchStatus, isStatus, Explained, passwordLogin, readInvite, recoverAccount, endSession } from './api';
import { invitedAs } from './roles';

const user = { id: 'u1', name: 'Ann', role: 'editor' };

describe('isStatus', () => {
  it('accepts valid shapes', () => {
    expect(isStatus({ setupRequired: true, user: null })).toBe(true);
    expect(isStatus({ setupRequired: true, setupTokenRequired: true, user: null })).toBe(true);
    expect(isStatus({ setupRequired: false, user })).toBe(true);
    expect(isStatus({ setupRequired: false, user: null, twoFactorSetup: { name: 'Ann', setUp: true, signIn: false, provider: false } })).toBe(true);
    expect(isStatus({ setupRequired: false, user: null, brush: 2153 })).toBe(true);
    for (const role of ['owner', 'editor', 'contributor', 'reviewer', 'viewer']) expect(isStatus({ setupRequired: false, user: { ...user, role } })).toBe(true);
  });

  it('rejects bad shapes', () => {
    expect(isStatus(null)).toBe(false);
    expect(isStatus([])).toBe(false);
    expect(isStatus({ user: null })).toBe(false); // missing setupRequired
    expect(isStatus({ setupRequired: 'yes', user: null })).toBe(false);
    expect(isStatus({ setupRequired: false, user: null, twoFactorSetup: true })).toBe(false);
    expect(isStatus({ setupRequired: false, user: null, twoFactorSetup: { name: 'Ann' } })).toBe(false);
    expect(isStatus({ setupRequired: false })).toBe(false); // user undefined
    expect(isStatus({ setupRequired: false, user: undefined })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { ...user, role: 'admin' } })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { id: 'u1', name: 'Ann' } })).toBe(false);
    expect(isStatus({ setupRequired: false, user: { ...user, id: 1 } })).toBe(false);
    expect(isStatus({ setupRequired: true, setupTokenRequired: 'yes', user: null })).toBe(false);
    expect(isStatus({ setupRequired: false, user: null, brush: 'North Studio' })).toBe(false);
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
    expect(await createInvite({ role: 'editor' })).toBe('https://cms.example/editor/?invite=abc-123');
    expect(post).toHaveBeenCalledWith('/api/auth/invites', expect.objectContaining({
      method: 'POST',
      body: JSON.stringify({ role: 'editor', design: false }),
      headers: expect.objectContaining({ 'x-csrf-token': 'test' }),
    }));
  });

  it('rejects a link granting a different role', async () => {
    mockInvite('editor');
    await expect(createInvite({ role: 'viewer' })).rejects.toThrow('unexpected invite');
  });
});

describe('password access', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('submits credentials in the POST body with CSRF protection', async () => {
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    const post = vi.fn(async () => Response.json({ ok: true }));
    vi.stubGlobal('fetch', post);
    await passwordLogin('ann@example.test', 'a test value with spaces ');
    expect(post).toHaveBeenCalledWith('/api/auth/password/login', expect.objectContaining({
      method: 'POST',
      headers: expect.objectContaining({ 'x-csrf-token': 'test' }),
      body: JSON.stringify({ email: 'ann@example.test', password: 'a test value with spaces ' }),
    }));
  });

  it('says when the account also needs a code', async () => {
    vi.stubGlobal('document', { cookie: '' });
    const post = vi.fn().mockResolvedValueOnce(Response.json({ twoFactorRequired: true }))
      .mockResolvedValueOnce(Response.json({ ok: true }));
    vi.stubGlobal('fetch', post);
    expect(await passwordLogin('ann@example.test', 'a test password')).toBe(false);
    expect(await passwordLogin('ann@example.test', 'a test password', '123456')).toBe(true);
    expect(post).toHaveBeenLastCalledWith('/api/auth/password/login', expect.objectContaining({
      body: JSON.stringify({ email: 'ann@example.test', password: 'a test password', code: '123456' }),
    }));
  });

  it('ends a session, also when there is none, and says when it could not', async () => {
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    const post = vi.fn().mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(new Response(null, { status: 401 }))
      .mockResolvedValueOnce(new Response(null, { status: 503 }));
    vi.stubGlobal('fetch', post);
    await endSession();
    expect(post).toHaveBeenCalledWith('/api/auth/logout', expect.objectContaining({
      method: 'POST',
      headers: expect.objectContaining({ 'x-csrf-token': 'test' }),
    }));
    await endSession();
    await expect(endSession()).rejects.toThrow('503');
  });

  it('requires a replacement key after recovery', async () => {
    vi.stubGlobal('document', { cookie: '' });
    const post = vi.fn().mockResolvedValueOnce(Response.json({ recoveryKey: 'replacement', signInAs: 'ann@example.test' }))
      .mockResolvedValueOnce(Response.json({}));
    vi.stubGlobal('fetch', post);
    expect(await recoverAccount('used', 'a test password')).toEqual({ recoveryKey: 'replacement', signInAs: 'ann@example.test' });
    expect(post).toHaveBeenCalledWith('/api/auth/password/recover', expect.objectContaining({
      body: JSON.stringify({ key: 'used', password: 'a test password' }),
    }));
    await expect(recoverAccount('another', 'a test password')).rejects.toThrow('missing key');
  });

  it('creates the owner with email and password', async () => {
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    const post = vi.fn(async () => Response.json({ recoveryKey: 'rk', user: { id: '1', name: 'Ann', role: 'owner' } }));
    vi.stubGlobal('fetch', post);
    expect(await createOwner({ name: 'Ann', email: 'ann@example.test', password: 'fifteen chars!!' }))
      .toEqual({ recoveryKey: 'rk', user: { id: '1', name: 'Ann', role: 'owner' } });
    expect(post).toHaveBeenCalledWith('/api/auth/setup', expect.objectContaining({
      body: JSON.stringify({ name: 'Ann', email: 'ann@example.test', password: 'fifteen chars!!' }),
    }));
  });

  it('enrolls the first passkey with the current password', async () => {
    class FakeCredential {}
    class FakeAttestation {
      clientDataJSON = new Uint8Array([1]).buffer;
      attestationObject = new Uint8Array([1]).buffer;
    }
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    vi.stubGlobal('PublicKeyCredential', FakeCredential);
    vi.stubGlobal('AuthenticatorAttestationResponse', FakeAttestation);
    vi.stubGlobal('navigator', {
      credentials: {
        create: async () => {
          const cred = { id: 'cred', response: new FakeAttestation() };
          Object.setPrototypeOf(cred, FakeCredential.prototype);
          return cred;
        },
      },
    });
    const post = vi.fn(async (url: string) => {
      if (url === '/api/auth/keys/enroll') {
        return Response.json({
          challenge: 'AQID',
          rp: { id: 'localhost', name: 'Gesso' },
          user: { id: 'AQ', name: 'A', displayName: 'A' },
          pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
          authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
        });
      }
      return Response.json({ ok: true });
    });
    vi.stubGlobal('fetch', post);
    await enrollPasskey('Laptop', 'fifteen chars!!');
    expect(post).toHaveBeenCalledWith('/api/auth/keys/enroll', expect.objectContaining({
      body: JSON.stringify({ name: 'Laptop', currentPassword: 'fifteen chars!!' }),
    }));
  });

  it('keeps the words of the server when another account is signed in', async () => {
    vi.stubGlobal('document', { cookie: '' });
    const message = 'Sign in as yourself again.';
    vi.stubGlobal('fetch', async () => Response.json({ error: 'other_account', message }, { status: 409 }));
    await expect(createInvite({ role: 'editor' })).rejects.toEqual(new Explained(message));
    // Not a wrong password: the same one works in a moment.
    vi.stubGlobal('fetch', async () => Response.json({ error: 'busy', message: 'Try again in a moment.' }, { status: 503 }));
    await expect(passwordLogin('a@b.test', 'right')).rejects.toEqual(new Explained('Try again in a moment.'));
    vi.stubGlobal('fetch', async () => Response.json({ error: 'conflict', message: 'already set up' }, { status: 409 }));
    await expect(createInvite({ role: 'editor' })).rejects.toThrow(/^409$/);
  });

  it('accepts an invite with email and password', async () => {
    vi.stubGlobal('document', { cookie: 'gesso_csrf=test' });
    const post = vi.fn(async () => Response.json({ recoveryKey: 'rk', user: { id: '2', name: 'Ed', role: 'editor' } }));
    vi.stubGlobal('fetch', post);
    expect(await acceptInvite({ token: 'tok', name: 'Ed', email: 'ed@example.test', password: 'fifteen chars!!' }))
      .toEqual({ recoveryKey: 'rk', user: { id: '2', name: 'Ed', role: 'editor' } });
    expect(post).toHaveBeenCalledWith('/api/auth/invite/accept', expect.objectContaining({
      body: JSON.stringify({ token: 'tok', name: 'Ed', email: 'ed@example.test', password: 'fifteen chars!!' }),
    }));
  });
});

describe('an invitation', () => {
  afterEach(() => vi.unstubAllGlobals());
  it('says who invites to what, and that it is over', async () => {
    const offer = { site: 'Rosa Flowers', sender: 'Rosa', role: 'editor', design: false };
    vi.stubGlobal('document', { cookie: '' });
    vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(Response.json(offer)).mockResolvedValueOnce(new Response('', { status: 404 })).mockResolvedValueOnce(new Response('', { status: 500 })));
    expect(invitedAs((await readInvite('t'))!)).toBe('Rosa invites you to Rosa Flowers as an editor.');
    expect(await readInvite('t')).toBeNull();
    await expect(readInvite('t')).rejects.toThrow('500');
  });
});
