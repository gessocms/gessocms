import { describe, expect, it } from 'vitest';
import { b64urlToBytes, bytesToB64url, creationOptions, csrfFromCookie, requestOptions, responseBody } from './webauthn';

const buf = (...n: number[]) => new Uint8Array(n).buffer;

describe('base64url', () => {
  it('round-trips bytes including url-unsafe ones', () => {
    const bytes = new Uint8Array([251, 255, 254, 0, 1, 62, 63]);
    const s = bytesToB64url(bytes.buffer);
    expect(s).not.toMatch(/[+/=]/);
    expect([...b64urlToBytes(s)]).toEqual([...bytes]);
  });
});

describe('options', () => {
  it('decodes challenge and user id for registration', () => {
    const o = creationOptions({
      challenge: bytesToB64url(buf(1, 2, 3)),
      rp: { id: 'localhost', name: 'GessoCMS' },
      user: { id: bytesToB64url(buf(9)), name: 'A', displayName: 'A' },
      attestation: 'none',
    });
    expect([...new Uint8Array(o.challenge as ArrayBuffer)]).toEqual([1, 2, 3]);
    expect([...new Uint8Array(o.user.id as ArrayBuffer)]).toEqual([9]);
    expect(o.rp.id).toBe('localhost');
    expect(o.user.name).toBe('A');
  });

  it('decodes the challenge for login and keeps the server rp id', () => {
    const o = requestOptions({ challenge: 'AQID', rpId: 'localhost', userVerification: 'required' });
    expect([...new Uint8Array(o.challenge as ArrayBuffer)]).toEqual([1, 2, 3]);
    expect(o.rpId).toBe('localhost');
  });
});

describe('bodies and cookies', () => {
  it('encodes only the response buffers that are present', () => {
    expect(responseBody('id', { clientDataJSON: buf(1), signature: buf(3), junk: 'x' })).toEqual({
      id: 'id',
      clientDataJSON: 'AQ',
      signature: 'Aw',
    });
  });

  it('reads the csrf cookie', () => {
    expect(csrfFromCookie('a=1; gesso_csrf=abc; b=2')).toBe('abc');
    expect(csrfFromCookie('gesso_csrf=abc')).toBe('abc');
    expect(csrfFromCookie('a=1')).toBe('');
  });
});
