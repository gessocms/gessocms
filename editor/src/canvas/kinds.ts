import { blockName, blockOf, isBlockKind, shownName } from '../blocks/registry';
import type { Node } from '../state/types';
import { t } from '../words';

export type NodeKind = Node['kind'];

export function isNodeKind(kind: string): kind is NodeKind {
  return kind === 'page' || isBlockKind(kind);
}

export function isContainerKind(kind: NodeKind): boolean {
  return kind === 'page' || !!blockOf(kind)?.box;
}

/** What people call it, as inside a sentence. */
export function kindLabel(kind: string): string {
  return kind === 'page' ? t('canvas.kinds.page') : blockName(kind).toLowerCase();
}

/** The names of the blocks that add-ons bring, once somebody asked for them. */
export const addonNames = new Map<string, string>();

/** The same of a block, which can say more. */
export const blockLabel = (node: Pick<Node, 'kind' | 'props'>): string =>
  shownName(node) ?? addonNames.get((node.props as { block?: string }).block ?? '') ?? kindLabel(node.kind);
