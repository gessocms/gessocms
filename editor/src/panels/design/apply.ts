import type { Node, NodeId, Op } from '../../state';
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

/** Several style writes as a single undoable patch. */
export function applyStyles(id: NodeId, writes: readonly Write[]): void {
  const { store, findNode, isCssValue } = host();
  const root = store.getState().page?.root;
  const node = root && findNode(root, id);
  const ops = node ? styleOps(node, writes, isCssValue) : [];
  if (ops.length) store.apply(ops);
}
