import { start as STARTS } from 'virtual:blocks/start';
import type { Start } from '../blocks/menu';
import { blockOf, type BlockKind } from '../blocks/registry';
import type { Node, NodeId, Op } from '../state/types';
import { newNodeId } from './basics';
import { repeats } from './called';

export { clipUtf8, newNodeId } from './basics';

const ROOM = 'var(--site-space-m)';

/** A new block carries the look it starts with, so the canvas and the published page agree on it. */
export function makeBlock(kind: BlockKind, id = newNodeId(), { props, style, children = [] }: Start = STARTS[kind] ?? {}): Node {
  return {
    id,
    kind,
    props: { ...props },
    ...(style && { style: { ...style } }),
    children: children.map((child) => makeBlock(child.kind, newNodeId(), child)),
  } as unknown as Node;
}

type Insert = Extract<Op, { op: 'insert' }>;

/**
 * Insert as the next sibling, or inside a selected container. Page / no selection uses the last section.
 * With `after` a selected container keeps its content, and the block goes after it, unless that is a
 * whole section of the page. A page without a
 * section gets one around the block, unless it is `bare`: a new section changes the design.
 */
export function insertOp(root: Node, selection: NodeId | null, node: Node, after = false, bare = false): Insert | null {
  const near = placeOp(root, selection, node, after, bare);
  // Between the cells of a table nothing new fits, so it comes after the table.
  const table = near && pathTo(root, near.parent).slice(-2).find(({ kind }) => kind === 'table');
  const op = table ? placeOp(root, table.id, node, true, bare) : near;
  const parent = op && findIn(root, op.parent);
  return parent ? { ...op, node: spaced(parent, op.index, op.node) } : op;
}

/** Leave the room of the theme between a new block and its neighbours where their parent leaves none. */
function spaced(parent: Node, index: number, node: Node): Node {
  const around = parent.style ?? {};
  const own = Object.keys(node.style ?? {}).some((key) => key.includes('margin'));
  const words = node.kind === 'heading' || node.kind === 'text';
  if (own || node.kind === 'section' || node.kind === 'part') return node;
  const styled = (style: object) => ({ ...node, style: { ...node.style, ...style } }) as Node;
  // Words come with a margin of the browser, which a box with room of its own does not need.
  if ('gap' in around || 'gap' in parent.props) return words ? styled({ margin: '0' }) : node;
  const [before, after] = [index > 0, index < parent.children.length].map((is) => (is ? ROOM : '0'));
  if (!words && before === after && before === '0') return node;
  const inline = node.kind === 'button' || node.kind === 'link';
  const row = around.display === 'flex' && !String(around['flex-direction'] ?? 'row').startsWith('column');
  const margin = row ? `0 ${after} 0 ${before}` : `${before} ${inline ? '12px' : '0'} ${after} 0`;
  // An inline link takes no space above or below.
  return styled({ ...(node.kind === 'link' && !row && { display: 'inline-block' }), margin: /[^0 ]/.test(margin) ? margin : '0' });
}

function placeOp(root: Node, selection: NodeId | null, node: Node, after: boolean, bare: boolean): Insert | null {
  if (!selection || selection === root.id) {
    return insertAtPage(root, node, bare);
  }
  const selected = findIn(root, selection);
  if (!selected) return null;
  if (node.kind === 'collection-list') {
    // A list inside a list does not publish, so a new one goes after the list around the selection.
    const outer = pathTo(root, selection).find((n) => n.kind === 'collection-list');
    const parent = outer && parentOf(root, outer.id);
    if (parent) return { op: 'insert', parent: parent.id, index: parent.children.indexOf(outer) + 1, node };
  }
  if (selected.kind === 'page') {
    return insertAtPage(root, node, bare);
  }
  if (node.kind === 'section' && root.kind === 'page') {
    // A section is a part of the page, and not of the section somebody is in.
    const index = root.children.findIndex((child) => child.id === selection || !!parentOf(child, selection)) + 1;
    return { op: 'insert', parent: root.id, index, node };
  }
  if (!after && blockOf(selected.kind)?.box) {
    return { op: 'insert', parent: selection, index: selected.children.length, node };
  }
  const parent = parentOf(root, selection);
  if (!parent) return null;
  if (parent === root && (selected.kind === 'section' || selected.kind === 'container')) {
    // Between two sections it would stand at the edge of the window.
    const box = columnOf(selected);
    return { op: 'insert', parent: box.id, index: box.children.length, node };
  }
  const around = parentOf(root, parent.id);
  // Among prices belongs a price. Anything else comes after all of them.
  if (after && repeats(parent) && selected.kind !== node.kind && around) return placeOp(root, parent.id, node, after, bare);
  const i = parent.children.findIndex((c) => c.id === selection);
  return { op: 'insert', parent: parent.id, index: i + 1, node };
}

const isBox = ({ kind }: Node) => kind === 'section' || kind === 'container' || kind === 'columns';

/** Whether what is in a box stands beside each other. */
function isRow({ kind, style = {} }: Node): boolean {
  const { display, 'flex-direction': way = 'row', 'grid-template-columns': columns = '' } = style as Record<string, string>;
  return kind === 'columns' || (/flex/.test(display) && !way.startsWith('column')) || (/grid/.test(display) && /\S\s+\S|repeat/.test(columns));
}

/**
 * Where more goes in a section: under its first words, in the column they are in. The entries of a list
 * are no place for it, and in a row it would be one more column.
 */
function columnOf(section: Node): Node {
  const column = (box: Node): Node | undefined => {
    if (!isRow(box) && box.children.some(({ kind }) => kind === 'heading' || kind === 'text')) return box;
    for (const child of box.children) {
      const found = isBox(child) && !repeats(child) && column(child);
      if (found) return found;
    }
  };
  let box = column(section);
  if (box) return box;
  box = section;
  while (box.children.length === 1 && isBox(box.children[0]) && !repeats(box.children[0])) box = box.children[0];
  return box;
}

/** A cell of a table does not go alone: its row would be shorter than the others. */
export function removeOp(root: Node, id: NodeId): Op | null {
  if (id === root.id || pathTo(root, id).at(-3)?.kind === 'table') return null;
  if (!findIn(root, id)) return null;
  return { op: 'remove', id };
}

function insertAtPage(root: Node, node: Node, bare: boolean): Insert {
  if (node.kind !== 'section') {
    for (let i = root.children.length - 1; i >= 0; i--) {
      const c = root.children[i];
      if (c.kind === 'section' || c.kind === 'container') {
        const box = columnOf(c);
        return { op: 'insert', parent: box.id, index: box.children.length, node };
      }
    }
    if (!bare) {
      const wrap = makeBlock('section');
      wrap.children = [node];
      node = wrap;
    }
  }
  return { op: 'insert', parent: root.id, index: root.children.length, node };
}

function findIn(root: Node, id: NodeId): Node | undefined {
  if (root.id === id) return root;
  for (const c of root.children) {
    const f = findIn(c, id);
    if (f) return f;
  }
  return undefined;
}

function pathTo(root: Node, id: NodeId): Node[] {
  if (root.id === id) return [root];
  for (const c of root.children) {
    const rest = pathTo(c, id);
    if (rest.length) return [root, ...rest];
  }
  return [];
}

export function parentOf(root: Node, id: NodeId): Node | undefined {
  for (const c of root.children) {
    if (c.id === id) return root;
    const p = parentOf(c, id);
    if (p) return p;
  }
  return undefined;
}
