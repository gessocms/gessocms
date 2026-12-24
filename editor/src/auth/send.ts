import { csrfFromCookie, isRecord } from './webauthn';

/** A refusal in the server's own words, with the field it is about. */
export class Refused extends Error {
  constructor(message: string, readonly status: number, readonly field: string) {
    super(message);
  }
}

/** Calls the auth API and keeps what the server says when it says what to do. */
export async function send(path: string, method: 'GET' | 'POST' | 'PUT' | 'DELETE', fallback: string, body?: object): Promise<Record<string, unknown>> {
  const res = await fetch('/api/auth' + path, {
    method,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  const data: unknown = await res.json().catch(() => null);
  const record = isRecord(data) ? data : {};
  if (res.ok) return record;
  const said = [403, 404, 409, 422, 429, 503].includes(res.status) && typeof record.message === 'string' ? record.message : '';
  throw new Refused(said || fallback, res.status, typeof record.field === 'string' ? record.field : '');
}

export const messageFrom = (cause: unknown, fallback: string) => (cause instanceof Refused ? cause.message : fallback);
