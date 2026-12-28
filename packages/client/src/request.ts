export interface Options {
  /** Address of the site, like `https://www.example.com`. */
  url: string;
  /**
   * An API key, for `manage`. Whoever has it can do what it was given, so it
   * belongs on a server and never into code that a browser loads.
   */
  key?: string;
  /** Another `fetch`, for example one that keeps answers. */
  fetch?: typeof globalThis.fetch;
  /** How often a busy site is asked again. 3 without. */
  retries?: number;
}

/** What the site refused. */
export class GessoError extends Error {
  /** Status of the answer. */
  readonly status: number;
  /** Stays the same, for programs: `validation`, `changed`, `scope` … */
  readonly code: string;
  /** Everything the site said about it, such as `field` or `problems`. */
  readonly problem: Record<string, unknown>;

  constructor(status: number, problem: Record<string, unknown>) {
    const said = problem.detail ?? problem.message;
    super(typeof said === 'string' ? said : `The site answered with status ${status}.`);
    this.name = 'GessoError';
    this.status = status;
    this.code = String(problem.code ?? problem.error ?? 'unknown');
    this.problem = problem;
  }
}

type Value = string | number | boolean | undefined | null;

export interface Ask {
  query?: Record<string, Value>;
  body?: unknown;
  form?: FormData;
  /** The secret of a preview link. */
  preview?: string;
  /** The revision a write is based on. */
  revision?: number;
  /** Your own name for a write, so that it happens once even if your program starts again. */
  idempotencyKey?: string;
}

export type Request = <T>(method: string, path: string, ask?: Ask) => Promise<T>;

const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

/** Requests below one address of a site. */
export function requests({ url, key, fetch: own, retries = 3 }: Options, below: string, signed: boolean): Request {
  const base = new URL(url);
  if (!/^https?:$/.test(base.protocol)) throw new TypeError('The url has to begin with https:// or http://.');
  const here = ['localhost', '127.0.0.1', '[::1]'].includes(base.hostname);
  if (signed && key && base.protocol !== 'https:' && !here) throw new TypeError('A key is only sent over https.');
  const start = base.origin + below;

  return async <T>(method: string, path: string, { query = {}, body, form, preview, revision, idempotencyKey }: Ask = {}): Promise<T> => {
    if (signed && !key) throw new TypeError('This needs a key: createClient({ url, key }).');
    const to = new URL(start + path);
    for (const [name, value] of Object.entries(query)) if (value !== undefined && value !== null) to.searchParams.set(name, String(value));
    const headers: Record<string, string> = { accept: 'application/json' };
    if (signed) headers.authorization = `Bearer ${key}`;
    if (preview !== undefined) headers['x-gesso-preview'] = preview;
    if (body !== undefined) headers['content-type'] = 'application/json';
    if (revision !== undefined) headers['if-match'] = `"${revision}"`;
    // With a name of its own a write can be sent again, and happens once.
    if (method !== 'GET' && !form) headers['idempotency-key'] = idempotencyKey ?? crypto.randomUUID();
    for (let left = retries; ; left--) {
      let answer: Response;
      try {
        answer = await (own ?? globalThis.fetch)(to.href, { method, headers, body: form ?? (body === undefined ? undefined : JSON.stringify(body)) });
      } catch (cause) {
        if (left <= 0) throw cause;
        await wait(500 * 2 ** (retries - left));
        continue;
      }
      if ((answer.status === 429 || answer.status === 503) && left > 0) {
        await answer.body?.cancel();
        const seconds = Number(answer.headers.get('retry-after'));
        await wait(Math.min(Number.isFinite(seconds) && seconds > 0 ? seconds : 1, 30) * 1000);
        continue;
      }
      if (answer.status === 204) return undefined as T;
      const text = await answer.text();
      let said: unknown;
      try {
        said = JSON.parse(text);
      } catch {
        throw new GessoError(answer.status, { code: 'not_json', detail: `There is no Gesso at ${base.origin}.` });
      }
      if (!answer.ok) throw new GessoError(answer.status, (said ?? {}) as Record<string, unknown>);
      return said as T;
    }
  };
}

/** `undefined` for what is not there. */
export async function orNothing<T>(asked: Promise<T>): Promise<T | undefined> {
  try {
    return await asked;
  } catch (cause) {
    if (cause instanceof GessoError && cause.status === 404) return undefined;
    throw cause;
  }
}

/** One entry after another, however many parts the list has. */
export async function* each<T>(part: (cursor?: string) => Promise<{ data: T[]; page: { nextCursor: string | null } }>): AsyncGenerator<T, void, undefined> {
  let cursor: string | undefined;
  do {
    const { data, page } = await part(cursor);
    yield* data;
    cursor = page.nextCursor ?? undefined;
  } while (cursor);
}

export const at = (...parts: string[]): string => parts.map((part) => '/' + encodeURIComponent(part)).join('');

/** `{ price: { gte: 10 } }` as `filter[price][gte]=10`. */
export function filters(filter: object = {}, name = 'filter'): Record<string, Value> {
  const out: Record<string, Value> = {};
  for (const [field, is] of Object.entries(filter)) {
    if (is === undefined || is === null) continue;
    if (typeof is !== 'object') out[`${name}[${field}]`] = is as Value;
    else for (const [op, value] of Object.entries(is)) out[`${name}[${field}][${op}]`] = value as Value;
  }
  return out;
}
