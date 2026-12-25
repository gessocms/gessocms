import { cssOk } from '../../canvas/css';
import type { LookStyle } from '../../look/names';
import type { Node, NodeId, Op, StyleKey } from '../../state';
import type { Write } from './breakpoints';
import { host } from './host';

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

/** Several style writes as a single undoable patch. */
export function applyStyles(id: NodeId, writes: readonly Write[]): void {
  const { store, findNode } = host();
  const root = store.getState().page?.root;
  const node = root && findNode(root, id);
  const ops = node ? styleOps(node, writes, (value, prop) => cssOk(prop, value)) : [];
  if (ops.length) store.apply(ops);
}
