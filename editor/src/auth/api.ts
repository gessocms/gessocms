import { creationOptions, csrfFromCookie, requestOptions, responseBody } from './webauthn';

export interface Status {
  setupRequired: boolean;
  user: { id: string; name: string; role: 'owner' | 'editor' | 'viewer' } | null;
}

async function call(path: string, body?: unknown) {
  const res = await fetch('/api/auth' + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) throw new Error(String(res.status));
  return res.json();
}

export const fetchStatus = (): Promise<Status> => call('/status');

/** `kind` is `setup` or `invite`; `begin` is the name (and invite token). */
export async function register(kind: string, begin: object): Promise<void> {
  const publicKey = creationOptions(await call(`/${kind}/begin`, begin));
  const c = (await navigator.credentials.create({ publicKey })) as PublicKeyCredential;
  const r = c.response as AuthenticatorAttestationResponse;
  await call(`/${kind}/finish`, responseBody(c.id, { clientDataJSON: r.clientDataJSON, attestationObject: r.attestationObject }));
}

export async function login(): Promise<void> {
  const publicKey = requestOptions(await call('/login/begin', {}));
  const c = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential;
  const r = c.response as AuthenticatorAssertionResponse;
  await call('/login/finish', responseBody(c.id, { clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, signature: r.signature }));
}

export const logout = () => call('/logout', {});
