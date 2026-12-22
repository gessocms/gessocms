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

const serverCreation = () => ({
  challenge: bytesToB64url(buf(1, 2, 3)),
  rp: { id: 'localhost', name: 'GessoCMS' },
  user: { id: bytesToB64url(buf(9)), name: 'A', displayName: 'A' },
  pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
  authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
  attestation: 'none',
});

describe('option validation', () => {
  it('creationOptions rejects invalid input', () => {
    for (const bad of [null, 'x', [], {}, { ...serverCreation(), challenge: 1 }, { ...serverCreation(), rp: null }]) {
      expect(() => creationOptions(bad)).toThrow('invalid options');
    }
    expect(() => creationOptions({ ...serverCreation(), user: { id: 'AQ', name: 'A' } })).toThrow('invalid options');
    expect(() => creationOptions({ ...serverCreation(), authenticatorSelection: { residentKey: 'x', userVerification: 'required' } })).toThrow('invalid options');
    expect(() => creationOptions({ ...serverCreation(), excludeCredentials: 'nope' })).toThrow('invalid options');
    expect(() => creationOptions({ ...serverCreation(), excludeCredentials: [{}] })).toThrow('invalid options');
  });

  it('creationOptions ignores extra server keys and fixes the policy client-side', () => {
    const o = creationOptions({
      ...serverCreation(),
      attestation: 'direct',
      extensions: { evil: true },
      pubKeyCredParams: [{ type: 'public-key', alg: -65535 }],
      hints: ['x'],
    });
    expect(o.attestation).toBe('none');
    expect(o.pubKeyCredParams.map(({ alg }) => alg)).toEqual([-7, -257]);
    expect(Object.keys(o).sort()).toEqual(['attestation', 'authenticatorSelection', 'challenge', 'pubKeyCredParams', 'rp', 'timeout', 'user']);
  });

  it('creationOptions decodes validated excludeCredentials', () => {
    const o = creationOptions({ ...serverCreation(), excludeCredentials: [{ id: 'AQID', type: 'x' }] });
    expect(o.excludeCredentials).toHaveLength(1);
    expect(o.excludeCredentials?.[0]?.type).toBe('public-key');
    expect([...new Uint8Array(o.excludeCredentials?.[0]?.id as ArrayBuffer)]).toEqual([1, 2, 3]);
  });

  it('requestOptions rejects invalid input', () => {
    for (const bad of [null, undefined, 'x', [], {}, { challenge: 'AQID' }, { rpId: 'localhost' }, { challenge: 1, rpId: 'localhost' }, { challenge: 'AQID', rpId: 2 }]) {
      expect(() => requestOptions(bad)).toThrow('invalid options');
    }
  });

  it('restricts passkey changes to the credentials offered by the server', () => {
    const base = { challenge: 'AQID', rpId: 'localhost' };
    expect(() => requestOptions(base, true)).toThrow();
    expect(() => requestOptions({ ...base, allowCredentials: [] }, true)).toThrow();
    const result = requestOptions({ ...base, allowCredentials: [{ id: 'AQID' }] }, true);
    expect(result.allowCredentials).toEqual([{ type: 'public-key', id: new Uint8Array([1, 2, 3]) }]);
  });

  it('requestOptions ignores extra keys', () => {
    const o = requestOptions({ challenge: 'AQID', rpId: 'localhost', userVerification: 'discouraged', allowCredentials: [{ id: 'x' }], extensions: {} });
    expect(Object.keys(o).sort()).toEqual(['challenge', 'rpId', 'timeout', 'userVerification']);
    expect(o.userVerification).toBe('required');
  });
});

describe('options', () => {
  it('decodes challenge and user id for registration', () => {
    const o = creationOptions(serverCreation());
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
