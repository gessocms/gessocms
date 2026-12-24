import { applyPatch, findNode, findParent, MAX_OPS } from './patch';
import type { Node, NodeId, Op, Patch } from './types';
import { t } from '../words';

export const MAX_HISTORY = 100;
export const MAX_HISTORY_BYTES = 256 * 1024;
export const COALESCE_MS = 1000;
export const MAX_COALESCE_MS = 5000;

export interface ChangePair {
  patch: Patch;
  inverse: Patch;
  at: number;
  since: number;
  selection: NodeId | null;
  /** Edits with the same token belong to one step, however long it takes. */
  gesture?: string;
  /** When false, a later edit must not fold into this step. */
  coalesce?: boolean;
}

function indexOf(parent: Node, id: NodeId): number {
  const i = parent.children.findIndex((c) => c.id === id);
  if (i < 0) throw new Error(`node ${id} not found`);
  return i;
}

/** Inverse of `patch` on `root`, plus the tree after applying `patch` (one walk, not two). */
export function invertPatch(root: Node, patch: Patch): { inverse: Patch; next: Node } {
  if (patch.length > MAX_OPS) throw new Error(t('state.history.too_many_ops'));
  const inverse: Patch = [];
  let cur = root;
  for (const op of patch) {
    inverse.push(invertOp(cur, op));
    cur = applyPatch(cur, [op]);
  }
  inverse.reverse();
  return { inverse, next: cur };
}

function invertOp(root: Node, op: Op): Op {
  switch (op.op) {
    case 'insert': {
      return { op: 'remove', id: op.node.id };
    }
    case 'remove': {
      const node = findNode(root, op.id);
      const parent = findParent(root, op.id);
      if (!node || !parent) throw new Error(`node ${op.id} not found`);
      return { op: 'insert', parent: parent.id, index: indexOf(parent, op.id), node };
    }
    case 'move': {
      const parent = findParent(root, op.id);
      if (!parent) throw new Error(`node ${op.id} not found`);
      return { op: 'move', id: op.id, parent: parent.id, index: indexOf(parent, op.id) };
    }
    case 'set': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      const prev = (node.props as Record<string, unknown>)[op.prop];
      if (prev === undefined) return { op: 'unset', id: op.id, prop: op.prop };
      return { op: 'set', id: op.id, prop: op.prop, value: prev } as Op;
    }
    case 'unset': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      const prev = (node.props as Record<string, unknown>)[op.prop];
      if (prev === undefined) return op;
      return { op: 'set', id: op.id, prop: op.prop, value: prev } as Op;
    }
    case 'set_style': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      const prev = node.style ? Reflect.get(node.style, op.prop) : undefined;
      if (typeof prev !== 'string') return { op: 'unset_style', id: op.id, prop: op.prop };
      return { op: 'set_style', id: op.id, prop: op.prop, value: prev };
    }
    case 'unset_style': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      const prev = node.style ? Reflect.get(node.style, op.prop) : undefined;
      if (typeof prev !== 'string') return op;
      return { op: 'set_style', id: op.id, prop: op.prop, value: prev };
    }
    case 'set_content': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      return { op: 'set_content', id: op.id, content: node.content ?? null };
    }
    case 'set_binding': {
      const node = findNode(root, op.id);
      if (!node) throw new Error(`node ${op.id} not found`);
      return { op: 'set_binding', id: op.id, binding: node.binding ?? null };
    }
  }
}

const weights = new WeakMap<ChangePair, number>();

function pairWeight(p: ChangePair): number {
  let n = weights.get(p);
  if (n === undefined) {
    n = JSON.stringify(p.patch).length + JSON.stringify(p.inverse).length;
    weights.set(p, n);
  }
  return n;
}

/** What a field write touches. `null` for ops that add, remove or move a block. */
export function fieldKey(op: Op): string | null {
  switch (op.op) {
    case 'set':
    case 'unset':
      return `${op.id} p ${op.prop}`;
    case 'set_style':
    case 'unset_style':
      return `${op.id} s ${op.prop}`;
    case 'set_content':
      return `${op.id} c`;
    case 'set_binding':
      return `${op.id} b`;
    default:
      return null;
  }
}

/** The same edit in fewer ops: only the last write to a field counts. Never moves a write past a structural op. */
export function squash(ops: Patch): Patch {
  const out: Patch = [];
  let at = new Map<string, number>();
  for (const op of ops) {
    const key = fieldKey(op);
    if (key === null) {
      at = new Map();
      out.push(op);
      continue;
    }
    const i = at.get(key);
    if (i === undefined) at.set(key, out.push(op) - 1);
    else out[i] = op;
  }
  return out;
}

