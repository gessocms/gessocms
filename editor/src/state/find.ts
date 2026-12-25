import type { Node, NodeId } from './types';

export function findNode(root: Node, id: NodeId): Node | undefined {
  if (root.id === id) return root;
  for (const c of root.children) {
    const f = findNode(c, id);
    if (f) return f;
  }
  return undefined;
}

/** The first block with a link that somebody wrote to one of these addresses, in its words or as where it leads. */
export function findLinking(root: Node, paths: string[]): Node | undefined {
  // A slash at the end makes no other address of it. What follows the address closes it.
  const own = JSON.stringify(root.props);
  if (paths.some((path) => [...own.matchAll(/["=](\/[^"\\#?]*)/g)].some(([, to]) => bare(to!) === bare(path)))) return root;
  for (const child of root.children) {
    const found = findLinking(child, paths);
    if (found) return found;
  }
}

const bare = (path: string) => path.replace(/\/+$/, '');

export function subtreeIds(node: Node): NodeId[] {
  return [node.id, ...node.children.flatMap(subtreeIds)];
}
