import { blockName, shownName } from '../blocks/registry';
import type { Node } from '../state/types';
import { repeats, wordOf } from './repeating';

export { repeats, wordOf };

/** What people call a block: `Price` for an entry of a price list, which is a box to us. */
export function calledIn({ node, parent }: { node: Node; parent: Node }): string {
  const word = wordOf(parent);
  return word ? word.charAt(0).toUpperCase() + word.slice(1) : (shownName(node) ?? blockName(node.kind));
}
