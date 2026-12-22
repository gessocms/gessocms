import type { Node, NodeId, Op } from '../state/types';

const ALPHA = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

export type BlockKind = Exclude<Node['kind'], 'page'>;

export const BLOCK_KINDS: readonly { kind: BlockKind; label: string }[] = [
  { kind: 'heading', label: 'Heading' },
  { kind: 'text', label: 'Paragraph' },
  { kind: 'button', label: 'Button' },
  { kind: 'link', label: 'Link' },
  { kind: 'image', label: 'Image' },
  { kind: 'embed', label: 'Embed' },
  { kind: 'section', label: 'Section' },
  { kind: 'container', label: 'Container' },
  { kind: 'collection-list', label: 'Collection list' },
];

const BUTTON = {
  display: 'inline-block',
  'align-self': 'flex-start',
  padding: '12px 20px',
  'background-color': 'var(--site-accent)',
  color: 'var(--site-on-accent)',
  'border-radius': '8px',
  'text-decoration': 'none',
};
/** Browsers keep headings and paragraphs apart, and a section has its padding. These would touch. */
const TIGHT: readonly string[] = ['button', 'link', 'image', 'embed', 'container', 'collection-list'];
const COLUMN = { display: 'flex', 'flex-direction': 'column' } as const;

/** 26-character Crockford id, same alphabet as server ULIDs. */
export function newNodeId(): string {
  const bytes = new Uint8Array(26);
  crypto.getRandomValues(bytes);
  let s = '';
  for (const b of bytes) s += ALPHA[b & 31];
  return s;
}

/** A new block carries the look it starts with, so the canvas and the published page agree on it. */
export function makeBlock(kind: BlockKind, id = newNodeId()): Node {
  switch (kind) {
    case 'heading':
      return { id, kind: 'heading', props: { text: 'Heading', level: 2 }, children: [] };
    case 'text':
      return { id, kind: 'text', props: { text: 'Paragraph' }, children: [] };
    case 'button':
      return { id, kind: 'button', props: { label: 'Button', href: '/' }, style: { ...BUTTON }, children: [] };
    case 'link':
      return { id, kind: 'link', props: { text: 'Link', href: '/' }, children: [] };
    case 'image':
      return { id, kind: 'image', props: { alt: '' }, children: [] };
    case 'embed':
      return { id, kind: 'embed', props: {}, children: [] };
    case 'section':
      return { id, kind: 'section', props: {}, style: { padding: '64px 24px', 'mobile:padding': '40px 20px' }, children: [] };
    case 'container':
      return { id, kind: 'container', props: {}, style: { ...COLUMN, gap: '16px' }, children: [] };
    case 'collection-list':
      return { id, kind: 'collection-list', props: {}, style: { ...COLUMN, gap: '32px' }, children: [] };
  }
}

export function isBlockKind(v: string): v is BlockKind {
  return BLOCK_KINDS.some((k) => k.kind === v);
}

const MAX_TEXT_BYTES = 32 * 1024;

/** Truncate to the server string cap without splitting a UTF-8 character. */
export function clipUtf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MAX_TEXT_BYTES) return text;
  let n = MAX_TEXT_BYTES;
  while (n > 0 && (bytes[n] & 0xc0) === 0x80) n -= 1;
  return new TextDecoder().decode(bytes.subarray(0, n));
}

type Insert = Extract<Op, { op: 'insert' }>;

/**
 * Insert as the next sibling, or inside a selected container. Page / no selection uses the last section.
 * With `after` a selected container keeps its content, and the block goes after it.
 */
export function insertOp(root: Node, selection: NodeId | null, node: Node, after = false): Insert | null {
  const op = placeOp(root, selection, node, after);
  const parent = op && findIn(root, op.parent);
  return parent ? { ...op, node: spaced(parent, op.index, op.node) } : op;
}

/** Leave room between a new block and its neighbours where their parent leaves none. */
function spaced(parent: Node, index: number, node: Node): Node {
  const around = parent.style ?? {};
  const own = Object.keys(node.style ?? {}).some((key) => key.includes('margin'));
  if (own || !TIGHT.includes(node.kind) || 'gap' in around || 'gap' in parent.props) return node;
  const before = index > 0;
  const after = index < parent.children.length;
  if (!before && !after) return node;
  const inline = node.kind === 'button' || node.kind === 'link';
  const row = around.display === 'flex' && !String(around['flex-direction'] ?? 'row').startsWith('column');
  const margin = row
    ? `0 ${after ? '16px' : '0'} 0 ${before ? '16px' : '0'}`
    : `${before ? '16px' : '0'} ${inline ? '12px' : '0'} ${after ? '16px' : '0'} 0`;
  // An inline link takes no space above or below.
  const box = node.kind === 'link' && !row ? { display: 'inline-block' } : {};
  return { ...node, style: { ...node.style, ...box, margin } };
}

function placeOp(root: Node, selection: NodeId | null, node: Node, after: boolean): Insert | null {
  if (!selection || selection === root.id) {
    return insertAtPage(root, node);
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
    return insertAtPage(root, node);
  }
  if (!after && (selected.kind === 'section' || selected.kind === 'container' || selected.kind === 'collection-list')) {
    return { op: 'insert', parent: selection, index: selected.children.length, node };
  }
  const parent = parentOf(root, selection);
  if (!parent) return null;
  const i = parent.children.findIndex((c) => c.id === selection);
  return { op: 'insert', parent: parent.id, index: i + 1, node };
}

export function removeOp(root: Node, id: NodeId): Op | null {
  if (id === root.id) return null;
  if (!findIn(root, id)) return null;
  return { op: 'remove', id };
}

function insertAtPage(root: Node, node: Node): Insert {
  if (node.kind !== 'section') {
    for (let i = root.children.length - 1; i >= 0; i--) {
      const c = root.children[i];
      if (c.kind === 'section' || c.kind === 'container') {
        return { op: 'insert', parent: c.id, index: c.children.length, node };
      }
    }
    const wrap = makeBlock('section');
    wrap.children = [node];
    return { op: 'insert', parent: root.id, index: root.children.length, node: wrap };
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

function parentOf(root: Node, id: NodeId): Node | undefined {
  for (const c of root.children) {
    if (c.id === id) return root;
    const p = parentOf(c, id);
    if (p) return p;
  }
  return undefined;
}
