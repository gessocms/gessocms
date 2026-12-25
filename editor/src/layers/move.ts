import { isContainerKind, isNodeKind, kindLabel } from '../canvas/kinds';
import type { Node, NodeId, Op } from '../state';
import { t } from '../words';

export type DropWhere = 'before' | 'after' | 'inside';

/** Index expected by the store's `move` op: after the node has been removed from its old parent. */
export function moveOp(root: Node, id: NodeId, targetId: NodeId, where: DropWhere): Op | null {
  if (id === targetId || id === root.id) return null;

  const info = locate(root, id);
  const target = locate(root, targetId);
  if (!info || !target) return null;
  if (contains(info.node, targetId)) return null;

  let parent: NodeId;
  let index: number;

  if (where === 'inside') {
    if (!isContainerKind(target.node.kind)) return null;
    parent = targetId;
    index = target.node.children.length;
  } else {
    if (!target.parent) return null;
    parent = target.parent.id;
    const i = target.parent.children.findIndex((c) => c.id === targetId);
    index = where === 'before' ? i : i + 1;
  }

  // A cell stays in its row, and a table takes nothing from elsewhere: its rows have equally many cells.
  const inRow = (box: NodeId | undefined) => !!box && locate(root, box)?.parent?.kind === 'table';
  if (inRow(info.parent?.id) || (info.parent?.id !== parent && (inRow(parent) || locate(root, parent)?.node.kind === 'table'))) return null;

  if (info.parent && info.parent.id === parent) {
    const from = info.parent.children.findIndex((c) => c.id === id);
    if (from < index) index -= 1;
    if (from === index) return null;
  }

  return { op: 'move', id, parent, index };
}

export function siblingMoveOp(root: Node, id: NodeId, dir: 'up' | 'down'): Op | null {
  const info = locate(root, id);
  if (!info?.parent) return null;
  const sibs = info.parent.children;
  const i = sibs.findIndex((c) => c.id === id);
  if (dir === 'up') {
    if (i <= 0) return null;
    return moveOp(root, id, sibs[i - 1].id, 'before');
  }
  if (i < 0 || i >= sibs.length - 1) return null;
  return moveOp(root, id, sibs[i + 1].id, 'after');
}

export function dropAnnounce(where: DropWhere, kind: string): string {
  const label = kind ? kindLabel(kind) : t('layers.move.block');
  if (where === 'inside') return t('layers.move.drop_inside', { label });
  if (where === 'before') return t('layers.move.drop_before', { label });
  return t('layers.move.drop_after', { label });
}

export function dropWhere(kind: string, yInRow: number, height: number): DropWhere {
  const h = height > 0 ? height : 1;
  const t = yInRow / h;
  if (isNodeKind(kind) && isContainerKind(kind)) {
    if (t < 0.25) return 'before';
    if (t > 0.75) return 'after';
    return 'inside';
  }
  return t < 0.5 ? 'before' : 'after';
}

function contains(node: Node, id: NodeId): boolean {
  for (const c of node.children) {
    if (c.id === id || contains(c, id)) return true;
  }
  return false;
}

function locate(root: Node, id: NodeId): { node: Node; parent: Node | null } | undefined {
  if (root.id === id) return { node: root, parent: null };
  const walk = (parent: Node): { node: Node; parent: Node } | undefined => {
    for (const c of parent.children) {
      if (c.id === id) return { node: c, parent };
      const f = walk(c);
      if (f) return f;
    }
  };
  return walk(root);
}

const DROP_CLS = ['is-drop-before', 'is-drop-after', 'is-drop-inside'] as const;

/** Pointer drag for the layers tree. Kept out of the initial editor bundle. */
export function createLayerDrag(opts: {
  apply: (op: Op) => void;
  select: (id: string) => void;
  root: () => Node | undefined;
  say: (msg: string) => void;
}): {
  down: (e: PointerEvent) => void;
  move: (e: PointerEvent) => void;
  up: () => void;
  cancel: () => void;
  altMove: (id: string, dir: 'up' | 'down') => void;
} {
  let dragId: string | null = null;
  let dragEl: HTMLElement | null = null;
  let dragging = false;
  let x0 = 0;
  let y0 = 0;
  let drop: { el: HTMLElement; where: DropWhere } | null = null;

  const clearDrop = () => {
    drop?.el.classList.remove(...DROP_CLS);
    drop = null;
  };

  const end = () => {
    dragEl?.classList.remove('is-dragging');
    dragEl?.removeAttribute('aria-grabbed');
    dragEl = null;
    dragId = null;
    dragging = false;
    clearDrop();
  };

  return {
    down(e) {
      const row = e.currentTarget as HTMLElement;
      if ((e.target as HTMLElement).closest('[data-twist]')) return;
      const id = row.getAttribute('data-layer-id');
      if (!id) return;
      opts.select(id);
      const root = opts.root();
      if (!root || id === root.id) return;
      dragId = id;
      dragEl = row;
      dragging = false;
      x0 = e.clientX;
      y0 = e.clientY;
      row.setPointerCapture(e.pointerId);
    },
    move(e) {
      const id = dragId;
      if (!id) return;
      const dx = e.clientX - x0;
      const dy = e.clientY - y0;
      if (!dragging) {
        if (dx * dx + dy * dy < 16) return;
        dragging = true;
        dragEl?.classList.add('is-dragging');
        dragEl?.setAttribute('aria-grabbed', 'true');
        opts.say(t('layers.move.dragging_drop_on_a_layer'));
      }
      const hit = document.elementFromPoint(e.clientX, e.clientY);
      const row = hit instanceof Element ? hit.closest('[data-layer-id]') : null;
      if (!(row instanceof HTMLElement) || row.getAttribute('data-layer-id') === id) {
        clearDrop();
        return;
      }
      const r = row.getBoundingClientRect();
      const kind = row.getAttribute('data-kind') || '';
      const where = dropWhere(kind, e.clientY - r.top, r.height);
      if (drop?.el === row && drop.where === where) return;
      clearDrop();
      row.classList.add('is-drop-' + where);
      drop = { el: row, where };
      opts.say(dropAnnounce(where, kind));
    },
    up() {
      const id = dragId;
      const was = dragging;
      const targetId = drop?.el.getAttribute('data-layer-id');
      const where = drop?.where;
      end();
      const root = opts.root();
      if (!was || !id || !targetId || !where || !root) return;
      const op = moveOp(root, id, targetId, where);
      if (op) {
        opts.apply(op);
        opts.say(t('layers.move.moved'));
      }
    },
    cancel: end,
    altMove(id, dir) {
      const root = opts.root();
      if (!root) return;
      const op = siblingMoveOp(root, id, dir);
      if (op) opts.apply(op);
    },
  };
}
