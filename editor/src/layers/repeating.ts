import own from 'virtual:entry-words';
import type { Node, NodeId } from '../state/types';

/** What the entries of a box are called, as in "Add another price". */
export function repeats(node: Node): string {
  return 'repeats' in node.props ? node.props.repeats ?? '' : '';
}

/** The same word in the language of the editor. One that somebody chose is as they wrote it. */
export function wordOf(node: Node): string {
  const word = repeats(node);
  return Object.hasOwn(own, word) ? own[word]! : word;
}

/** The nearest box around a block that repeats its entries. The bar of a phone asks, without the tools that act on it. */
export function repeating(root: Node, id: NodeId): Node | undefined {
  let found: Node | undefined;
  const walk = (node: Node): boolean => {
    if (node.id === id) return true;
    if (!node.children.some(walk)) return false;
    if (repeats(node)) found ??= node;
    return true;
  };
  walk(root);
  return found;
}
