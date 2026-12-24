import type { Node, Patch } from '../../state/types';

/** Apply a proposal to a copy of the current page, so later edits stay in the preview. */
export function previewTree(
  root: Node,
  patch: Patch,
  apply: (root: Node, patch: Patch) => Node,
): Node {
  return apply(structuredClone(root), patch);
}

export type PreviewOutcome = { ok: true; root: Node } | { ok: false };

/** A patch that no longer applies has no preview. Keep asks the server, which knows why. */
export function previewOutcome(
  root: Node,
  patch: Patch,
  apply: (root: Node, patch: Patch) => Node,
): PreviewOutcome {
  try {
    return { ok: true, root: previewTree(root, patch, apply) };
  } catch {
    return { ok: false };
  }
}
