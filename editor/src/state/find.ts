import type { Node, NodeId } from './types';

export function findNode(root: Node, id: NodeId): Node | undefined {
  if (root.id === id) return root;
  for (const c of root.children) {
    const f = findNode(c, id);
    if (f) return f;
  }
  return undefined;
}
