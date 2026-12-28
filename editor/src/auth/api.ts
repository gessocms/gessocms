import type { Has } from '../connect/ending';
import type { Role } from './roles';
import { creationOptions, csrfFromCookie, isRecord, requestOptions, responseBody } from './webauthn';
import { t } from '../words';

/** Which ways lead somebody on whose sign-in was too weak. None: an owner has to help. */
export interface Weak {
  name: string;
  /** Turn on two-step sign-in with the password. */
  setUp: boolean;
  /** Sign in with the passkey, or the password and app, they have already. */
  signIn: boolean;
  /** Sign in with the provider again and confirm a second step there. */
  provider: boolean;
}

export interface Status {
  setupRequired: boolean;
  setupTokenRequired?: boolean;
  user: { id: string; name: string; role: Role } | null;
  /** Signed in, but without the second step the role needs. `user` is null then. */
  twoFactorSetup?: Weak;
  /** The shape of the site's brush, once there is a site. See `brushCode`. */
  brush?: number;
  /** The identity provider, when there is one. */
  sso?: { label: string; required: boolean };
  /** A forgotten password can be replaced by mail. */
  resetByMail?: boolean;
  /** Why a site that should move here did not. */
  moveProblem?: string;
}

const ROLES: readonly unknown[] = ['owner', 'editor', 'contributor', 'reviewer', 'viewer', 'custom'] satisfies Role[];

export function isStatus(v: unknown): v is Status {
  if (!isRecord(v) || typeof v.setupRequired !== 'boolean') return false;
  if ('setupTokenRequired' in v && typeof v.setupTokenRequired !== 'boolean') return false;
  const weak = v.twoFactorSetup;
  if ('twoFactorSetup' in v && !(isRecord(weak) && [weak.setUp, weak.signIn, weak.provider].every((way) => typeof way === 'boolean'))) return false;
  if ('brush' in v && typeof v.brush !== 'number') return false;
  if ('sso' in v && !(isRecord(v.sso) && typeof v.sso.label === 'string' && typeof v.sso.required === 'boolean')) return false;
  if ('resetByMail' in v && typeof v.resetByMail !== 'boolean') return false;
  if ('moveProblem' in v && typeof v.moveProblem !== 'string') return false;
  const u = v.user;
  return (
    u === null ||
    (isRecord(u) &&
      typeof u.id === 'string' &&
      typeof u.name === 'string' &&
      ROLES.includes(u.role))
  );
}

/** Not about what was typed: too many attempts, a busy server, somebody else on this browser. The message says what to do. */
export class Explained extends Error {}

/** The status alone, except for `Explained`. */
export async function refusal(res: Response): Promise<Error> {
  const body: unknown = [403, 409, 429, 503].includes(res.status) ? await res.json().catch(() => null) : null;
  return isRecord(body) && ['other_account', 'busy', 'rate_limited', 'sso_required'].includes(String(body.error)) && typeof body.message === 'string'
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

/** Ask for a link to a new password. The answer never says whether there is such an account. */
export async function askForReset(email: string): Promise<void> {
  await call('/password/forgot', { email });
}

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

export const logoutOthers = (endConnections: boolean) => call('/logout/others', { endConnections });

/** `may`: what is switched on for an editor, the look of the site and reading messages. */
export async function createInvite(gives: { role: string; roleId?: string; places?: object[]; forWhom?: string }, may: { design?: boolean; messages?: boolean } = {}): Promise<string> {
  const { role } = gives;
  const data = await call('/invites', { ...gives, design: role === 'editor' && !!may.design, ...(role === 'editor' && may.messages && { messages: true }) });
  if (!isRecord(data) || typeof data.token !== 'string' || !data.token || data.role !== role) {
    throw new Error(t('auth.api.unexpected_invite'));
  }
  const url = new URL('/editor/', location.origin);
  url.searchParams.set('invite', data.token);
  return url.href;
}

export async function passwordStatus(): Promise<{ enabled: boolean; passkeys: number; has: Has }> {
  const data = await call('/password');
  if (!isRecord(data) || typeof data.enabled !== 'boolean') throw new Error(t('auth.api.unexpected_status'));
  const passkeys = typeof data.passkeys === 'number' ? data.passkeys : 0;
  const count = (n: unknown) => typeof n === 'number' ? n : 0;
  const has = { connections: count(data.connections), stoppedConnections: count(data.stoppedConnections) };
  return { enabled: data.enabled, passkeys, has };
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
  /** What a role of the site's own is called. */
  roleName?: string;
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

export async function setPassword(password: string, currentPassword: string | undefined, endConnections: boolean): Promise<string> {
  return recoveryKey(await call('/password', currentPassword
    ? { currentPassword, password, disable: false, endConnections }
    : { assertion: await assertion('/password/begin'), password, disable: false, endConnections }));
}

/** Choose a new password with a recovery key or the key from a reset link. */
export async function recoverAccount(key: string, password: string): Promise<{ recoveryKey: string; signInAs: string }> {
  const data = await call('/password/recover', { key, password });
  return { recoveryKey: recoveryKey(data), signInAs: isRecord(data) && typeof data.signInAs === 'string' ? data.signInAs : '' };
}

export async function disablePassword(endConnections: boolean) {
  await call('/password', { assertion: await assertion('/password/begin'), password: '', disable: true, endConnections });
}

export async function enrollPasskey(name: string, currentPassword: string): Promise<void> {
  await completeRegistration(await call('/keys/enroll', { name, currentPassword }), 'keys');
}

export const removeLastPasskey = (id: string, endConnections: boolean) => call('/keys/remove', { id, endConnections });
