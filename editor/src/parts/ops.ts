import { newNodeId } from '../layers/blocks';
import type { Node, NodeId, Op } from '../state/types';
import { asSections, type SharedPart } from './parts';

export type PartNode = Extract<Node, { kind: 'part' }>;

const parentOf = (root: Node, id: NodeId): Node | undefined =>
  root.children.some((child) => child.id === id) ? root : root.children.map((child) => parentOf(child, id)).find(Boolean);

/** Put other blocks in the place of one, as one step to undo. */
function replace(root: Node, id: NodeId, blocks: Node[]): Op[] {
  const parent = parentOf(root, id);
  if (!parent) return [];
  const index = parent.children.findIndex((child) => child.id === id);
  const inserts = blocks.map((node, i): Op => ({ op: 'insert', parent: parent.id, index: index + i, node }));
  return [{ op: 'remove', id }, ...inserts];
}

export const partNode = (part: string): PartNode => ({ id: newNodeId(), kind: 'part', props: { part }, children: [] });

/** The section `id` becomes a use of the part that was made of it. */
export function toPart(root: Node, id: NodeId, part: string): { patch: Op[]; id: NodeId } {
  const node = partNode(part);
  return { patch: replace(root, id, [node]), id: node.id };
}

/** "Use as a normal section": the blocks of the part, as this page shows them, belong to the page now. */
export function toSections(root: Node, node: PartNode, part: SharedPart): { patch: Op[]; id: NodeId | null } {
  const blocks = asSections(node, part, newNodeId);
  return { patch: replace(root, node.id, blocks), id: blocks[0]?.id ?? null };
}
