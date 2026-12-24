import sections from 'virtual:sections';
import { insertOp, newNodeId } from '../layers/blocks';
import type { Node, NodeId, Op, SectionTexts } from '../state/types';
import { buildSection } from './build';

/** The ready-made sections, in the order they are offered. */
export const SECTIONS = Object.entries(sections).map(([id, { name, about, search = '' }]) => ({ id, name, about, search }));

/** Put a ready-made section on the page. It is saved by its name, so that the design stays what the server knows. */
export function sectionOp(root: Node, selection: NodeId | null, id: string, texts: SectionTexts = {}): Extract<Op, { op: 'insert' }> | null {
  const section = Object.hasOwn(sections, id) ? sections[id] : undefined;
  // A section stands on its own, after the one that holds the selection.
  const top = section && root.children.find((child) => child.id === selection || holds(child, selection));
  const op = section && insertOp(root, null, buildSection(section, texts, newNodeId));
  if (!op) return null;
  return { ...op, ...(top && { index: root.children.indexOf(top) + 1 }), section: { name: id, texts } };
}

const holds = (node: Node, id: NodeId | null): boolean => node.children.some((child) => child.id === id || holds(child, id));
