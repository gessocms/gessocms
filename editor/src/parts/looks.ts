import type { InLook, Node, NodeId, Op, Patch, Shared, StyleKey, Variant } from '../state/types';
import type { Lens } from '../state/store';
import { findNode } from '../state/find';

/** What a look can change beside the styles of a block. */
const WORN = ['look', 'classes', 'variant'] as const;
type Worn = (typeof WORN)[number];
const isWorn = (prop: string): prop is Worn => (WORN as readonly string[]).includes(prop);
type Props = Record<string, unknown> & { shared?: Shared };

export const lookOf = (node: Node, id: string): InLook => (node.props as Props).shared?.looks?.[id] ?? {};

/** `shared` with `next` for the look `id`, and without what says nothing. */
export function withLook(shared: Shared = {}, id: string, next: InLook): Shared | undefined {
  const style = next.style && Object.keys(next.style).length ? next.style : undefined;
  const look: InLook = { ...next, style };
  if (!style) delete look.style;
  const { [id]: _, ...others } = shared.looks ?? {};
  const looks = Object.keys(look).length ? { ...others, [id]: look } : others;
  const { looks: __, ...rest } = shared;
  const all: Shared = Object.keys(looks).length ? { ...rest, looks } : rest;
  return Object.keys(all).length ? all : undefined;
}

/** The op that gives the block what `shared` says. */
export const sharedOp = (id: NodeId, shared: Shared | undefined): Op =>
  shared ? ({ op: 'set', id, prop: 'shared', value: shared } as Op) : { op: 'unset', id, prop: 'shared' };

/** A block as it is in the look, as `wear` in gesso-core's parts.rs. */
function wear(node: Node, look: InLook): Node {
  const without = <T extends object>(from: T, changes: object): T => Object.fromEntries(Object.entries({ ...from, ...changes }).filter(([, value]) => value !== null)) as T;
  const { style, hidden: _, ...worn } = look;
  return { ...node, ...(style && { style: without(node.style ?? {}, style) }), props: without(node.props, worn) } as Node;
}

/** Whether an edit of this block in a look belongs to the look. The page around the part has none. */
const own = (node: Node | undefined): node is Node => !!node && node.kind !== 'page';

/** Shows a part in one of its looks, and writes the design that is changed there into that look only. */
export function lensOf(id: string): Lens {
  const known = new WeakMap<Node, Node | null>();
  const show = (node: Node): Node | null => {
    const before = known.get(node);
    if (before !== undefined) return before;
    const look = lookOf(node, id);
    const children = node.children.map(show);
    const same = children.every((child, i) => child === node.children[i]);
    const worn = Object.keys(look).length ? wear(node, look) : node;
    const next = look.hidden ? null : same ? worn : ({ ...worn, children: children.filter((child) => child !== null) } as Node);
    known.set(node, next);
    return next;
  };
  return {
    id,
    show: (root) => show(root) ?? root,
    into(root, patch) {
      const out: Patch = [];
      /** What the blocks of this patch say by now, and where in `out` that stands. */
      const now = new Map<NodeId, { node: Node; look: InLook; at: number }>();
      /** Clearing something that was changed in this look brings back what the usual look has. */
      const clears = !patch.some((op) => op.op === 'set_style' || (op.op === 'set' && isWorn(op.prop)));
      for (const op of patch) {
        const style = op.op === 'set_style' || op.op === 'unset_style';
        if (!style && !((op.op === 'set' || op.op === 'unset') && isWorn(op.prop))) {
          out.push(op);
          continue;
        }
        const node = now.get(op.id)?.node ?? findNode(root, op.id);
        if (!own(node)) {
          out.push(op);
          continue;
        }
        const { look, at } = now.get(op.id) ?? { look: lookOf(node, id), at: out.length };
        const from: Record<string, unknown> = (style ? look.style : (look as Record<string, unknown>)) ?? {};
        const usual = ((style ? node.style : node.props) as Record<string, unknown> | undefined)?.[op.prop];
        const { [op.prop]: mine, ...rest } = from;
        const value = 'value' in op ? op.value : usual === undefined || (clears && mine !== undefined) ? usual : null;
        const next = value === usual ? rest : { ...rest, [op.prop]: value };
        const changed: InLook = style ? { ...look, style: next as { [K in StyleKey]?: string | null } } : (next as InLook);
        out[at] = sharedOp(op.id, withLook((node.props as Props).shared, id, changed));
        now.set(op.id, { node, look: changed, at });
      }
      // Nothing to take away where nothing was said.
      return out.filter((op) => op.op !== 'unset' || op.prop !== 'shared' || !now.has(op.id) || (now.get(op.id)!.node.props as Props).shared);
    },
  };
}

export const variantsOf = (root: Node | undefined): Variant[] => (root?.kind === 'page' && root.props.variants) || [];

/** Give a part these looks. What blocks say about a look that is gone goes with it. */
export function variantsPatch(root: Node, variants: Variant[]): Patch {
  const kept = new Set(variants.map(({ id }) => id));
  const gone = variantsOf(root).filter(({ id }) => !kept.has(id)).map(({ id }) => id);
  const out: Patch = [variants.length ? ({ op: 'set', id: root.id, prop: 'variants', value: variants } as Op) : { op: 'unset', id: root.id, prop: 'variants' }];
  const walk = (node: Node) => {
    let shared = (node.props as Props).shared;
    if (gone.some((id) => shared?.looks?.[id])) {
      for (const id of gone) shared = withLook(shared, id, {});
      out.push(sharedOp(node.id, shared));
    }
    node.children.forEach(walk);
  };
  if (gone.length) walk(root);
  return out;
}
