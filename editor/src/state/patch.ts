import { hasValidProps, isNode } from './guards';
import type { Node, NodeId, Op, Patch } from './types';

export function findNode(root: Node, id: NodeId): Node | undefined {
  if (root.id === id) return root;
  for (const c of root.children) {
    const f = findNode(c, id);
    if (f) return f;
  }
  return undefined;
}

export function subtreeIds(node: Node): NodeId[] {
  return [node.id, ...node.children.flatMap(subtreeIds)];
}

function findParent(root: Node, id: NodeId): Node | undefined {
  for (const c of root.children) {
    if (c.id === id) return root;
    const f = findParent(c, id);
    if (f) return f;
  }
  return undefined;
}

/** Copy the path from root to `id`, replacing the node with `fn(node)`. Untouched branches are shared. */
function update(root: Node, id: NodeId, fn: (n: Node) => Node): Node {
  if (root.id === id) return fn(root);
  let changed = false;
  const children = root.children.map((c) => {
    const n = update(c, id, fn);
    if (n !== c) changed = true;
    return n;
  });
  return changed ? { ...root, children } : root;
}

function insertAt(list: Node[], index: number, node: Node): Node[] {
  if (!Number.isInteger(index) || index < 0 || index > list.length) throw new Error(`index ${index} out of range`);
  return [...list.slice(0, index), node, ...list.slice(index)];
}

function applyOp(root: Node, op: Op): Node {
  switch (op.op) {
    case 'insert': {
      if (!isNode(op.node)) throw new Error('invalid node');
      const ids = subtreeIds(op.node);
      if (new Set(ids).size !== ids.length || ids.some((id) => findNode(root, id))) {
        throw new Error(`node ${op.node.id} has duplicate ids`);
      }
      if (!findNode(root, op.parent)) throw new Error(`parent ${op.parent} not found`);
      return update(root, op.parent, (p) => ({ ...p, children: insertAt(p.children, op.index, op.node) }));
    }
    case 'remove': {
      if (op.id === root.id) throw new Error('cannot remove the root');
      const parent = findParent(root, op.id);
      if (!parent) throw new Error(`node ${op.id} not found`);
      return update(root, parent.id, (p) => ({ ...p, children: p.children.filter((c) => c.id !== op.id) }));
    }
    case 'move': {
      if (op.id === root.id) throw new Error('cannot move the root');
      const node = findNode(root, op.id);
      const from = findParent(root, op.id);
      if (!node || !from) throw new Error(`node ${op.id} not found`);
      if (!findNode(root, op.parent)) throw new Error(`parent ${op.parent} not found`);
      if (findNode(node, op.parent)) throw new Error('cannot move a node into itself');
      const without = update(root, from.id, (p) => ({ ...p, children: p.children.filter((c) => c.id !== op.id) }));
      return update(without, op.parent, (p) => ({ ...p, children: insertAt(p.children, op.index, node) }));
    }
    case 'set': {
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        const next = { ...n, props: { ...n.props, [op.prop]: op.value } };
        if (!hasValidProps(next)) throw new Error(`invalid ${op.prop} for ${n.kind}`);
        return next;
      });
    }
  }
}

/** Pure: returns a new tree, never mutates. Throws (leaving the input untouched) if any op is invalid. */
export function applyPatch(root: Node, patch: Patch): Node {
  return patch.reduce(applyOp, root);
}
