import type { InviteRole, Role } from './roles';
import { creationOptions, csrfFromCookie, isRecord, requestOptions, responseBody } from './webauthn';

export interface Status {
  setupRequired: boolean;
  setupTokenRequired?: boolean;
  user: { id: string; name: string; role: Role } | null;
}

const ROLES: readonly unknown[] = ['owner', 'editor', 'contributor', 'reviewer', 'viewer'] satisfies Role[];

export function isStatus(v: unknown): v is Status {
  if (!isRecord(v) || typeof v.setupRequired !== 'boolean') return false;
  if ('setupTokenRequired' in v && typeof v.setupTokenRequired !== 'boolean') return false;
  const u = v.user;
  return (
    u === null ||
    (isRecord(u) &&
      typeof u.id === 'string' &&
      typeof u.name === 'string' &&
      ROLES.includes(u.role))
  );
}

/** Calls the auth API; the JSON reply is `unknown` unless a guard vouches for its shape. */
export async function call(path: string, body?: unknown): Promise<unknown>;
export async function call<T>(path: string, body: unknown, guard: (v: unknown) => v is T): Promise<T>;
export async function call<T>(path: string, body?: unknown, guard?: (v: unknown) => v is T): Promise<unknown> {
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
  await completeRegistration(await call(`/${kind}/begin`, begin), kind, begin);
}

export async function completeRegistration(options: unknown, kind: 'setup' | 'invite' | 'keys', begin?: object) {
  const publicKey = creationOptions(options);
  const c = await navigator.credentials.create({ publicKey });
  if (!(c instanceof PublicKeyCredential) || !(c.response instanceof AuthenticatorAttestationResponse)) {
    throw new Error('no credential');
  }
  const r = c.response;
  const body = responseBody(c.id, { clientDataJSON: r.clientDataJSON, attestationObject: r.attestationObject });
  const setupToken = isRecord(begin) && typeof begin.setupToken === 'string' ? begin.setupToken : undefined;
  await call(`/${kind}/finish`, setupToken === undefined ? body : { ...body, setupToken });
}

export async function assertion(path: '/login/begin' | '/password/begin' | '/keys/verify', body = {}) {
  const publicKey = requestOptions(await call(path, body), path === '/keys/verify');
  const c = await navigator.credentials.get({ publicKey });
  if (!(c instanceof PublicKeyCredential) || !(c.response instanceof AuthenticatorAssertionResponse)) {
    throw new Error('no credential');
  }
  const r = c.response;
  return responseBody(c.id, { clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, signature: r.signature });
}

export async function login(): Promise<void> {
  await call('/login/finish', await assertion('/login/begin'));
}

export const logoutOthers = () => call('/logout/others', {});

export async function createInvite(role: InviteRole): Promise<string> {
  const data = await call('/invites', { role });
  if (!isRecord(data) || typeof data.token !== 'string' || !data.token || data.role !== role) {
    throw new Error('unexpected invite');
  }
  const url = new URL('/editor/', location.origin);
  url.searchParams.set('invite', data.token);
  return url.href;
}

export async function passwordStatus(): Promise<{ enabled: boolean; passkeys: number }> {
  const data = await call('/password');
  if (!isRecord(data) || typeof data.enabled !== 'boolean') throw new Error('unexpected status');
  const passkeys = typeof data.passkeys === 'number' ? data.passkeys : 0;
  return { enabled: data.enabled, passkeys };
}

export async function passwordEnabled(): Promise<boolean> {
  return (await passwordStatus()).enabled;
}

export const passwordLogin = (email: string, password: string) => call('/password/login', { email, password });

export interface CreatedAccount {
  recoveryKey: string;
  user?: { id: string; name: string; role: string };
}

function isCreatedAccount(v: unknown): v is CreatedAccount {
  return isRecord(v) && typeof v.recoveryKey === 'string' && !!v.recoveryKey;
}

export async function createOwner(body: {
  name: string;
  email: string;
  password: string;
  setupToken?: string;
}): Promise<CreatedAccount> {
  const payload = body.setupToken ? body : { name: body.name, email: body.email, password: body.password };
  return call('/setup', payload, isCreatedAccount);
}

export async function acceptInvite(body: {
  token: string;
  name: string;
  email: string;
  password: string;
}): Promise<CreatedAccount> {
  return call('/invite/accept', body, isCreatedAccount);
}

export async function setPassword(password: string, key?: string, currentPassword?: string): Promise<string> {
  const data = key === undefined
    ? currentPassword
      ? await call('/password', { currentPassword, password, disable: false })
      : await call('/password', { assertion: await assertion('/password/begin'), password, disable: false })
    : await call('/password/recover', { key, password });
  if (!isRecord(data) || typeof data.recoveryKey !== 'string' || !data.recoveryKey) throw new Error('missing key');
  return data.recoveryKey;
}

export async function disablePassword() {
  await call('/password', { assertion: await assertion('/password/begin'), password: '', disable: true });
}

export async function enrollPasskey(name: string, currentPassword: string): Promise<void> {
  await completeRegistration(await call('/keys/enroll', { name, currentPassword }), 'keys');
}

export const removeLastPasskey = (id: string) => call('/keys/remove', { id });
