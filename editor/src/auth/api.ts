import type { InviteRole, Role } from './roles';
import { creationOptions, csrfFromCookie, isRecord, requestOptions, responseBody } from './webauthn';
import { t } from '../words';

export interface Status {
  setupRequired: boolean;
  setupTokenRequired?: boolean;
  user: { id: string; name: string; role: Role } | null;
  /** Signed in, but the role must set up two-step sign-in first. `user` is null then. */
  twoFactorSetup?: { name: string };
  /** The shape of the site's ring, once there is a site. See `ringCode`. */
  ring?: number;
}

const ROLES: readonly unknown[] = ['owner', 'editor', 'contributor', 'reviewer', 'viewer'] satisfies Role[];

export function isStatus(v: unknown): v is Status {
  if (!isRecord(v) || typeof v.setupRequired !== 'boolean') return false;
  if ('setupTokenRequired' in v && typeof v.setupTokenRequired !== 'boolean') return false;
  if ('twoFactorSetup' in v && !isRecord(v.twoFactorSetup)) return false;
  if ('ring' in v && typeof v.ring !== 'number') return false;
  const u = v.user;
  return (
    u === null ||
    (isRecord(u) &&
      typeof u.id === 'string' &&
      typeof u.name === 'string' &&
      ROLES.includes(u.role))
  );
}

/** Somebody else signed in on this browser, or the server is busy. The message says what to do. */
export class Explained extends Error {}

/** The status alone, except for `Explained`. */
export async function refusal(res: Response): Promise<Error> {
  const body: unknown = res.status === 409 || res.status === 503 ? await res.json().catch(() => null) : null;
  return isRecord(body) && (body.error === 'other_account' || body.error === 'busy') && typeof body.message === 'string'
    ? new Explained(body.message)
    : new Error(String(res.status));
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
  if (!res.ok) throw await refusal(res);
  const data: unknown = await res.json();
  if (guard && !guard(data)) throw new Error(t('auth.api.unexpected_response'));
  return data;
}

export const fetchStatus = (): Promise<Status> => call('/status', undefined, isStatus);

/** Ends the session of this browser, if there is one. */
export async function endSession(): Promise<void> {
  const res = await fetch('/api/auth/logout', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: '{}',
  });
  if (!res.ok && res.status !== 401) throw new Error(String(res.status));
}

/** `begin` is the name (and invite token). */
export async function register(kind: 'setup' | 'invite', begin: object): Promise<void> {
  await completeRegistration(await call(`/${kind}/begin`, begin), kind, begin);
}

export async function completeRegistration(options: unknown, kind: 'setup' | 'invite' | 'keys', begin?: object) {
  const publicKey = creationOptions(options);
  const c = await navigator.credentials.create({ publicKey });
  if (!(c instanceof PublicKeyCredential) || !(c.response instanceof AuthenticatorAttestationResponse)) {
    throw new Error(t('auth.api.no_credential'));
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
    throw new Error(t('auth.api.no_credential'));
  }
  const r = c.response;
  return responseBody(c.id, { clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, signature: r.signature });
}

export async function login(): Promise<void> {
  await call('/login/finish', await assertion('/login/begin'));
}

export const logoutOthers = () => call('/logout/others', {});

/** `design`: an editor who may change how the site looks. */
export async function createInvite(role: InviteRole, design = false): Promise<string> {
  const data = await call('/invites', { role, design: role === 'editor' && design });
  if (!isRecord(data) || typeof data.token !== 'string' || !data.token || data.role !== role) {
    throw new Error(t('auth.api.unexpected_invite'));
  }
  const url = new URL('/editor/', location.origin);
  url.searchParams.set('invite', data.token);
  return url.href;
}

export async function passwordStatus(): Promise<{ enabled: boolean; passkeys: number }> {
  const data = await call('/password');
  if (!isRecord(data) || typeof data.enabled !== 'boolean') throw new Error(t('auth.api.unexpected_status'));
  const passkeys = typeof data.passkeys === 'number' ? data.passkeys : 0;
  return { enabled: data.enabled, passkeys };
}

export async function passwordEnabled(): Promise<boolean> {
  return (await passwordStatus()).enabled;
}

/** `false` when the account also needs a code from its authenticator app. */
export async function passwordLogin(email: string, password: string, code?: string): Promise<boolean> {
  const data = await call('/password/login', { email, password, code });
  return !(isRecord(data) && data.twoFactorRequired === true);
}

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

export interface Invitation {
  site: string | null;
  sender: string | null;
  role: Role;
}
const isInvitation = (v: unknown): v is Invitation => isRecord(v) && ROLES.includes(v.role) &&
  [v.site, v.sender].every((name) => name === null || typeof name === 'string');

/** Who invites to what. `null` when the invitation was used or is over. */
export const readInvite = (token: string): Promise<Invitation | null> =>
  call('/invite/look', { token }, isInvitation).catch((cause: unknown) => {
    if (cause instanceof Error && cause.message === '404') return null;
    throw cause;
  });

export async function acceptInvite(body: {
  token: string;
  name: string;
  email: string;
  password: string;
}): Promise<CreatedAccount> {
  return call('/invite/accept', body, isCreatedAccount);
}

const recoveryKey = (data: unknown): string => {
  if (!isRecord(data) || typeof data.recoveryKey !== 'string' || !data.recoveryKey) throw new Error(t('auth.api.missing_key'));
  return data.recoveryKey;
};

export async function setPassword(password: string, currentPassword?: string): Promise<string> {
  return recoveryKey(await call('/password', currentPassword
    ? { currentPassword, password, disable: false }
    : { assertion: await assertion('/password/begin'), password, disable: false }));
}

/** Choose a new password with a recovery key or the key from a reset link. */
export async function recoverAccount(key: string, password: string): Promise<{ recoveryKey: string; signInAs: string }> {
  const data = await call('/password/recover', { key, password });
  return { recoveryKey: recoveryKey(data), signInAs: isRecord(data) && typeof data.signInAs === 'string' ? data.signInAs : '' };
}

export async function disablePassword() {
  await call('/password', { assertion: await assertion('/password/begin'), password: '', disable: true });
}

export async function enrollPasskey(name: string, currentPassword: string): Promise<void> {
  await completeRegistration(await call('/keys/enroll', { name, currentPassword }), 'keys');
}

export const removeLastPasskey = (id: string) => call('/keys/remove', { id });
