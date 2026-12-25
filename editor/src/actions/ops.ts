/** What can be done with one block or several at once, as edits of the page. */
import { blockOf } from '../blocks/registry';
import { cssOk } from '../canvas/css';
import { newNodeId } from '../layers/basics';
import { mayHave } from '../panels/design/moments';
import { emptyOps, isCell, isRow, placeOf, type Place } from '../layers/acts';
import type { Node, NodeId, Op, Patch, StyleKey } from '../state/types';

/** These blocks as they stand on the page, from top to bottom. One inside another goes with it, and the page itself is none. */
export function chosen(root: Node, ids: readonly (NodeId | null)[]): Place[] {
  const out: Place[] = [];
  const walk = (parent: Node, around: Node[]) =>
    parent.children.forEach((node, index) => (ids.includes(node.id) ? out.push({ node, parent, index, around }) : walk(node, [...around, node])));
  walk(root, [root]);
  return out;
}

/** Taking blocks away, and where to go on: the next one that stays. */
export function removeOps(places: Place[]): { patch: Patch; next: NodeId | null } {
  const gone = new Set(places.map(({ node }) => node.id));
  const { parent, index } = places.at(-1)!;
  const stays = ({ id }: Node) => !gone.has(id);
  const next = parent.children.slice(index).find(stays) ?? parent.children.slice(0, index).reverse().find(stays) ?? parent;
  return { patch: places.flatMap((at): Patch => (isCell(at) ? emptyOps(at) : [{ op: 'remove', id: at.node.id }])), next: next.kind === 'page' ? null : next.id };
}

/** Copies right after the last of them. An address on the page is there once. */
export function copyOps(places: Place[], twin: (node: Node) => Node): { patch: Patch; made: NodeId[] } {
  const { parent, index } = places.at(-1)!;
  const made = places.map(({ node }) => twin(node));
  return { patch: made.map((node, i): Op => ({ op: 'insert', parent: parent.id, index: index + 1 + i, node })), made: made.map(({ id }) => id) };
}

/** One step up or down for all of them, when they stand in one box and none is at its end. */
export function shiftOps(places: Place[], dir: 'up' | 'down'): Patch {
  const by = dir === 'up' ? -1 : 1;
  const [first] = places;
  const all = dir === 'up' ? places : [...places].reverse();
  if (!first || isCell(first) || all.some(({ parent, index }) => parent !== first.parent || !parent.children[index + by])) return [];
  return all.map(({ node, parent, index }): Op => ({ op: 'move', id: node.id, parent: parent.id, index: index + by }));
}

/** What makes a row of a box, which the box around some of its blocks needs too. */
const ROW = /^(?:tablet:|mobile:)?(display|flex-direction|flex-wrap|gap|row-gap|column-gap|align-items|justify-content)$/;

export const mayWrap = (places: Place[]) => places.length > 0 && !(places.length > 1 && isCell(places[0]!)) && !isRow(places[0]!) && places.every(({ node, parent }) => parent === places[0]!.parent && node.kind !== 'section');

/** A container in the place of the first, with all of them in it. */
export function wrapOps(places: Place[], id = newNodeId()): Patch {
  const { parent, index } = places[0]!;
  const row = places.length > 1 && /flex/.test(parent.style?.display ?? '');
  const style = row ? Object.fromEntries(Object.entries(parent.style ?? {}).filter(([key]) => ROW.test(key))) : undefined;
  const box = { id, kind: 'container', props: {}, ...(style && { style }), children: [] } as unknown as Node;
  return [{ op: 'insert', parent: parent.id, index, node: box }, ...places.map(({ node }, i): Op => ({ op: 'move', id: node.id, parent: id, index: i }))];
}

export const mayUnwrap = (at: Place) => !isRow(at) && (!isCell(at) || at.node.children.length === 1) && holds(at);
const holds = ({ node, parent }: Place) => node.kind === 'container' && node.children.length > 0 && parent.kind !== 'page';

/** What is in a container takes its place. */
export const unwrapOps = ({ node, parent, index }: Place): Patch => [
  ...node.children.map((child, i): Op => ({ op: 'move', id: child.id, parent: parent.id, index: index + i })),
  { op: 'remove', id: node.id },
];

/** The kinds that a block with words can become. */
export type Turned = 'heading1' | 'heading2' | 'heading3' | 'text' | 'button' | 'link';
const TURNS = ['heading', 'text', 'button', 'link'];
export const mayTurn = ({ kind, binding }: Node) => TURNS.includes(kind) && !binding;
export const turnedNow = (node: Node): string => (node.kind === 'heading' ? 'heading' + node.props.level : node.kind);

/** The words of formatted text, on one line. */
export function wordsIn(html: string): string {
  const holder = document.createElement('template');
  holder.innerHTML = html.replace(/<(br|\/p|\/li|\/h\d|\/blockquote)\b[^>]*>/g, ' ');
  return (holder.content.textContent ?? '').replace(/\s+/g, ' ').trim();
}

