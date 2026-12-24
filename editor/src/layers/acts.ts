/** What can be done with a whole block, for the canvas, the panel and the keyboard alike. */
import { blockOf } from '../blocks/registry';
import type { Node, NodeId, Op } from '../state/types';
import { siblingMoveOp } from './move';
import { alike, copyOf } from './repeat';

type Insert = Extract<Op, { op: 'insert' }>;

export interface Place {
  node: Node;
  parent: Node;
  index: number;
  /** From the page down to `parent`. */
  around: Node[];
}

/** Where a block is. Nothing for the page itself. */
export function placeOf(root: Node, id: NodeId | null, around: Node[] = []): Place | undefined {
  const here = [...around, root];
  for (const [index, node] of root.children.entries()) {
    if (node.id === id) return { node, parent: root, index, around: here };
    const found = placeOf(node, id, here);
    if (found) return found;
  }
}

/** What the entries of a box are called, as in "Add another price". */
export function repeats(node: Node): string {
  return (node.kind === 'section' || node.kind === 'container') && node.props.repeats ? node.props.repeats : '';
}

const twin = ({ parent, node }: Place) => parent.children.some((other) => other !== node && alike(other, node));

/** Whether there can be one more of a block: it is an entry, or stands beside another like it. */
export const mayRepeat = (at: Place) => !!repeats(at.parent) || twin(at);

/** Without the permission to change the design, only what leaves the page as it was built. */
export function mayRemove(at: Place, design: boolean): boolean {
  return design || !!blockOf(at.node.kind)?.plain || (at.node.kind === 'section' && at.around.length === 1) || twin(at);
}

/** The entry a block belongs to: the direct child of the nearest box that repeats its entries. */
export function entryOf(root: Node, id: NodeId): Place | undefined {
  let at = placeOf(root, id);
  while (at && !repeats(at.parent)) at = placeOf(root, at.parent.id);
  return at;
}

/** One more of a block, right after it. */
export function againOp({ node, parent, index }: Place): Insert {
  return { op: 'insert', parent: parent.id, index: index + 1, node: copyOf(node) };
}

/** One more entry at the end of a box, made like its last one. */
export function anotherOp(box: Node): Insert | null {
  const last = box.children.at(-1);
  return last ? againOp({ node: last, parent: box, index: box.children.length - 1, around: [] }) : null;
}

/** The first block in it that somebody writes in. */
export function firstWords(node: Node): Node | undefined {
  if (/^(heading|text|button|link)$/.test(node.kind) && !node.binding) return node;
  for (const child of node.children) {
    const found = firstWords(child);
    if (found) return found;
  }
}

export const shiftOp = (root: Node, id: NodeId, dir: 'up' | 'down') => siblingMoveOp(root, id, dir);
