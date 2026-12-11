import type { Node, Patch } from '../../state/types';

/** Apply a proposal to a copy of the current page, so later edits stay in the preview. */
export function previewTree(
  root: Node,
  patch: Patch,
  apply: (root: Node, patch: Patch) => Node,
): Node {
  return apply(structuredClone(root), patch);
}
