import { csrfFromCookie } from '../api/csrf';
import { blockOf } from '../blocks/registry';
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
  /** The item each entry shows. */
  items: string[];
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
  /** Node id → the HTML of a block that the canvas does not draw itself. */
  drawn?: { [node: string]: string | undefined };
  /** Node id → why its binding shows nothing. */
  problems: { [node: string]: string | undefined };
  /** Collections with nothing on the site yet. Their drafts stand in for it. */
  drafts?: string[];
  /** What one item of a collection is called, by its slug. */
  names?: { [collection: string]: string | undefined };
  /** The links below the list that is spread over pages, as published. */
  pager?: { node: string; html: string };
}
/** What an item template is tried with. */
export interface Trial {
  item?: string;
  values?: 'long' | 'short' | 'empty';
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

const holds = (node: Node, kind: string): boolean => node.kind === kind || node.children.some((child) => holds(child, kind));

type Slim = { id: string; kind: string; props: Record<string, unknown>; binding?: Binding; children: Slim[] };

/** The blocks of a page that the server has a say in, and what decides how they look, so that typing asks for nothing new. */
export function boundTree(root: Node): Slim | null {
  // A table of contents shows the headings, so it alone asks again when one changes.
  const listed = holds(root, 'contents');
  const slim = (node: Node, whole: boolean): Slim | null => {
    const { id, kind, binding } = node;
    const children = node.children.flatMap((child) => slim(child, !!binding) ?? []);
    // The blocks of a shared part may show something too, which the server knows.
    if (kind === 'part') return { id, kind, props: node.props, children };
    const own = node.props as Record<string, unknown>;
    if (blockOf(kind)?.drawn) return { id, kind, props: own, children: [] };
    if (listed && !binding && (kind === 'heading' || own.rich)) return { id, kind, props: own, children };
    if (!binding && !children.length && !whole) return null;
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