/** Something else with the same words. It keeps its place, its id and, where it can, its look. */
export function turnOps({ node, parent, index }: Place, to: Turned): Patch {
  const level = Number(to.slice(7)) || undefined;
  if (node.kind === 'heading' && level) return [{ op: 'set', id: node.id, prop: 'level', value: level as 2 }];
  const kind = level ? 'heading' : to;
  const was = node.props as Record<string, unknown>;
  const block = blockOf(kind)!;
  const said = String(was[blockOf(node.kind)?.text ?? 'text'] ?? '');
  // Letters that are bold or a link stay so where they can. A paragraph with a list in it cannot be a title.
  const rich = was.rich === true && kind === 'text';
  const props: Record<string, unknown> = {
    [block.text!]: was.rich === true && !rich ? wordsIn(said) : said,
    ...(rich && { rich }),
    ...(level && { level }),
    ...('href' in block.props && typeof was.href === 'string' && { href: was.href }),
    ...(blockOf(node.kind)?.looks === block.looks && typeof was.look === 'string' && { look: was.look }),
    ...(was.classes !== undefined && { classes: was.classes }),
    ...(was.shared !== undefined && { shared: was.shared }),
    ...(was.optional === true && 'optional' in block.props && { optional: true }),
  };
  // A text is not pressed as a button is.
  const style = node.style && Object.fromEntries(Object.entries(node.style).filter(([key]) => mayHave(kind, key)));
  const next = { id: node.id, kind, props, ...(style && { style }), children: [] } as unknown as Node;
  return [{ op: 'remove', id: node.id }, { op: 'insert', parent: parent.id, index, node: next }];
}

/** The look of a block, for another one. */
export interface Worn {
  kind: string;
  look?: string;
  /** Block styles of the site, which every kind of block can have. */
  classes?: string;
  style: Record<string, string>;
}
export function wornBy(node: Node): Worn {
  const { look, classes } = node.props as { look?: string; classes?: string };
  return { kind: node.kind, ...(look && { look }), ...(classes && { classes }), style: { ...node.style } as Record<string, string> };
}

/** What was copied, read back. Another tab or an older version may have written it. */
export function readWorn(text: string | null): Worn | null {
  try {
    const { kind, look, classes, style } = JSON.parse(text ?? '') as Worn;
    if (typeof kind !== 'string' || !style || typeof style !== 'object') return null;
    const kept = Object.fromEntries(Object.entries(style).filter(([key, value]) => cssOk(key, value)));
    return { kind, ...(typeof look === 'string' && { look }), ...(typeof classes === 'string' && { classes }), style: kept };
  } catch {
    return null;
  }
}

/** Belongs to what holds other blocks, and does nothing good to words. */
const INSIDE = /^(?:[a-z-]+:)*(display|flex-direction|flex-wrap|align-(items|content)|justify-(items|content)|(row-|column-)?gap|grid-(template|auto)-(columns|rows|flow))$/;
/** Where it stands beside its neighbours is not how it looks. */
const PLACE = /^(?:[a-z-]+:)*(order|grid-(column|row)|position|top|right|bottom|left|z-index)$/;

/** Give a block the look of another: what it had of its own goes. */
export function wearAll(node: Node, worn: Worn): Patch {
  const { id } = node;
  const [from, to] = [blockOf(worn.kind), blockOf(node.kind)];
  if (!to) return [];
  const style = Object.entries(worn.style).filter(([key]) => !PLACE.test(key) && mayHave(node.kind, key) && (to.box || !INSIDE.test(key)));
  const wanted = new Map(style);
  const own = Object.entries(node.style ?? {}) as [StyleKey, string][];
  const out: Patch = own.filter(([key]) => !wanted.has(key) && !PLACE.test(key)).map(([prop]): Op => ({ op: 'unset_style', id, prop }));
  for (const [prop, value] of style) if ((node.style as Record<string, string> | undefined)?.[prop] !== value) out.push({ op: 'set_style', id, prop: prop as StyleKey, value });
  if (to.looks && from?.looks === to.looks) {
    const { look } = node.props as { look?: string };
    if (worn.look && worn.look !== look) out.push({ op: 'set', id, prop: 'look', value: worn.look } as Op);
    else if (!worn.look && look) out.push({ op: 'unset', id, prop: 'look' });
  }
  const { classes } = node.props as { classes?: string };
  if (worn.classes && worn.classes !== classes && node.kind !== 'part') out.push({ op: 'set', id, prop: 'classes', value: worn.classes } as Op);
  else if (!worn.classes && classes) out.push({ op: 'unset', id, prop: 'classes' });
  return out;
}

/** Nothing of its own any more: it looks as the site says. */
export const bareOps = (node: Node): Patch => wearAll(node, { kind: node.kind, style: {} });

/** All blocks beside this one, and the ones after the last chosen in one direction. */
export function reachOut(root: Node, ids: NodeId[], dir: 'up' | 'down'): NodeId[] {
  const places = chosen(root, ids);
  const first = placeOf(root, ids[0]!);
  if (!first) return ids;
  const beside = places.filter(({ parent }) => parent === first.parent);
  const [low, high] = [Math.min(...beside.map(({ index }) => index)), Math.max(...beside.map(({ index }) => index))];
  const all = first.parent.children;
  // Back over what was taken before: the end that is not the first one gives way.
  const [from, to] = dir === 'down' ? (low < first.index ? [low + 1, high] : [low, Math.min(high + 1, all.length - 1)]) : high > first.index ? [low, high - 1] : [Math.max(low - 1, 0), high];
  return [first.node.id, ...all.slice(from, to + 1).map(({ id }) => id).filter((id) => id !== first.node.id)];
}
