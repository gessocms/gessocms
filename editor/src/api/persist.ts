/** How the edits of a page are saved. See queue.ts for the queue. */
import { edited } from '../state/standing';
import { isRecord } from '../state/guards';
import { squash } from '../state/history';
import type { Node, Op, Page, Patch } from '../state/types';
import { bytes, Queue, readJournals as read, type Batch, type Env, type Journal as Kept, type Target, type Wire } from './queue';
import { joinWas, type Was } from './was';
import { t } from '../words';

/** Below the server's 256 ops and 64 KiB per patch. */
const MAX_BATCH_OPS = 200;
const MAX_BATCH_BYTES = 48 * 1024;

export const JOURNAL = 'gesso:q:';

export type Item = Batch<Op>;
export type Journal = Kept<Op>;

export function changesUrl(t: Target): string {
  return `/api/editor/sites/${encodeURIComponent(t.site)}/pages/${encodeURIComponent(t.page)}/changes`;
}

/** The block an op changes. */
export function nodeOf(op: Op): string {
  return op.op === 'insert' ? op.node.id : op.id;
}

function subtree(node: Node): string[] {
  return [node.id, ...node.children.flatMap(subtree)];
}

/** The server's name for what an op changes. Same rules as `gesso_core::merge::field_of`. */
export function fieldOf(op: Op): string {
  switch (op.op) {
    case 'set':
    case 'unset':
      return ['text', 'label', 'rich'].includes(op.prop) ? 'text' : op.prop;
    case 'set_style':
    case 'unset_style':
      return 'style.' + op.prop;
    case 'set_content':
      return 'text';
    case 'set_binding':
      return 'binding';
    default:
      return 'block';
  }
}

function fits(patch: Patch): boolean {
  return patch.length <= MAX_BATCH_OPS && bytes(JSON.stringify(patch)) <= MAX_BATCH_BYTES;
}

/** Cut a patch the server would refuse for its size, such as putting back a very large section. */
export function split(patch: Patch): Patch[] {
  if (fits(patch)) return [patch];
  const out: Patch[] = [];
  let cur: Patch = [];
  const add = (op: Op) => {
    if (cur.length && !fits([...cur, op])) {
      out.push(cur);
      cur = [];
    }
    if (op.op !== 'insert' || !op.node.children.length || fits([op])) {
      cur.push(op);
      return;
    }
    const { node } = op;
    // Its blocks go one by one, so they are no ready-made section any more.
    add({ op: 'insert', parent: op.parent, index: op.index, node: { ...node, children: [] } });
    node.children.forEach((child, index) => add({ op: 'insert', parent: node.id, index, node: child }));
  };
  patch.forEach(add);
  if (cur.length) out.push(cur);
  return out;
}

type SetOp = Extract<Op, { op: 'set' }>;
/** An edit of a rich text knows what the text said before it, so that two people can write in one. */
export type Written = SetOp & { was?: Was };
const written = (patch: Patch): Written[] => patch.filter((op): op is Written => 'was' in op);
const textOf = (op: SetOp) => (typeof op.value === 'string' ? op.value : '');

/** The last edit of a text stands for the ones before it, and knows what was there before them all. */
function squashed(patch: Patch): Patch {
  const first = new Map<string, Written>();
  for (const op of written(patch)) if (!first.has(op.id)) first.set(op.id, op);
  return squash(patch).map((op) => {
    const before = op.op === 'set' && 'was' in op ? first.get(op.id) : undefined;
    if (!before || before === op) return op;
    const was = joinWas(before.was, textOf(before), textOf(op as SetOp));
    return Object.assign({}, op, { was });
  });
}

/** What the rich texts among these edits said before, by block. One that changes twice in here is compared as a whole. */
function wasThere(patch: Patch) {
  const all = written(patch);
  const texts = all.filter((op) => op.was && all.filter(({ id }) => id === op.id).length === 1).map((op) => [op.id, op.was] as const);
  return texts.length ? { was: Object.fromEntries(texts) } : {};
}

/** A ready-made section goes by its name, and the server builds the same blocks. */
function sent(op: Op): object {
  if ('was' in op) {
    const { was: _, ...plain } = op;
    return plain;
  }
  if (op.op !== 'insert' || !op.section) return op;
  const { parent, index, node, section } = op;
  return { op: 'insert_section', parent, index, section: section.name, ids: subtree(node), texts: section.texts };
}

const wire: Wire<Op, Page, Target> = {
  noun: t('api.persist.page'),
  journal: JOURNAL,
  request: ({ base, client, batch, accept, yields, patch }, target) => ({
    url: changesUrl(target),
    method: 'POST',
    body: JSON.stringify({ patch: patch.map(sent), keep: true, base, client, batch, accept, yields, user: target.user || undefined, ...wasThere(patch) }),
  }),
  nodeOf,
  fieldOf,
  squash: squashed,
  fits,
  split,
  theirs: ({ page }) => (isRecord(page) ? (page as unknown as Page) : null),
  needs: (op) => ('parent' in op ? op.parent : undefined),
  makes: (op) => (op.op === 'insert' ? subtree(op.node) : []),
};

export class SaveQueue extends Queue<Op, Page> {
  constructor(target: Target, env: Env, left?: { client: string; items: Item[] }) {
    super(wire, target, env, left);
  }
}

export const readJournals = (storage: Storage | null, user: string): Journal[] => read(storage, user, JOURNAL);

/** `root` with the waiting edits on top. An edit that no longer fits is left out; the server decides about it. */
export function overlay(page: Page, items: readonly Item[], apply: (root: Node, patch: Patch) => Node): Page {
  let { root } = page;
  for (const { patch } of items) {
    try {
      root = apply(root, patch);
    } catch {
      /* see above */
    }
  }
  return root === page.root ? page : { ...page, root, standing: page.standing && edited(page.standing) };
}
