import CONTENT from 'virtual:blocks/content';
import { start as STARTS } from 'virtual:blocks/start';
import { blockOf, type BlockKind } from '../blocks/registry';
import type { Node } from '../state/types';

const listed = (of: object | undefined) => JSON.stringify(Object.entries(of ?? {}).sort());

function design(node: Node): Record<string, unknown> {
  return Object.fromEntries(Object.entries(node.props).filter(([name]) => !CONTENT.includes(name) && name !== 'anchor'));
}

/** With the size as blocks had it before sizes followed the text size of the visitor. */
const old = (style: string) => style.replace(/([\d.]+)rem/, (_, rem) => rem * 16 + 'px');

/** It looks as every new one of its kind does, and so does all in it. */
function isFresh(node: Node): boolean {
  const start = STARTS[node.kind as BlockKind];
  if (!blockOf(node.kind)?.plain || node.binding || 'anchor' in node.props) return false;
  const { margin: _, ...style } = node.style ?? {};
  return (
    Object.entries(design(node)).every(([name, value]) => start?.props?.[name] === value) &&
    ['[]', old(listed(start?.style))].includes(old(listed(style))) &&
    node.children.every(isFresh)
  );
}

/** Two blocks with the same one are alike but for their words. */
function shape(node: Node): string {
  const inside = new Set(node.children.filter((child) => !isFresh(child)).map(shape));
  return JSON.stringify([node.kind, listed(design(node)), listed(node.style), node.binding ?? null, [...inside].sort()]);
}

/** It can be added again as it is, but for a text style. */
const isLoose = (node: Node): boolean =>
  node.kind === 'section' || isFresh(node) || (!!blockOf(node.kind)?.plain && !node.binding && listed(node.style) === '[]' && node.children.every(isLoose));

/**
 * Whether somebody may take this block away who may not change the design: it can be added again as
 * it is, or one like it stays beside it. The server decides, with the rules in gesso-core/src/guard.rs.
 */
export function mayRemove(parent: Node, node: Node): boolean {
  return isLoose(node) || parent.children.some((other) => other !== node && shape(other) === shape(node));
}
