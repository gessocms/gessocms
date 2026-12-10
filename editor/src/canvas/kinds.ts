/** Alpha node kinds. `page` is the document root from the store; these are on the canvas. */
export const NODE_KINDS = [
  'section',
  'container',
  'heading',
  'text',
  'image',
  'button',
  'link',
  'collection-list',
] as const;

export type NodeKind = (typeof NODE_KINDS)[number] | 'page';

const CONTAINERS: ReadonlySet<string> = new Set(['page', 'section', 'container', 'collection-list']);

export function isContainerKind(kind: string): boolean {
  return CONTAINERS.has(kind);
}

export function kindLabel(kind: string): string {
  return kind === 'collection-list' ? 'collection list' : kind;
}