function fieldsOf(patch: Patch): string | null {
  const keys = patch.map(fieldKey);
  return keys.includes(null) ? null : keys.sort().join('\n');
}

function isOneStep(prev: ChangePair, pair: ChangePair, selection: NodeId | null): boolean {
  if (pair.coalesce === false || prev.coalesce === false || prev.gesture !== pair.gesture) return false;
  const fields = fieldsOf(pair.patch);
  if (fields === null) return false;
  if (pair.gesture) return fieldsOf(prev.patch) !== null;
  return (
    fieldsOf(prev.patch) === fields &&
    prev.selection === selection &&
    pair.at - prev.at < COALESCE_MS &&
    pair.at - prev.since < MAX_COALESCE_MS
  );
}

export function pushHistory(
  undo: ChangePair[],
  pair: ChangePair,
  selection: NodeId | null,
): ChangePair[] {
  const prev = undo[undo.length - 1];
  if (!prev || !isOneStep(prev, pair, selection)) return trimHistory([...undo, pair]);
  const before = new Map(squash([...pair.inverse, ...prev.inverse]).map((op) => [fieldKey(op), op]));
  const patch = squash([...prev.patch, ...pair.patch]).filter((op) => {
    // Dragged there and back again: nothing to undo for this field.
    const key = fieldKey(op);
    if (JSON.stringify(before.get(key)) !== JSON.stringify(op)) return true;
    before.delete(key);
    return false;
  });
  const rest = undo.slice(0, -1);
  if (!patch.length) return rest;
  return trimHistory([...rest, { ...prev, patch, inverse: [...before.values()], at: pair.at }]);
}

/**
 * The steps that can still run on `root`, which others changed. A step stays only if what it would
 * replace is exactly what it left behind, so undo never reverts someone else's edit.
 */
export function stillFits(root: Node, steps: ChangePair[], side: 'inverse' | 'patch'): ChangePair[] {
  const other = side === 'patch' ? 'inverse' : 'patch';
  const shape = (patch: Patch) =>
    patch
      .map((op) => canonical('index' in op ? { ...op, index: 0 } : op))
      .sort()
      .join();
  let cur = root;
  const kept: ChangePair[] = [];
  for (const pair of [...steps].reverse()) {
    try {
      const { inverse, next } = invertPatch(cur, pair[side]);
      if (shape(inverse) !== shape(pair[other])) continue;
      cur = next;
      kept.push(pair);
    } catch {
      /* the block is gone */
    }
  }
  return kept.reverse();
}

/** Drop oldest first. Never drop the newest entry, even if it alone exceeds the byte budget. */
export function trimHistory(next: ChangePair[]): ChangePair[] {
  while (
    next.length > 1 &&
    (next.length > MAX_HISTORY || next.reduce((n, p) => n + pairWeight(p), 0) > MAX_HISTORY_BYTES)
  ) {
    next.shift();
  }
  return next;
}

export const HISTORY_PREFIX = 'gesso:h:';

export type HistoryStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** JSON that does not depend on key order or on empty objects, which the server leaves out. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, v: unknown) => {
    if (!v || typeof v !== 'object' || Array.isArray(v)) return v;
    const keys = Object.keys(v).sort();
    return keys.length ? Object.fromEntries(keys.map((k) => [k, Reflect.get(v, k)])) : undefined;
  });
}

/** Fingerprint so restored undo stacks only apply to the same tree. */
export function treeStamp(n: Node): string {
  return canonical(n);
}

export function readHistory(
  store: HistoryStore | null | undefined,
  pageId: string,
  stamp: string,
): { undo: ChangePair[]; redo: ChangePair[] } | null {
  if (!store || !pageId) return null;
  try {
    const rec = JSON.parse(store.getItem(HISTORY_PREFIX + pageId) ?? '') as {
      s?: unknown;
      u?: ChangePair[];
      r?: ChangePair[];
    };
    if (rec.s !== stamp || !Array.isArray(rec.u) || !Array.isArray(rec.r)) return null;
    return { undo: trimHistory(rec.u), redo: trimHistory(rec.r) };
  } catch {
    return null;
  }
}

export function writeHistory(
  store: HistoryStore | null | undefined,
  pageId: string,
  stamp: string,
  undo: ChangePair[],
  redo: ChangePair[],
): void {
  if (!store || !pageId) return;
  try {
    const key = HISTORY_PREFIX + pageId;
    if (!undo.length && !redo.length) store.removeItem(key);
    else store.setItem(key, JSON.stringify({ s: stamp, u: undo, r: redo }));
  } catch {
    /* quota / private mode */
  }
}
