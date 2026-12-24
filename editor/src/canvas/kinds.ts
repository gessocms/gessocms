import { blockName, blockOf, isBlockKind } from '../blocks/registry';
import type { Node } from '../state/types';

export type NodeKind = Node['kind'];

export function isNodeKind(kind: string): kind is NodeKind {
  return kind === 'page' || isBlockKind(kind);
}

export function isContainerKind(kind: NodeKind): boolean {
  return kind === 'page' || !!blockOf(kind)?.box;
}

/** What people call it, as inside a sentence. */
export function kindLabel(kind: string): string {
  return blockName(kind).toLowerCase();
}
