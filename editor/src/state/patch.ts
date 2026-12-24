import { cssOk } from '../canvas/css';
import { findNode } from './find';
import { hasValidProps, isBinding, isNode, MAX_STRING_LEN } from './guards';
import type { Node, NodeId, Op, Patch } from './types';
import { t } from '../words';

export { findNode, MAX_STRING_LEN };

export const MAX_OPS = 256;
export const MAX_NODES = 4096;
export const MAX_DEPTH = 32;
export const MAX_CHILDREN = 512;
export const MAX_ID_LEN = 64;
export const MAX_PROP_LEN = 64;
export const MAX_VALUE_WEIGHT = 32 * 1024;

const TOKEN = /^[A-Za-z0-9_-]+$/;

export function subtreeIds(node: Node): NodeId[] {
  return [node.id, ...node.children.flatMap(subtreeIds)];
}

export function findParent(root: Node, id: NodeId): Node | undefined {
  for (const c of root.children) {
    if (c.id === id) return root;
    const f = findParent(c, id);
    if (f) return f;
  }
  return undefined;
}

function depthOf(root: Node, id: NodeId, d = 0): number | undefined {
  if (root.id === id) return d;
  for (const c of root.children) {
    const n = depthOf(c, id, d + 1);
    if (n !== undefined) return n;
  }
  return undefined;
}

function subtreeHeight(node: Node): number {
  return node.children.reduce((h, c) => Math.max(h, subtreeHeight(c) + 1), 0);
}

function validToken(s: string, max: number) {
  return s.length >= 1 && s.length <= max && TOKEN.test(s);
}

function requireProp(prop: string) {
  if (prop === '__proto__' || prop === 'constructor' || prop === 'prototype') {
    throw new Error(t('state.patch.invalid_prop_name'));
  }
  if (!validToken(prop, MAX_PROP_LEN)) throw new Error(t('state.patch.invalid_prop_name'));
}

function valueWeight(v: unknown): number {
  if (v === null || typeof v === 'boolean') return 1;
  if (typeof v === 'number') return 8;
  if (typeof v === 'string') return v.length;
  if (Array.isArray(v)) return v.reduce<number>((n, x) => n + valueWeight(x), 1);
  if (v && typeof v === 'object') {
    return Object.entries(v as Record<string, unknown>).reduce((n, [k, x]) => n + k.length + valueWeight(x), 1);
  }
  return 8;
}

function checkValue(v: unknown, depth = 0) {
  if (depth > 4 || valueWeight(v) > MAX_VALUE_WEIGHT) throw new Error(t('state.patch.value_too_large'));
  if (typeof v === 'string' && v.length > MAX_STRING_LEN) throw new Error(t('state.patch.string_too_long'));
  if (Array.isArray(v)) {
    for (const x of v) checkValue(x, depth + 1);
  } else if (v && typeof v === 'object') {
    for (const [k, x] of Object.entries(v as Record<string, unknown>)) {
      if (k.length > MAX_PROP_LEN) throw new Error(t('state.patch.invalid_prop_name'));
      checkValue(x, depth + 1);
    }
  }
}

/** Same rules as `gesso_core::changes` subtree checks. */
export function validateNode(node: Node, depth = 0, seen?: Set<string>) {
  const ids = seen ?? new Set<string>();
  if (depth > MAX_DEPTH) throw new Error(t('state.patch.tree_too_deep'));
  if (!validToken(node.id, MAX_ID_LEN)) throw new Error(t('state.patch.invalid_node_id'));
  if (!validToken(node.kind, MAX_ID_LEN)) throw new Error(t('state.patch.invalid_kind'));
  if (ids.has(node.id)) throw new Error(`node ${node.id} has duplicate ids`);
  ids.add(node.id);
  if (ids.size > MAX_NODES) throw new Error(t('state.patch.tree_too_large'));
  if (node.children.length > MAX_CHILDREN) throw new Error(t('state.patch.too_many_children'));
  if (node.content !== undefined && node.content.length > MAX_STRING_LEN) throw new Error(t('state.patch.string_too_long'));
  for (const [k, v] of Object.entries(node.props)) {
    requireProp(k);
    checkValue(v);
  }
  if (node.style) {
    for (const [k, v] of Object.entries(node.style)) {
      if (!cssOk(k, v)) throw new Error(`invalid style ${k}`);
    }
  }
  for (const c of node.children) validateNode(c, depth + 1, ids);
}

/** Copy the path from root to `id`. Stops after the match; untouched branches are shared. */
function update(root: Node, id: NodeId, fn: (n: Node) => Node): Node {
  if (root.id === id) return fn(root);
  for (let i = 0; i < root.children.length; i++) {
    const n = update(root.children[i], id, fn);
    if (n !== root.children[i]) {
      const children = root.children.slice();
      children[i] = n;
      return { ...root, children };
    }
  }
  return root;
}

