import { blockOf } from '../blocks/registry';
import type { Node } from '../state/types';

/** What a block says, as `content` in crates/gesso-core/src/blocks.json. The rest is design. */
export const CONTENT = ['text', 'label', 'href', 'src', 'alt', 'rich', 'own'];

const listed = (of: object | undefined) => JSON.stringify(Object.entries(of ?? {}).sort());

function design(node: Node): Record<string, unknown> {
  return Object.fromEntries(Object.entries(node.props).filter(([name]) => !CONTENT.includes(name) && name !== 'anchor'));
}

/** It looks as every new one of its kind does. */
function isFresh(node: Node): boolean {
  const { start, plain } = blockOf(node.kind) ?? {};
  if (!plain || node.binding || 'anchor' in node.props) return false;
  const { margin: _, ...style } = node.style ?? {};
  return (
    Object.entries(design(node)).every(([name, value]) => start?.props?.[name] === value) &&
    [listed({}), listed(start?.style)].includes(listed(style))
  );
}

/** Two blocks with the same one are alike but for their words. */
function shape(node: Node): string {
  const inside = new Set(node.children.filter((child) => !isFresh(child)).map(shape));
  return JSON.stringify([node.kind, listed(design(node)), listed(node.style), node.binding ?? null, [...inside].sort()]);
}

/**
 * Whether somebody may take this block away who may not change the design: it can be added again as
 * it is, or one like it stays beside it. The server decides, with the rules in gesso-core/src/guard.rs.
 */
export function mayRemove(parent: Node, node: Node): boolean {
  if (node.kind === 'section' || isFresh(node)) return true;
  if (blockOf(node.kind)?.plain && !node.binding && listed(node.style) === '[]') return true;
  return parent.children.some((other) => other !== node && shape(other) === shape(node));
}
