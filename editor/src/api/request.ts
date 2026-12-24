import { isRecord } from '../state/guards';
import { csrfFromCookie } from './csrf';
import { t } from '../words';
export { messageOf } from './message';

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

/** When there is no answer that says what is wrong. The server's own words are in `http/error.rs`. */
const NO_REASON = t('api.request.that_didnt_work_try_again');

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
  throw new RequestError((text('error') !== 'internal' && text('message')) || NO_REASON, res.status, text('error'), text('field'), isRecord(problem) ? problem : {});
}
