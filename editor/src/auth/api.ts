import { creationOptions, csrfFromCookie, isRecord, requestOptions, responseBody } from './webauthn';

export interface Status {
  setupRequired: boolean;
  user: { id: string; name: string; role: 'owner' | 'editor' | 'viewer' } | null;
}

export function isStatus(v: unknown): v is Status {
  if (!isRecord(v) || typeof v.setupRequired !== 'boolean') return false;
  const u = v.user;
  return (
    u === null ||
    (isRecord(u) &&
      typeof u.id === 'string' &&
      typeof u.name === 'string' &&
      (u.role === 'owner' || u.role === 'editor' || u.role === 'viewer'))
  );
}

/** Calls the auth API; the JSON reply is `unknown` unless a guard vouches for its shape. */
async function call(path: string, body?: unknown): Promise<unknown>;
async function call<T>(path: string, body: unknown, guard: (v: unknown) => v is T): Promise<T>;
async function call<T>(path: string, body?: unknown, guard?: (v: unknown) => v is T): Promise<unknown> {
  const res = await fetch('/api/auth' + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) throw new Error(String(res.status));
  const data: unknown = await res.json();
  if (guard && !guard(data)) throw new Error('unexpected response');
  return data;
}

export const fetchStatus = (): Promise<Status> => call('/status', undefined, isStatus);

/** `begin` is the name (and invite token). */
export async function register(kind: 'setup' | 'invite', begin: object): Promise<void> {
  const publicKey = creationOptions(await call(`/${kind}/begin`, begin));
  const c = await navigator.credentials.create({ publicKey });
  if (!(c instanceof PublicKeyCredential) || !(c.response instanceof AuthenticatorAttestationResponse)) {
    throw new Error('no credential');
  }
  const r = c.response;
  await call(`/${kind}/finish`, responseBody(c.id, { clientDataJSON: r.clientDataJSON, attestationObject: r.attestationObject }));
}

export async function login(): Promise<void> {
  const publicKey = requestOptions(await call('/login/begin', {}));
  const c = await navigator.credentials.get({ publicKey });
  if (!(c instanceof PublicKeyCredential) || !(c.response instanceof AuthenticatorAssertionResponse)) {
    throw new Error('no credential');
  }
  const r = c.response;
  await call('/login/finish', responseBody(c.id, { clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, signature: r.signature }));
}

export const logout = () => call('/logout', {});

export async function createInvite(role: 'viewer' | 'editor'): Promise<string> {
  const data = await call('/invites', { role });
  if (!isRecord(data) || typeof data.token !== 'string' || !data.token || data.role !== role) {
    throw new Error('unexpected invite');
  }
  const url = new URL('/editor/', location.origin);
  url.searchParams.set('invite', data.token);
  return url.href;
}
