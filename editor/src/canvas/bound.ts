import { csrfFromCookie } from '../api/csrf';
import type { Binding, Node, Page } from '../state/types';

/** What one node shows from an item, as the published page will. */
export interface Shown {
  text?: string;
  rich?: boolean;
  lines?: boolean;
  href?: string;
  image?: { src: string; alt: string; width?: number; height?: number };
  datetime?: string;
  /** Nothing to show, so the published page leaves the node out. */
  hidden: boolean;
}
/** One map for each entry of a list, with the nodes inside it. */
export interface Rows {
  rows: Values[];
  total: number;
}
export type Values = { [node: string]: Shown | Rows | undefined };
export interface Sample {
  id: string;
  title: string;
  slug: string;
  path: string | null;
  live: boolean;
}
/** The reply of `/pages/{id}/bound`. */
export interface Bound {
  /** What an item template is shown for. Null on a page, and while there are no items. */
  item: Sample | null;
  nodes: Values;
  /** Node id → why its binding shows nothing. */
  problems: { [node: string]: string | undefined };
}
/** What an item template is tried with. */
export interface Trial {
  item?: string;
  values?: 'long' | 'short' | 'empty';
}

/** What a field, or a value every item has, is called on the canvas and in the layers. */
export function sourceName(raw: string): string {
  const named: Record<string, string> = {
    $url: 'address',
    $slug: 'last part of the address',
    $index: 'number in the list',
    $published_at: 'date published',
    $updated_at: 'date changed',
  };
  return raw
    .split('.')
    .map((part) => named[part] ?? part.replace(/^\$/, '').replace(/_/g, ' '))
    .join(' ');
}

/** The part of a node that shows first: its words, or its picture. */
export function mainSource(node: Pick<Node, 'kind' | 'binding'>): string {
  const { field, href, props } = node.binding ?? {};
  return (node.kind === 'image' ? props?.src : props?.label) ?? field ?? props?.href ?? href ?? props?.alt ?? props?.datetime ?? '';
}

/** The lists around a node, the nearest last. */
export function listsAround(root: Node, id: string): Node[] {
  const path = (node: Node): Node[] | null => {
    if (node.id === id) return [];
    for (const child of node.children) {
      const rest = path(child);
      if (rest) return node.kind === 'collection-list' ? [node, ...rest] : rest;
    }
    return null;
  };
  return path(root) ?? [];
}

const PLUGS: readonly Node['kind'][] = ['heading', 'text', 'image', 'button', 'link', 'embed'];

/** Whether a node is somewhere it can show an item: in a list, or on an item template. */
export function canPlug(page: Pick<Page, 'root' | 'kind'>, node: Node): boolean {
  if (!PLUGS.includes(node.kind)) return false;
  return !!node.binding || page.kind === 'item_template' || listsAround(page.root, node.id).some((list) => list.binding);
}

type Slim = { id: string; kind: string; props: Record<string, unknown>; binding?: Binding; children: Slim[] };

/** The bound nodes of a page and what decides their values, so that typing asks for nothing new. */
export function boundTree(root: Node): Slim | null {
  const slim = (node: Node, whole: boolean): Slim | null => {
    const { id, kind, binding } = node;
    const children = node.children.flatMap((child) => slim(child, !!binding) ?? []);
    if (!binding && !children.length && !whole) return null;
    const own = node.props as Record<string, unknown>;
    const props: Record<string, unknown> = {};
    if (binding) for (const key of ['format', 'rich', 'href', 'src', 'alt']) if (key in own) props[key] = own[key];
    return { id, kind, props, ...(binding && { binding }), children };
  };
  return slim(root, false);
}

/** Ask what the bindings of `root` show. Null when it cannot be read. */
export async function loadBound(pageId: string, root: Node, trial: Trial, signal: AbortSignal): Promise<Bound | null> {
  const tree = boundTree(root) ?? { id: root.id, kind: root.kind, props: {}, children: [] };
  try {
    const res = await fetch('/api/editor/pages/' + encodeURIComponent(pageId) + '/bound', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
      body: JSON.stringify({ tree, ...trial }),
      signal,
    });
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}
