export type NodeId = string;

/** CSS properties the Design tab writes. Each is one undoable `set_style`/`unset_style`. */
export type StyleName =
  | 'display'
  | 'flex-direction'
  | 'flex-wrap'
  | 'align-items'
  | 'justify-content'
  | 'gap'
  | 'row-gap'
  | 'column-gap'
  | 'padding'
  | 'padding-top'
  | 'padding-right'
  | 'padding-bottom'
  | 'padding-left'
  | 'margin'
  | 'margin-top'
  | 'margin-right'
  | 'margin-bottom'
  | 'margin-left'
  | 'width'
  | 'height'
  | 'min-width'
  | 'min-height'
  | 'max-width'
  | 'max-height'
  | 'font-family'
  | 'font-size'
  | 'font-weight'
  | 'line-height'
  | 'letter-spacing'
  | 'text-align'
  | 'color'
  | 'background-color'
  | 'border-width'
  | 'border-style'
  | 'border-color'
  | 'border-radius'
  | 'box-shadow'
  | 'opacity';

interface NodeBase<K extends string, P> {
  id: NodeId;
  kind: K;
  props: P;
  style?: { [K in StyleName]?: string };
  content?: string;
  children: Node[];
}

type Len = number | string;

export type Node =
  | NodeBase<'page', {}>
  | NodeBase<'section', { padding?: Len; anchor?: string }>
  | NodeBase<'container', { padding?: Len; gap?: Len; anchor?: string }>
  | NodeBase<'heading', { text: string; level: 1 | 2 | 3 | 4 | 5 | 6; rich?: boolean }>
  | NodeBase<'text', { text: string; rich?: boolean }>
  | NodeBase<'image', { src?: string; alt?: string }>
  | NodeBase<'button', { label: string; href: string }>
  | NodeBase<'link', { href?: string; text?: string }>
  | NodeBase<'embed', { href?: string; text?: string }>
  | NodeBase<'collection-list', {}>;

export type Patch = Op[];

type PropsOf<K extends Node['kind']> = Extract<Node, { kind: K }>['props'];

type SetOp = {
  [K in Node['kind']]: {
    [P in keyof PropsOf<K> & string]: { op: 'set'; id: NodeId; prop: P; value: PropsOf<K>[P] };
  }[keyof PropsOf<K> & string];
}[Node['kind']];

export type Op =
  | { op: 'insert'; parent: NodeId; index: number; node: Node }
  | { op: 'remove'; id: NodeId }
  | { op: 'move'; id: NodeId; parent: NodeId; index: number }
  | SetOp
  | { op: 'unset'; id: NodeId; prop: string }
  | { op: 'set_style'; id: NodeId; prop: StyleName; value: string }
  | { op: 'unset_style'; id: NodeId; prop: StyleName }
  | { op: 'set_content'; id: NodeId; content: string | null };

export interface Page {
  id: string;
  name: string;
  slug?: string;
  root: Node;
  siteId?: string;
  /** Set when this draft has a published snapshot. */
  publishedAt?: number | null;
  /** True when the live snapshot is older than this draft. */
  hasUnpublishedEdits?: boolean;
  /** Draft revision on the server that `root` was read from. */
  revision?: number;
}
