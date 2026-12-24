import { blockName } from '../blocks/registry';
import type { Node } from '../state/types';

/** What the entries of a box are called, as in "Add another price". */
export function repeats(node: Node): string {
  return 'repeats' in node.props ? node.props.repeats ?? '' : '';
}

/** What people call a block: `Price` for an entry of a price list, which is a box to us. */
export function calledIn({ node, parent }: { node: Node; parent: Node }): string {
  const word = repeats(parent);
  return word ? word.charAt(0).toUpperCase() + word.slice(1) : blockName(node.kind);
}
