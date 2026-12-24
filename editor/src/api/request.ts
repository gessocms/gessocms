import { isRecord } from '../state/guards';
import { csrfFromCookie } from './csrf';

/** A refused request, with the server's own explanation and code. */
export class RequestError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code = '',
    /** The input that the server refused, for example `tags.1`. */
    readonly field = '',
    /** Everything else the server said. */
    readonly body: Record<string, unknown> = {},
  ) {
    super(message);
  }
}

export interface RequestOptions {
  method?: string;
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
}

/** Call the editor API. Failures carry the message that the server sent. */
export async function request<T = unknown>(path: string, options: RequestOptions = {}): Promise<T> {
  const { method = 'GET', body, headers, signal } = options;
  const res = await fetch('/api/editor' + path, {
    method,
    signal,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie), ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.ok) return res.status === 204 ? (undefined as T) : res.json();
  const problem: unknown = await res.json().catch(() => null);
  const text = (key: string) => (isRecord(problem) && typeof problem[key] === 'string' ? problem[key] : '');
  throw new RequestError(text('message') || fallback(res.status), res.status, text('error'), text('field'), isRecord(problem) ? problem : {});
}

function fallback(status: number): string {
  if (status === 401) return 'Sign in again to continue.';
  if (status === 403) return 'You don’t have permission to do that.';
  return 'The request failed. Please try again.';
}

/** What went wrong, for a person. `fetch` throws a TypeError when nothing answers. */
export const messageOf = (cause: unknown) =>
  cause instanceof TypeError ? 'Couldn’t reach the server. Check your connection.' : cause instanceof Error && cause.message ? cause.message : 'The request failed. Please try again.';
