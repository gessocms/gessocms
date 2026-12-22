import type { Binding, Node } from '../state/types';

function indexTree(root: Node) {
  const nodes = new Map<string, { node: Node; parent: string | null }>();
  function visit(node: Node, parent: string | null) {
    nodes.set(node.id, { node, parent });
    for (const child of node.children) visit(child, node.id);
  }
  visit(root, null);
  return nodes;
}

function sameFields(a: Record<string, unknown>, b: Record<string, unknown>) {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => Object.is(a[key], b[key]));
}

function sameBinding(a: Binding | undefined, b: Binding | undefined) {
  return !a || !b ? a === b : sameFields({ ...a, list: a.list?.limit }, { ...b, list: b.list?.limit });
}

/** One element that is not the same in both trees. An edited element may have moved too. */
export interface Difference {
  kind: 'added' | 'removed' | 'edited' | 'moved';
  before?: Node;
  after?: Node;
  /** The element inside which it was added or from which it was removed or moved. */
  parent: string | null;
}

/** Find changes from the saved version to the current draft by stable element ID. */
export function diffTrees(saved: Node, draft: Node): Difference[] {
  const before = indexTree(saved);
  const after = indexTree(draft);
  const found: Difference[] = [];
  const beforeOrder = new Map<string, number>();
  const afterOrder = new Map<string, number>();
  for (const [left, right, order] of [[before, after, beforeOrder], [after, before, afterOrder]] as const) {
    for (const { node } of left.values()) {
      let position = 0;
      for (const child of node.children) {
        if (right.get(child.id)?.parent === node.id) order.set(child.id, position++);
      }
    }
  }
  for (const [id, current] of after) {
    const previous = before.get(id);
    if (!previous) {
      found.push({ kind: 'added', after: current.node, parent: current.parent });
      continue;
    }
    const a = previous.node;
    const b = current.node;
    if (
      a.kind !== b.kind ||
      a.content !== b.content ||
      !sameFields(a.props, b.props) ||
      !sameFields(a.style ?? {}, b.style ?? {}) ||
      !sameBinding(a.binding, b.binding)
    ) found.push({ kind: 'edited', before: a, after: b, parent: current.parent });
    if (previous.parent !== current.parent || beforeOrder.get(id) !== afterOrder.get(id)) {
      found.push({ kind: 'moved', before: a, after: b, parent: current.parent });
    }
  }
  for (const [id, { node, parent }] of before) {
    if (!after.has(id)) found.push({ kind: 'removed', before: node, parent });
  }
  return found;
}

export function compareTrees(saved: Node, draft: Node) {
  const counts = { added: 0, removed: 0, edited: 0, moved: 0 };
  for (const { kind } of diffTrees(saved, draft)) counts[kind]++;
  return counts;
}
