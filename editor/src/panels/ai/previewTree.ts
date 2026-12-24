import type { Node, Patch } from '../../state/types';
import { t } from '../../words';

export const PROPOSAL_CONFLICT =
  t('panels.ai.previewTree.the_page_changed_and_this');

/** Apply a proposal to a copy of the current page, so later edits stay in the preview. */
export function previewTree(
  root: Node,
  patch: Patch,
  apply: (root: Node, patch: Patch) => Node,
): Node {
  return apply(structuredClone(root), patch);
}

export type PreviewOutcome = { ok: true; root: Node } | { ok: false; message: string };

/** Keep is refused once the open proposal no longer applies. Undo stays available. */
export function proposalChoice(conflict: boolean): { keep: boolean; undo: boolean } {
  return { keep: !conflict, undo: true };
}

/** A patch that no longer applies is a conflict, not an empty preview. */
export function previewOutcome(
  root: Node,
  patch: Patch,
  apply: (root: Node, patch: Patch) => Node,
): PreviewOutcome {
  try {
    return { ok: true, root: previewTree(root, patch, apply) };
  } catch {
    return { ok: false, message: PROPOSAL_CONFLICT };
  }
}