function insertAt(list: Node[], index: number, node: Node): Node[] {
  if (!Number.isInteger(index) || index < 0 || index > list.length) throw new Error(`index ${index} out of range`);
  return [...list.slice(0, index), node, ...list.slice(index)];
}

function applyOp(root: Node, op: Op): Node {
  switch (op.op) {
    case 'insert': {
      if (!isNode(op.node)) throw new Error(t('state.patch.invalid_node'));
      validateNode(op.node);
      const existing = new Set(subtreeIds(root));
      const ids = subtreeIds(op.node);
      if (existing.size + ids.length > MAX_NODES) throw new Error(t('state.patch.tree_too_large'));
      if (new Set(ids).size !== ids.length || ids.some((id) => existing.has(id))) {
        throw new Error(`node ${op.node.id} has duplicate ids`);
      }
      const parentDepth = depthOf(root, op.parent);
      if (parentDepth === undefined) throw new Error(`parent ${op.parent} not found`);
      if (parentDepth + 1 + subtreeHeight(op.node) > MAX_DEPTH) throw new Error(t('state.patch.tree_too_deep'));
      return update(root, op.parent, (p) => ({ ...p, children: insertAt(p.children, op.index, op.node) }));
    }
    case 'remove': {
      if (op.id === root.id) throw new Error(t('state.patch.cannot_remove_the_root'));
      const parent = findParent(root, op.id);
      if (!parent) throw new Error(`node ${op.id} not found`);
      return update(root, parent.id, (p) => ({ ...p, children: p.children.filter((c) => c.id !== op.id) }));
    }
    case 'move': {
      if (op.id === root.id) throw new Error(t('state.patch.cannot_move_the_root'));
      const node = findNode(root, op.id);
      const from = findParent(root, op.id);
      if (!node || !from) throw new Error(`node ${op.id} not found`);
      if (!findNode(root, op.parent)) throw new Error(`parent ${op.parent} not found`);
      if (findNode(node, op.parent)) throw new Error(t('state.patch.cannot_move_a_node_into'));
      const without = update(root, from.id, (p) => ({ ...p, children: p.children.filter((c) => c.id !== op.id) }));
      const dest = findNode(without, op.parent);
      if (!dest) throw new Error(`parent ${op.parent} not found`);
      return update(without, op.parent, (p) => ({ ...p, children: insertAt(p.children, op.index, node) }));
    }
    case 'set': {
      requireProp(op.prop);
      checkValue(op.value);
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        const next = { ...n, props: { ...n.props, [op.prop]: op.value } };
        if (!hasValidProps(next)) throw new Error(`invalid ${op.prop} for ${n.kind}`);
        return next;
      });
    }
    case 'unset': {
      requireProp(op.prop);
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        const props = { ...n.props };
        delete (props as Record<string, unknown>)[op.prop];
        const next = { ...n, props };
        if (!hasValidProps(next)) throw new Error(`invalid ${op.prop} for ${n.kind}`);
        return next;
      });
    }
    case 'set_style': {
      if (!cssOk(op.prop, op.value)) throw new Error(`invalid style ${op.prop}`);
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        const style = { ...n.style, [op.prop]: op.value };
        const next = { ...n, style };
        if (!hasValidProps(next)) throw new Error(`invalid style ${op.prop} for ${n.kind}`);
        return next;
      });
    }
    case 'unset_style': {
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        const style = { ...n.style };
        Reflect.deleteProperty(style, op.prop);
        const next = { ...n, style };
        if (!hasValidProps(next)) throw new Error(`invalid style ${op.prop} for ${n.kind}`);
        return next;
      });
    }
    case 'set_content': {
      if (op.content !== null && typeof op.content !== 'string') throw new Error(t('state.patch.invalid_content'));
      if (op.content !== null && op.content.length > MAX_STRING_LEN) throw new Error(t('state.patch.string_too_long'));
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => {
        if (op.content !== null) return { ...n, content: op.content };
        const next = { ...n };
        delete next.content;
        return next;
      });
    }
    case 'set_binding': {
      if (op.binding !== null && !isBinding(op.binding)) throw new Error(t('state.patch.invalid_binding'));
      if (!findNode(root, op.id)) throw new Error(`node ${op.id} not found`);
      return update(root, op.id, (n) => ({ ...n, binding: op.binding ?? undefined }));
    }
  }
}

/** Pure: returns a new tree, never mutates. Throws (leaving the input untouched) if any op is invalid. */
export function applyPatch(root: Node, patch: Patch): Node {
  if (patch.length > MAX_OPS) throw new Error(t('state.patch.too_many_ops'));
  return patch.reduce(applyOp, root);
}
