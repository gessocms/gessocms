/** How the edits of an item are saved. See api/queue.ts for the queue. */
import { Queue, readJournals, type Batch, type Env, type Journal, type Target, type Wire } from '../api/queue';
import { isRecord } from '../state/guards';
import type { Content, Data, ItemDoc, Value } from './model';

/** One field of an item with its new value, or none to empty it. `$slug` and `$seo.title` are not fields. */
export interface ItemOp {
  id: string;
  prop: string;
  value?: Value;
}
export type ItemBatch = Batch<ItemOp>;

export interface ItemTarget extends Target {
  collection: string;
  /** The server does not know of it yet. */
  fresh?: boolean;
}

export const JOURNAL = 'gesso:qi:';
export const SLUG = '$slug';
export const SEO = '$seo.';

const cleared = (value: Value | undefined) => value === undefined || value === null;

/** The body of a request that makes these edits. */
export function writeOf(patch: readonly ItemOp[]) {
  const out: { slug?: string; set?: Data; unset?: string[]; seo?: Data } = {};
  for (const { prop, value } of patch) {
    if (prop === SLUG) out.slug = String(value ?? '');
    else if (prop.startsWith(SEO)) (out.seo ??= {})[prop.slice(SEO.length)] = value ?? null;
    else if (cleared(value)) (out.unset ??= []).push(prop);
    else (out.set ??= {})[prop] = value!;
  }
  return out;
}

const wire: Wire<ItemOp, ItemDoc, ItemTarget> = {
  noun: 'item',
  journal: JOURNAL,
  request({ base, client, batch, accept, patch }, target) {
    const user = target.user || undefined;
    if (target.fresh) {
      const { set, unset = [], slug, seo } = writeOf(patch);
      // Something emptied stays empty instead of getting the default of its field.
      const data = { ...set, ...Object.fromEntries(unset.map((key) => [key, null])) };
      return {
        url: `/api/editor/collections/${encodeURIComponent(target.collection)}/items`,
        method: 'POST',
        body: JSON.stringify({ id: target.page, user, slug, data, seo }),
      };
    }
    return {
      url: '/api/editor/items/' + encodeURIComponent(target.page),
      method: 'PATCH',
      body: JSON.stringify({ base, client, batch, accept, user, ...writeOf(patch) }),
    };
  },
  nodeOf: (op) => op.id,
  fieldOf: (op) => op.prop,
  squash: (patch) => [...new Map(patch.map((op) => [op.prop, op])).values()],
  fits: () => true,
  split: (patch) => [patch],
  theirs: ({ item }) => (isRecord(item) ? (item as unknown as ItemDoc) : null),
  arrived(target) {
    target.fresh = false;
  },
};

export class ItemQueue extends Queue<ItemOp, ItemDoc, ItemTarget> {
  constructor(target: ItemTarget, env: Env, left?: { client: string; items: ItemBatch[] }) {
    super(wire, target, env, left);
  }
}

export type ItemJournal = Journal<ItemOp, ItemTarget>;
export const itemJournals = (storage: Storage | null, user: string): ItemJournal[] =>
  readJournals<ItemOp, ItemTarget>(storage, user, JOURNAL);

/** The item with edits on top. */
export function withEdits(content: Content, patches: Iterable<readonly ItemOp[]>): Content {
  const out = { slug: content.slug, data: { ...content.data }, seo: { ...content.seo } };
  for (const { prop, value } of [...patches].flat()) {
    if (prop === SLUG) {
      out.slug = String(value ?? '');
      continue;
    }
    const seo = prop.startsWith(SEO);
    const [part, key] = seo ? [out.seo, prop.slice(SEO.length)] : [out.data, prop];
    if (cleared(value)) delete part[key];
    else part[key] = value!;
  }
  return out;
}

export function valueOf(content: Content, prop: string): Value | undefined {
  if (prop === SLUG) return content.slug;
  return prop.startsWith(SEO) ? content.seo[prop.slice(SEO.length)] : content.data[prop];
}
