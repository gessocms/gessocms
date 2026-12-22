import { applyPatch, findNode, findParent, MAX_OPS } from './patch';
import type { Node, NodeId, Op, Patch } from './types';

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
  /** When false, a later edit must not fold into this step. */
  coalesce?: boolean;
}

export function isDocUndoTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el.closest('[data-doc-input]')) return true;
  if (el.isContentEditable || el.closest('[contenteditable="true"]')) return false;
  return !/INPUT|TEXTAREA|SELECT/.test(el.tagName);
}

function indexOf(parent: Node, id: NodeId): number {
  const i = parent.children.findIndex((c) => c.id === id);
  if (i < 0) throw new Error(`node ${id} not found`);
  return i;
}

/** Inverse of `patch` on `root`, plus the tree after applying `patch` (one walk, not two). */
export function invertPatch(root: Node, patch: Patch): { inverse: Patch; next: Node } {
  if (patch.length > MAX_OPS) throw new Error('too many ops');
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

function pairWeight(p: ChangePair): number {
  return JSON.stringify(p.patch).length + JSON.stringify(p.inverse).length;
}

function sameSet(a: Patch, b: Patch): boolean {
  return (
    a.length === 1 &&
    b.length === 1 &&
    a[0].op === 'set' &&
    b[0].op === 'set' &&
    a[0].id === b[0].id &&
    a[0].prop === b[0].prop
  );
}

export function pushHistory(
  undo: ChangePair[],
  pair: ChangePair,
  selection: NodeId | null,
): ChangePair[] {
  const prev = undo[undo.length - 1];
  if (
    prev &&
    pair.coalesce !== false &&
    prev.coalesce !== false &&
    sameSet(prev.patch, pair.patch) &&
    prev.selection === selection &&
    pair.at - prev.at < COALESCE_MS &&
    pair.at - prev.since < MAX_COALESCE_MS
  ) {
    return trimHistory([...undo.slice(0, -1), { ...prev, patch: pair.patch, at: pair.at }]);
  }
  return trimHistory([...undo, pair]);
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

/** Fingerprint so restored undo stacks only apply to the same tree. */
export function treeStamp(n: Node): string {
  return JSON.stringify(n);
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
