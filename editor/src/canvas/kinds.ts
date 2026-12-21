import type { Node } from '../state/types';

type CanvasKind = Exclude<Node['kind'], 'page'>;

/** Canvas kinds, derived from the store `Node` union so there is one list. */
const CANVAS = {
  section: 'section',
  container: 'container',
  heading: 'heading',
  text: 'text',
  image: 'image',
  button: 'button',
  link: 'link',
  embed: 'embed',
  'collection-list': 'collection-list',
} as const satisfies { [K in CanvasKind]: K };

export const NODE_KINDS: readonly CanvasKind[] = Object.values(CANVAS);

export type NodeKind = Node['kind'];

const CONTAINER = {
  page: true,
  section: true,
  container: true,
  'collection-list': true,
  heading: false,
  text: false,
  image: false,
  button: false,
  link: false,
  embed: false,
} as const satisfies Record<NodeKind, boolean>;

export function isNodeKind(kind: string): kind is NodeKind {
  return Object.hasOwn(CONTAINER, kind);
}

export function isContainerKind(kind: NodeKind): boolean {
  return CONTAINER[kind];
}

export function kindLabel(kind: string): string {
  if (kind === 'collection-list') return 'collection list';
  if (kind === 'embed') return 'embed';
  return kind;
}
