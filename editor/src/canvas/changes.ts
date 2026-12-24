import type { Node } from '../state';

/** Where a node is, by the place of each child on the way, and what is there now. With `own`, its children are the same or have changes of their own. */
export type Change = [at: number[], node: Node, own: boolean];

/** What makes `from` into `to`. An edit keeps every node that it does not touch, so only those are looked at. */
export function changes(from: Node, to: Node, at: number[] = []): Change[] {
  if (from === to) return [];
  // The blocks of a shared part are put in place later.
  if (from.id !== to.id || from.kind !== to.kind || to.kind === 'part' || from.children.length !== to.children.length) return [[at, to, false]];
  const inside = to.children.flatMap((child, i) => changes(from.children[i]!, child, [...at, i]));
  const same = from.props === to.props && from.style === to.style && from.content === to.content && from.binding === to.binding;
  return same ? inside : [[at, { ...to, children: [] }, true], ...inside];
}
