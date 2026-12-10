import type { NodeId, Op, StyleName } from '../../state';
import { host } from './host';

function current(id: NodeId, prop: string): unknown {
  const { store, findNode } = host();
  const page = store.getState().page;
  if (!page) return undefined;
  const node = findNode(page.root, id);
  if (!node) return undefined;
  return Object.hasOwn(node.props, prop) ? Reflect.get(node.props, prop) : undefined;
}

/** One undoable patch: set a CSS property, or unset it when `value` is empty. */
export function applyStyle(id: NodeId, prop: StyleName, value: string): void {
  const { store, isCssValue } = host();
  const next = value.trim();
  const prev = current(id, prop);
  if (!next) {
    if (prev === undefined) return;
    store.apply([{ op: 'unset', id, prop }]);
    return;
  }
  if (!isCssValue(next) || prev === next) return;
  store.apply([{ op: 'set', id, prop, value: next }]);
}

/** Several style writes as a single undoable patch (linked padding/margin). */
export function applyStyles(id: NodeId, writes: readonly { prop: StyleName; value: string }[]): void {
  const { store, isCssValue } = host();
  const ops: Op[] = [];
  for (const w of writes) {
    const next = w.value.trim();
    const prev = current(id, w.prop);
    if (!next) {
      if (prev !== undefined) ops.push({ op: 'unset', id, prop: w.prop });
      continue;
    }
    if (!isCssValue(next) || prev === next) continue;
    ops.push({ op: 'set', id, prop: w.prop, value: next });
  }
  if (ops.length) store.apply(ops);
}
