import { RequestError } from '../api/request';
import { t } from '../words';

interface Part {
  results: { id: string }[];
  with?: { id: string }[];
  /** It took long, so the server answered with what it did until then. */
  more?: boolean;
}
export interface Rest {
  /** Nobody got to these. */
  left: number;
  /** An answer did not come, so some of these may be done. */
  unsure: number;
  cause?: unknown;
}

/** The server says so before it changes anything. After every other failure, a part of them may be done. */
const untouched = (cause: unknown) => cause instanceof RequestError && [400, 404, 409, 413, 422, 429].includes(cause.status);

/** Ask for a change to many things, as many at once as the server takes, until all of them have an answer. */
export async function inParts<A extends { id: string }, P extends Part>(ids: string[], also: A[], size: number, { send, heard, stop }: {
  send: (ids: string[], also: A[]) => Promise<P>;
  heard: (part: P, got: number) => void;
  stop?: AbortSignal;
}): Promise<Rest> {
  let left = ids;
  while (left.length && !stop?.aborted) {
    const now = left.slice(0, size);
    try {
      const part = await send(now, also);
      const told = new Set([...part.results, ...(part.with ?? [])].map(({ id }) => id));
      if (part.more && !told.size) throw new Error(t('api.request.that_didnt_work_try_again'));
      left = part.more ? left.filter((id) => !told.has(id)) : left.slice(size);
      also = part.more ? also.filter(({ id }) => !told.has(id)) : [];
      heard(part, ids.length - left.length);
    } catch (cause) {
      return untouched(cause) ? { left: left.length, unsure: 0, cause } : { left: left.length - now.length, unsure: now.length + also.length, cause };
    }
  }
  return { left: left.length, unsure: 0 };
}
