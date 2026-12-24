import type { Node } from '../state/types';

/** The text of a new page that waits for its first words. */
export function emptyText(root: Node): string | undefined {
  if (root.kind === 'text' && root.props.optional && !root.props.text) return root.id;
  for (const child of root.children) {
    const found = emptyText(child);
    if (found) return found;
  }
}
