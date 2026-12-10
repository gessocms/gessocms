import { isContainerKind, isNodeKind } from '../canvas/kinds';
import type { Node, NodeId, Op } from '../state';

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
