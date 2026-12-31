/** How the edits of an item are saved. See api/queue.ts for the queue. */
import { bytes, Queue, readJournals, type Batch, type Env, type Journal, type Target, type Wire } from '../api/queue';
import { joinWas, type Was } from '../api/was';
import { isRecord } from '../state/guards';
import type { Content, Data, ItemDoc, Value } from './model';
import { t } from '../words';

/** One field of an item with its new value, or none to empty it. `$slug` and `$seo.title` are not fields. */
export interface ItemOp {
  id: string;
  prop: string;
  value?: Value;
  /** Of a text of several paragraphs: what it said on the screen before this edit. */
  was?: Was;
}
export type ItemBatch = Batch<ItemOp>;

export interface ItemTarget extends Target {
  collection: string;
  /** The server does not know of it yet. */
  fresh?: boolean;
  /** What a new item begins with beside the defaults of its fields. */
  start?: Data;
}

export const JOURNAL = 'gesso:qi:';
export const SLUG = '$slug';
export const SEO = '$seo.';
/** Stands for the content of the live version. */
const LIVE = '$live';
/** The date somebody chose for lists, feeds and search engines. */
export const PUBLISHED_AT = SEO + 'published_at';

/** One text of an item, as `MAX_TEXT` in gesso-core has it. */
const MAX_TEXT_BYTES = 512 * 1024;
/** Below the server's 1 MiB for a request. */
const MAX_BATCH_BYTES = 1000 * 1024;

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

/** What the texts among these edits said before. Two people can write in one. */
function wasThere(patch: readonly ItemOp[]) {
  const texts = patch.filter(({ was }) => was).map(({ prop, was }) => [prop, was!] as const);
  return texts.length ? { was: Object.fromEntries(texts) } : {};
}

const said = (value: Value | undefined) => (typeof value === 'string' ? value : '');

/** Only the last edit of each field, which stands for the ones before it. */
function squash(patch: readonly ItemOp[]): ItemOp[] {
  const out = new Map<string, ItemOp>();
  for (const op of patch) {
    const before = out.get(op.prop);
    out.set(op.prop, before ? { ...op, was: joinWas(before.was, said(before.value), said(op.value)) } : op);
  }
  return [...out.values()];
}

/** Whether the server's name for an input, such as `slug` or `rows[2].label`, means `prop`. */
export const isAt = (prop: string, field: string) =>
  prop === field || prop === '$' + field || prop === field.split(/[[.]/)[0];

/** Counts only a text that may be over the limit: this runs for every batch. */
function tooLong(value: Value | undefined): string | undefined {
  if (typeof value !== 'string' || value.length * 3 <= MAX_TEXT_BYTES) return undefined;
  const size = bytes(value);
  if (size <= MAX_TEXT_BYTES) return undefined;
  return t('collections.wire.this_text_is_too_long', { ceil: Math.ceil(size / 1024).toLocaleString(), value: MAX_TEXT_BYTES / 1024 });
}

const weight = (patch: readonly ItemOp[]) => bytes(JSON.stringify(patch));
const fits = (patch: readonly ItemOp[]) => patch.length < 2 || weight(patch) <= MAX_BATCH_BYTES;

const wire: Wire<ItemOp, ItemDoc, ItemTarget> = {
  noun: t('collections.model.item'),
  journal: JOURNAL,
  request({ base, client, batch, accept, yields, patch }, target) {
    const user = target.user || undefined;
    if (target.fresh) {
      const { set, unset = [], slug, seo } = writeOf(patch);
      // Something emptied stays empty instead of getting the default of its field.
      const data = { ...target.start, ...set, ...Object.fromEntries(unset.map((key) => [key, null])) };
      return {
        url: `/api/editor/collections/${encodeURIComponent(target.collection)}/items`,
        method: 'POST',
        body: JSON.stringify({ id: target.page, user, slug, data, seo }),
      };
    }
    return {
      url: '/api/editor/items/' + encodeURIComponent(target.page),
      method: 'PATCH',
      body: JSON.stringify({ base, client, batch, accept, yields, user, ...writeOf(patch), ...wasThere(patch) }),
    };
  },
  nodeOf: (op) => op.id,
  fieldOf: (op) => op.prop,
  squash,
  replaces(op, refused) {
    op.was = joinWas(refused.was, said(refused.value), said(op.value));
  },
  fits,
  split(patch) {
    const out: ItemOp[][] = [];
    for (const op of patch) {
      const last = out.at(-1);
      if (last && fits([...last, op])) last.push(op);
      else out.push([op]);
    }
    return out;
  },
  refuse: ({ value }) => tooLong(value),
  isFor: ({ prop }, field) => isAt(prop, field),
  theirs: ({ item }) => (isRecord(item) ? (item as unknown as ItemDoc) : null),
  arrived(target) {
    target.fresh = false;
  },
};

/** What the server left out of its answer, since this tab sent it or had it: see `ItemOut::leave_out` in gesso-server. */
function putBack({ same, ...reply }: Record<string, unknown>, patch: readonly ItemOp[], had?: ItemDoc) {
  const doc = reply as unknown as ItemDoc;
  const { set } = writeOf(patch);
  for (const key of (same as string[] | undefined) ?? []) {
    if (key === LIVE) doc.live!.data = had!.live!.data;
    else doc.data[key] = set?.[key] ?? had!.data[key]!;
  }
  return reply;
}

export class ItemQueue extends Queue<ItemOp, ItemDoc, ItemTarget> {
  /** `doc` is the item as this tab got it last. */
  constructor(target: ItemTarget, env: Env, left?: { client: string; items: ItemBatch[] }, doc?: () => ItemDoc) {
    // As it was when the edits went out. Another answer can come before the one to them.
    let had: ItemDoc | undefined;
    super({
      ...wire,
      request(batch, to) {
        const out = wire.request(batch, to);
        had = doc?.();
        return to.fresh || !had?.texts ? out : { ...out, url: `${out.url}?have=${had.texts}` };
      },
    }, target, { ...env, saved: (reply, patch) => env.saved?.(putBack(reply, patch, had), patch) }, left);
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
