import type { ContentApi, Item, ItemData, ItemStatus, ItemWrite } from './api';

/** An item as somebody left it in a form. */
export interface Draft {
  slug: string;
  data: ItemData;
  status: ItemStatus;
}

const client = crypto.randomUUID().replaceAll('-', '');
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** The fields that differ. Only these are sent, so what others changed stays. */
export function changesTo(item: Item, next: Pick<Draft, 'slug' | 'data'>): Pick<ItemWrite, 'slug' | 'set' | 'unset'> | null {
  const out: Pick<ItemWrite, 'slug' | 'set' | 'unset'> = {};
  if (next.slug !== item.slug) out.slug = next.slug;
  for (const key of new Set([...Object.keys(item.data), ...Object.keys(next.data)])) {
    const value = next.data[key] ?? null;
    if (same(value, item.data[key] ?? null)) continue;
    if (value === null) (out.unset ??= []).push(key);
    else (out.set ??= {})[key] = value;
  }
  return Object.keys(out).length ? out : null;
}

/** The draft holds edits that visitors do not see. */
export function isAhead(item: Item): boolean {
  return (
    !!item.live &&
    (item.live.slug !== item.slug || !same(item.live.data, item.data) || !same(item.live.seo ?? {}, item.seo ?? {}))
  );
}

export interface Saving {
  /** Run a change of the live site, which may need an approval. Undefined: it was not made. */
  live(kind: 'item.update' | 'item.unpublish', change: unknown, run: (api: ContentApi) => Promise<void>): Promise<unknown>;
  /** The draft is saved. What follows can still fail. */
  saved(item: Item): void;
}

/**
 * Save the draft, then publish it or take it down if the form says so. An item
 * that somebody took offline in the meantime stays offline: only choosing
 * another status changes the status.
 */
export async function saveItem(
  api: ContentApi,
  item: Item,
  next: Draft,
  to: Saving,
  { accept, draftOnly }: { accept?: number; draftOnly?: boolean } = {},
): Promise<{ item: Item; offline: boolean }> {
  const { id } = item;
  const change = changesTo(item, next);
  let saved = item;
  if (change) {
    const user = globalThis.__gesso?.user || undefined;
    saved = await api.patchItem(id, { ...change, base: item.revision, client, user, ...(accept === undefined ? {} : { accept }) });
    to.saved(saved);
  }
  const chosen = next.status !== item.status;
  const offline = !chosen && item.status === 'published' && saved.status === 'draft';
  const publish = next.status === 'published' && !offline && !draftOnly && (chosen || isAhead(saved));
  const unpublish = chosen && next.status === 'draft' && saved.status === 'published';
  if (!publish && !unpublish) return { item: saved, offline };
  const { revision } = saved;
  const done = publish
    ? await to.live('item.update', { status: 'published' }, (via) => via.publishItem(id, revision))
    : await to.live('item.unpublish', undefined, (via) => via.unpublishItem(id));
  return { item: done ? await api.getItem(id) : saved, offline };
}
