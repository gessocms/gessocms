import { t } from '../words';

// Pure helpers between the server's JSON and the WebAuthn browser API.
// Server data is never spread into browser options: each needed field is read,
// validated and copied into a typed object.

export function b64urlToBytes(s: string): Uint8Array<ArrayBuffer> {
  const bin = atob(s.replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

export function bytesToB64url(buf: ArrayBuffer): string {
  let bin = '';
  for (const b of new Uint8Array(buf)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

const invalid = () => new Error(t('auth.webauthn.invalid_options'));

function str(v: unknown): string {
  if (typeof v !== 'string') throw invalid();
  return v;
}

function rec(v: unknown): Record<string, unknown> {
  if (!isRecord(v)) throw invalid();
  return v;
}

/** `v` if it is one of `allowed`, else throw. */
function oneOf<T extends string>(v: unknown, allowed: readonly T[]): T {
  const hit = allowed.find((a) => a === v);
  if (hit === undefined) throw invalid();
  return hit;
}

// ResidentKeyRequirement and UserVerificationRequirement are the same union.
const REQUIREMENTS: readonly (ResidentKeyRequirement & UserVerificationRequirement)[] = ['discouraged', 'preferred', 'required'];

/** Server registration options -> `navigator.credentials.create({ publicKey })`. */
export function creationOptions(o: unknown): PublicKeyCredentialCreationOptions {
  const r = rec(o);
  const rp = rec(r.rp);
  const user = rec(r.user);
  const sel = rec(r.authenticatorSelection);
  const out: PublicKeyCredentialCreationOptions = {
    challenge: b64urlToBytes(str(r.challenge)),
    rp: { id: str(rp.id), name: str(rp.name) },
    user: { id: b64urlToBytes(str(user.id)), name: str(user.name), displayName: str(user.displayName) },
    // ES256 first. Some computers with Windows Hello know only RS256.
    pubKeyCredParams: [-7, -257].map((alg) => ({ type: 'public-key', alg })),
    authenticatorSelection: {
      residentKey: oneOf<ResidentKeyRequirement>(sel.residentKey, REQUIREMENTS),
      userVerification: oneOf<UserVerificationRequirement>(sel.userVerification, REQUIREMENTS),
    },
    attestation: 'none',
    timeout: 60000,
  };
  if (r.excludeCredentials !== undefined) {
    if (!Array.isArray(r.excludeCredentials)) throw invalid();
    out.excludeCredentials = r.excludeCredentials.map((c: unknown) => ({
      type: 'public-key',
      id: b64urlToBytes(str(rec(c).id)),
    }));
  }
  return out;
}

/** Server login options -> `navigator.credentials.get({ publicKey })`. */
export function requestOptions(o: unknown, restrict = false): PublicKeyCredentialRequestOptions {
  if (!isRecord(o) || typeof o.challenge !== 'string' || typeof o.rpId !== 'string') throw invalid();
  const options: PublicKeyCredentialRequestOptions = {
    challenge: b64urlToBytes(o.challenge), rpId: o.rpId, userVerification: 'required', timeout: 60000,
  };
  if (restrict) {
    if (!Array.isArray(o.allowCredentials) || !o.allowCredentials.length) throw invalid();
    options.allowCredentials = o.allowCredentials.map(c => ({ type: 'public-key', id: b64urlToBytes(str(rec(c).id)) }));
  }
  return options;
}

/** Encode every ArrayBuffer field of a credential response as base64url. */
export function responseBody(id: string, r: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = { id };
  for (const k of ['clientDataJSON', 'attestationObject', 'authenticatorData', 'signature']) {
    if (r[k] instanceof ArrayBuffer) out[k] = bytesToB64url(r[k]);
  }
  return out;
}

/** The one of api/csrf.ts, once more: the sign-in page would load 3 KB of the workspace with that. */
export function csrfFromCookie(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}
