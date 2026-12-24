import { describe, expect, it } from 'vitest';
import { elsewhere, enrolment, isState, recoveryCodes, spaced } from './TwoFactor';

describe('two-step sign-in replies', () => {
  it('accepts the server shapes', () => {
    expect(isState({ enabled: true, codesLeft: 9, required: false, password: true })).toBe(true);
    expect(enrolment({ secret: 'ABCD', uri: 'otpauth://x', qr: { size: 21, path: 'M0 0h1v1h-1z' } }))
      .toEqual({ secret: 'ABCD', size: 21, path: 'M0 0h1v1h-1z' });
    expect(recoveryCodes({ recoveryCodes: ['a', 'b'] })).toEqual(['a', 'b']);
  });

  it('never shows an empty list of codes or a missing QR code as success', () => {
    expect(isState({ enabled: true })).toBe(false);
    expect(() => enrolment({ secret: 'ABCD' })).toThrow();
    expect(() => recoveryCodes({ recoveryCodes: [] })).toThrow();
    expect(() => recoveryCodes({ ok: true })).toThrow();
  });

  it('groups the secret for typing', () => {
    expect(spaced('ABCDEFGHIJ')).toBe('ABCD EFGH IJ');
    expect(spaced('ABCDEFGH')).toBe('ABCD EFGH');
  });

  it('names a way for everybody whose sign-in was too weak', () => {
    const ways = { name: 'Ann', setUp: false, signIn: false, provider: false };
    expect(elsewhere({ ...ways, signIn: true, provider: true })).toContain('passkey');
    expect(elsewhere({ ...ways, provider: true })).not.toContain('owner');
    expect(elsewhere(ways)).toContain('reset link');
  });
});
