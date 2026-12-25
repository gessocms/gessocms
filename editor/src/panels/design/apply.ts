import { cssOk } from '../../canvas/css';
import type { LookStyle } from '../../look/names';
import type { Node, NodeId, Op, StyleKey } from '../../state';
import { shownNode } from '../../state/store';
import type { Write } from './breakpoints';
import { host } from './host';
import { mayHave } from './moments';

/** The ops for some style writes. An empty value removes the declaration. */
export function styleOps(node: Node, writes: readonly Write[], valid: (value: string, prop: StyleKey) => boolean): Op[] {
  const { id, style = {}, props } = node;
  const ops: Op[] = [];
  for (const { prop, value } of writes) {
    const next = value.trim();
    const prev = Object.hasOwn(style, prop) ? style[prop] : undefined;
    if (next) {
      if (valid(next, prop) && prev !== next) ops.push({ op: 'set_style', id, prop, value: next });
      continue;
    }
    if (prev !== undefined) ops.push({ op: 'unset_style', id, prop });
    // Older pages keep padding and gap as numbers beside the style.
    if ((prop === 'padding' || prop === 'gap') && prop in props) ops.push({ op: 'unset', id, prop });
  }
  return ops;
}

/** The block styles that a block wears, by their ids. */
export const classesOf = ({ props }: Pick<Node, 'props'>): string[] => ('classes' in props && props.classes ? props.classes.split(' ') : []);

/** The ops to give a block a text or button style, or one more block style. Its own values that would hide the style go. */
export function wearOps(node: Node, look: LookStyle | undefined, classes = false): Op[] {
  const { id, style = {} } = node;
  if (!look) return 'look' in node.props && node.props.look ? [{ op: 'unset', id, prop: 'look' }] : [];
  const hidden = (key: string) => key in look.style || /^(padding|margin)-/.test(key) && key.slice(0, key.indexOf('-')) in look.style;
  return [
    { op: 'set', id, ...(classes ? { prop: 'classes', value: [...new Set([...classesOf(node), look.id])].join(' ') } : { prop: 'look', value: look.id }) } as Op,
    ...(Object.keys(style) as StyleKey[]).filter(hidden).map((prop): Op => ({ op: 'unset_style', id, prop })),
  ];
}

/** The ops to take one block style off. */
export function takeOffOps(node: Node, gone: string): Op[] {
  const left = classesOf(node).filter((one) => one !== gone).join(' ');
  return [(left ? { op: 'set', id: node.id, prop: 'classes', value: left } : { op: 'unset', id: node.id, prop: 'classes' }) as Op];
}

/** One undoable step for a block. If it is the selected one, those that are selected with it change as well. */
export function applyToAll(id: NodeId, make: (node: Node) => Op[]): void {
  const { store } = host();
  const state = store.getState();
  const ops = [id, ...(id === state.selection ? (state.also ?? []) : [])].flatMap((each) => {
    const node = shownNode(state, each);
    return !node || (each !== id && node.kind === 'part') ? [] : make(node);
  });
  if (ops.length) store.apply(ops);
}

/** Several style writes as a single undoable patch. */
export const applyStyles = (id: NodeId, writes: readonly Write[]): void =>
  // Only links and buttons look different while they are pressed.
  applyToAll(id, (node) => styleOps(node, writes.filter(({ prop }) => node.id === id || mayHave(node.kind, prop)), (value, prop) => cssOk(prop, value)));
