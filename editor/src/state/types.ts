export type NodeId = string;

export interface Node {
  id: NodeId;
  kind: string;
  props: Record<string, unknown>;
  children: Node[];
}

export type Patch = Op[];

export type Op =
  | { op: 'insert'; parent: NodeId; index: number; node: Node }
  | { op: 'remove'; id: NodeId }
  | { op: 'move'; id: NodeId; parent: NodeId; index: number }
  | { op: 'set'; id: NodeId; prop: string; value: unknown };

export interface Page {
  id: string;
  name: string;
  root: Node;
}
