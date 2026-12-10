// Pure helpers between the server's JSON and the WebAuthn browser API.

export function b64urlToBytes(s: string): Uint8Array<ArrayBuffer> {
  const bin = atob(s.replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

export function bytesToB64url(buf: ArrayBuffer): string {
  let bin = '';
  for (const b of new Uint8Array(buf)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

type Opts = Record<string, any>;

/** Server registration options -> `navigator.credentials.create({ publicKey })`. */
export function creationOptions(o: Opts): PublicKeyCredentialCreationOptions {
  return { ...o, challenge: b64urlToBytes(o.challenge), user: { ...o.user, id: b64urlToBytes(o.user.id) } } as unknown as PublicKeyCredentialCreationOptions;
}

/** Server login options -> `navigator.credentials.get({ publicKey })`. */
export function requestOptions(o: Opts): PublicKeyCredentialRequestOptions {
  return { ...o, challenge: b64urlToBytes(o.challenge) } as unknown as PublicKeyCredentialRequestOptions;
}

/** Encode every ArrayBuffer field of a credential response as base64url. */
export function responseBody(id: string, r: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = { id };
  for (const k of ['clientDataJSON', 'attestationObject', 'authenticatorData', 'signature']) {
    if (r[k] instanceof ArrayBuffer) out[k] = bytesToB64url(r[k]);
  }
  return out;
}

/** Read the double-submit CSRF token the server sets on `/editor/`. */
export function csrfFromCookie(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}
