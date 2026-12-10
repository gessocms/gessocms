export type NodeId = string;

interface NodeBase<K extends string, P> {
  id: NodeId;
  kind: K;
  props: P;
  content?: string;
  children: Node[];
}

export type Node =
  | NodeBase<'page', {}>
  | NodeBase<'section', { padding: number }>
  | NodeBase<'container', { padding?: number; gap?: number }>
  | NodeBase<'heading', { text: string; level: 1 | 2 | 3 }>
  | NodeBase<'text', { text: string }>
  | NodeBase<'image', { src?: string; alt?: string }>
  | NodeBase<'button', { label: string; href: string }>
  | NodeBase<'link', { href?: string; text?: string }>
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
  | { op: 'set_content'; id: NodeId; content: string | null };

export interface Page {
  id: string;
  name: string;
  root: Node;
}
