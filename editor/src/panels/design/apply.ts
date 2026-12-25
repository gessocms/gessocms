import type { LookStyle } from '../../look/names';
import type { Node, NodeId, Op, StyleKey } from '../../state';
import { shownNode } from '../../state/store';
import type { Write } from './breakpoints';
import { host } from './host';

/** The ops for some style writes. An empty value removes the declaration. */
export function styleOps(node: Node, writes: readonly Write[], valid: (value: string) => boolean): Op[] {
  const { id, style = {}, props } = node;
  const ops: Op[] = [];
  for (const { prop, value } of writes) {
    const next = value.trim();
    const prev = Object.hasOwn(style, prop) ? style[prop] : undefined;
    if (next) {
      if (valid(next) && prev !== next) ops.push({ op: 'set_style', id, prop, value: next });
      continue;
    }
    if (prev !== undefined) ops.push({ op: 'unset_style', id, prop });
    // Older pages keep padding and gap as numbers beside the style.
    if ((prop === 'padding' || prop === 'gap') && prop in props) ops.push({ op: 'unset', id, prop });
  }
  return ops;
}

/** The ops to give a block a text or button style. Its own values that would hide the style go. */
export function wearOps(node: Node, look: LookStyle | undefined): Op[] {
  const { id, style = {} } = node;
  if (!look) return 'look' in node.props && node.props.look ? [{ op: 'unset', id, prop: 'look' }] : [];
  const hidden = (key: string) => key in look.style || /^(padding|margin)-/.test(key) && key.slice(0, key.indexOf('-')) in look.style;
  return [
    { op: 'set', id, prop: 'look', value: look.id } as Op,
    ...(Object.keys(style) as StyleKey[]).filter(hidden).map((prop): Op => ({ op: 'unset_style', id, prop })),
  ];
}

/** Several style writes as a single undoable patch. Those of the selected block go to all that are selected with it. */
export function applyStyles(id: NodeId, writes: readonly Write[]): void {
  const { store, isCssValue } = host();
  const state = store.getState();
  const kind = shownNode(state, id)?.kind;
  const ops = [id, ...(id === state.selection ? (state.also ?? []) : [])].flatMap((each) => {
    const node = shownNode(state, each);
    if (!node || (each !== id && node.kind === 'part')) return [];
    // Only links and buttons look different under the pointer.
    return styleOps(node, node.kind === kind ? writes : writes.filter(({ prop }) => !/hover:|focus:/.test(prop)), isCssValue);
  });
  if (ops.length) store.apply(ops);
}
