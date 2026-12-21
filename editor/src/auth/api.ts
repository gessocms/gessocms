import { creationOptions, csrfFromCookie, isRecord, requestOptions, responseBody } from './webauthn';

export interface Status {
  setupRequired: boolean;
  setupTokenRequired?: boolean;
  user: { id: string; name: string; role: 'owner' | 'editor' | 'viewer' } | null;
}

export function isStatus(v: unknown): v is Status {
  if (!isRecord(v) || typeof v.setupRequired !== 'boolean') return false;
  if ('setupTokenRequired' in v && typeof v.setupTokenRequired !== 'boolean') return false;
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

export async function createInvite(role: 'viewer' | 'editor'): Promise<string> {
  const data = await call('/invites', { role });
  if (!isRecord(data) || typeof data.token !== 'string' || !data.token || data.role !== role) {
    throw new Error('unexpected invite');
  }
  const url = new URL('/editor/', location.origin);
  url.searchParams.set('invite', data.token);
  return url.href;
}

export async function passwordEnabled(): Promise<boolean> {
  const data = await call('/password');
  if (!isRecord(data) || typeof data.enabled !== 'boolean') throw new Error('unexpected status');
  return data.enabled;
}

export const passwordLogin = (name: string, password: string) => call('/password/login', { name, password });

export async function createPasswordAccount(input: {
  name: string;
  password: string;
  invite?: string | null;
  setupToken?: string;
}): Promise<string> {
  const path = input.invite ? '/invite/password' : '/setup/password';
  const body = input.invite
    ? { token: input.invite, name: input.name, password: input.password }
    : { name: input.name, password: input.password, setupToken: input.setupToken };
  const data = await call(path, body);
  if (!isRecord(data) || typeof data.recoveryKey !== 'string' || !data.recoveryKey) {
    throw new Error('missing key');
  }
  return data.recoveryKey;
}

export async function setPassword(password: string, key?: string): Promise<string> {
  const data = key === undefined
    ? await call('/password', { assertion: await assertion('/password/begin'), password, disable: false })
    : await call('/password/recover', { key, password });
  if (!isRecord(data) || typeof data.recoveryKey !== 'string' || !data.recoveryKey) throw new Error('missing key');
  return data.recoveryKey;
}

export async function disablePassword() {
  await call('/password', { assertion: await assertion('/password/begin'), password: '', disable: true });
}
