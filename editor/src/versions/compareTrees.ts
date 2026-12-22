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

/** Count changes from the saved version to the current draft by stable element ID. */
export function compareTrees(saved: Node, draft: Node) {
  const before = indexTree(saved);
  const after = indexTree(draft);
  const counts = { added: 0, removed: 0, edited: 0, moved: 0 };
  for (const id of before.keys()) {
    if (!after.has(id)) counts.removed++;
  }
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
      counts.added++;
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
    ) counts.edited++;
    if (previous.parent !== current.parent || beforeOrder.get(id) !== afterOrder.get(id)) counts.moved++;
  }
  return counts;
}
