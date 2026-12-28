/** The entry that stands for this account, such as its own author, for the fields of a new item that ask who wrote it. */
import { request } from '../api/request';
import type { Choice, Collection, Data, Field } from './model';

export interface Own {
  /** What the account is called. */
  name: string;
  /** For each field that names a writer. */
  fields: Record<string, { collection: string; item: Choice | null }>;
}
/** What a new item begins with, and the names for it. */
export interface Begins {
  start?: Data;
  refs?: Choice[];
}

/** The same keys as in gesso-server's content/own.rs. */
const WRITERS = /^(authors?|autora?|autores|byline|writer|written_by)$/;
export const namesWriter = ({ key, type }: Pick<Field, 'key' | 'type'>): boolean => (type === 'ref' || type === 'multiref') && WRITERS.test(key);

/** A new item does not wait longer than this for its author. */
const WAIT_MS = 2000;
const path = (collection: string) => `/collections/${encodeURIComponent(collection)}/own`;

export const readOwn = (collection: string): Promise<Own> => request<Own>(path(collection), { signal: AbortSignal.timeout(WAIT_MS) });
/** From now on this entry stands for the account. */
export const chooseOwn = (collection: string, item: string | null): Promise<unknown> => request(path(collection), { method: 'PUT', body: { item } });

export async function begins({ id, fields }: Pick<Collection, 'id' | 'fields'>): Promise<Begins> {
  if (!fields.some(namesWriter)) return {};
  const own = await readOwn(id).catch(() => undefined);
  const start: Data = {};
  const refs: Choice[] = [];
  for (const field of fields.filter(namesWriter)) {
    const item = own?.fields[field.key]?.item;
    if (!item) continue;
    start[field.key] = field.type === 'multiref' ? [item.id] : item.id;
    refs.push(item);
  }
  return refs.length ? { start, refs } : {};
}
