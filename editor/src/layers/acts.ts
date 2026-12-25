/** What can be done with a whole block, for the canvas, the panel and the keyboard alike. */
import type { Node, NodeId, Op, Patch } from '../state/types';
import * as allowed from './allowed';
import { repeats } from './called';
import { siblingMoveOp } from './move';
import { newNodeId } from './basics';
import { alike, copyOf } from './repeat';
import { isCell, isRow } from './rows';

export { calledIn, repeats, wordOf } from './called';
export { isCell, isRow } from './rows';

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

const twin = ({ parent, node }: Place) => parent.children.some((other) => other !== node && alike(other, node));

/** Whether there can be one more of a block: it is an entry, or stands beside another like it. */
export const mayRepeat = (at: Place) => !isCell(at) && (!!repeats(at.parent) || twin(at));

/** Without the permission to change the design, only what leaves the page as it was built. The words in a cell go, and the cell stays. */
export function mayRemove(at: Place, design: boolean): boolean {
  if (isCell(at) && /^(heading|text)$/.test(at.node.kind) && !at.node.binding) return true;
  return design || allowed.mayRemove(at.parent, at.node);
}

/** What moves, goes and comes as a whole: the block, or for a cell of a table its row. Another cell in one row would push the prices under the wrong words. */
export const wholeOf = (root: Node, at: Place): Place => (isCell(at) ? placeOf(root, at.parent.id)! : at);

/** Where something new can stand near a block: beside it, or beside the table it is in. */
export function outside(root: Node, at: Place): Place {
  const table = isCell(at) ? at.around.at(-2) : isRow(at) ? at.parent : undefined;
  return table ? outside(root, placeOf(root, table.id)!) : at;
}

/** Leave a cell in its place with nothing in it. */
export function emptyOps({ node, parent, index }: Place): Patch {
  if (/^(heading|text)$/.test(node.kind) && !node.binding) {
    return 'text' in node.props && node.props.text ? [{ op: 'set', id: node.id, prop: 'text', value: '' }] : [];
  }
  return [{ op: 'remove', id: node.id }, { op: 'insert', parent: parent.id, index, node: { id: newNodeId(), kind: 'text', props: { text: '' }, children: [] } }];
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
  if (/^(heading|text|button|link|accordion)$/.test(node.kind) && !node.binding) return node;
  for (const child of node.children) {
    const found = firstWords(child);
    if (found) return found;
  }
}

export const shiftOp = (root: Node, id: NodeId, dir: 'up' | 'down') => siblingMoveOp(root, id, dir);
