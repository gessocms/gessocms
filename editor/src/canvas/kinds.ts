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
  'collection-list': 'collection-list',
} as const satisfies { [K in CanvasKind]: K };

export const NODE_KINDS: readonly CanvasKind[] = Object.values(CANVAS);

export type NodeKind = Node['kind'];

export function isContainerKind(kind: string): boolean {
  return kind === 'page' || kind === 'section' || kind === 'container' || kind === 'collection-list';
}

export function kindLabel(kind: string): string {
  return kind === 'collection-list' ? 'collection list' : kind;
}
