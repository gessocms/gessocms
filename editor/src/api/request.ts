import { isRecord } from '../state/guards';
import { csrfFromCookie } from './csrf';
import { t } from '../words';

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
  /** It is sent to the end even when somebody leaves the screen. */
  keepalive?: boolean;
}

/** Call the editor API. Failures carry the message that the server sent. */
export async function request<T = unknown>(path: string, options: RequestOptions = {}): Promise<T> {
  const { method = 'GET', body, headers, signal, keepalive } = options;
  const res = await fetch('/api/editor' + path, {
    method,
    signal,
    keepalive,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie), ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.ok) return res.status === 204 ? (undefined as T) : res.json();
  const problem: unknown = await res.json().catch(() => null);
  const text = (key: string) => (isRecord(problem) && typeof problem[key] === 'string' ? problem[key] : '');
  // “internal error” helps nobody. The log of the server says more.
  throw new RequestError((text('error') !== 'internal' && text('message')) || fallback(res.status), res.status, text('error'), text('field'), isRecord(problem) ? problem : {});
}

function fallback(status: number): string {
  if (status === 401) return t('api.request.sign_in_again_to_continue');
  if (status === 403) return t('api.request.you_dont_have_permission_to');
  return t('api.request.the_request_failed_please_try');
}

/** What went wrong, for a person. `fetch` throws a TypeError when nothing answers. */
export const messageOf = (cause: unknown) =>
  cause instanceof TypeError ? t('api.request.couldnt_reach_the_server_check') : cause instanceof Error && cause.message ? cause.message : t('api.request.the_request_failed_please_try');
