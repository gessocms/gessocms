import content from 'virtual:blocks/content';
import { blockOf } from '../blocks/registry';
import type { Node } from '../state/types';
import { newNodeId } from './blocks';

type Props = Record<string, unknown>;

/** Whether a property is something that writing changes. */
const says = (kind: string, name: string) => !!blockOf(kind)?.props[name] && content.includes(name);

/** Text that can be formatted stays so, and the drawing beside a line belongs to its look. */
const KEPT = ['rich', 'icon'];

/**
 * `from` once more: its blocks, look and connections, and none of its words, links or pictures.
 * What waits for its words is marked, so that visitors do not see it until then.
 * The server has the same in crates/gesso-core/src/repeat.rs.
 */
export function copyOf(from: Node, newId: () => string = newNodeId): Node {
  const id = newId();
  const block = blockOf(from.kind);
  const props: Props = {};
  for (const [name, value] of Object.entries(from.props as Props)) {
    // An address on the page is there once.
    if (name !== 'anchor' && (KEPT.includes(name) || !says(from.kind, name))) props[name] = value;
  }
  if (block?.text) props[block.text] = '';
  if (block?.props.optional) props.optional = true;
  return {
    id,
    kind: from.kind,
    props,
    ...(from.style && { style: { ...from.style } }),
    ...(from.binding && { binding: from.binding }),
    children: from.children.map((child) => copyOf(child, newId)),
  } as unknown as Node;
}

/** The properties that writing does not change, in a fixed order. */
function design(node: Node): string {
  const props = Object.entries(node.props as Props).filter(([name]) => name !== 'anchor' && !says(node.kind, name));
  const sorted = (entries: [string, unknown][]) => entries.sort(([a], [b]) => (a < b ? -1 : 1));
  return JSON.stringify([node.kind, sorted(props), sorted(Object.entries(node.style ?? {})), node.binding ?? null]);
}

/** The children, with one for each run of the same. */
function entries(node: Node): Node[] {
  const out: Node[] = [];
  for (const child of node.children) if (!out.length || !alike(out[out.length - 1], child)) out.push(child);
  return out;
}

/** Whether two blocks are the same but for what they say. How many entries a list in them has does not matter. */
export function alike(a: Node, b: Node): boolean {
  if (design(a) !== design(b)) return false;
  const [mine, theirs] = [entries(a), entries(b)];
  return mine.length === theirs.length && mine.every((child, i) => alike(child, theirs[i]));
}
