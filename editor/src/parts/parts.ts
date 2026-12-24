import { request } from '../api/request';
import { blockOf } from '../blocks/registry';
import type { Node, OwnWords, Standing } from '../state/types';

/** A section that is stored once and stands on several pages. */
export interface SharedPart {
  id: string;
  name: string;
  revision: number;
  updatedAt: number;
  /** Null until it is published: visitors see nothing in its place. */
  publishedAt: number | null;
  standing: Standing;
  /** Its draft, for the parts that were asked for. */
  blocks?: Node[];
}

const path = (site: string) => `/sites/${encodeURIComponent(site)}/parts`;

/** The parts of a site, and the blocks of those in `ids`. */
export async function loadParts(site: string, ids: string[], signal?: AbortSignal): Promise<SharedPart[]> {
  const asked = ids.length ? '?blocks=' + ids.map(encodeURIComponent).join() : '';
  return (await request<{ parts: SharedPart[] }>(path(site) + asked, { signal })).parts;
}

/** Store a section as a part. Without one it starts empty. Returns the id. */
export async function createPart(site: string, name: string, node?: Node): Promise<string> {
  const made = await request<{ id: string }>(path(site), { method: 'POST', body: { name, node } });
  return made.id;
}

export interface PartUse {
  kind: string;
  id: string;
  title: string;
  /** For a sentence, such as `the page "About"`. */
  name: string;
  draft: boolean;
  live: boolean;
  trashed: boolean;
}

export async function loadUses(site: string, id: string, signal?: AbortSignal): Promise<PartUse[]> {
  return (await request<{ places: PartUse[] }>(`${path(site)}/${encodeURIComponent(id)}/uses`, { signal })).places;
}

/** Ids of the parts on a page, each once. */
export function partIds(root: Node): string[] {
  const ids = new Set<string>();
  const walk = (node: Node) => {
    if (node.kind === 'part') ids.add(node.props.part);
    node.children.forEach(walk);
  };
  walk(root);
  return [...ids];
}

/** A block of a part with what the page says itself, as `say` in gesso-core's parts.rs. */
function said(node: Node, own: OwnWords, newId: (id: string) => string): Node {
  const { text, ...rest } = own[node.id] ?? {};
  const props: Record<string, unknown> = { ...node.props, ...rest };
  if (text !== undefined) {
    delete props.text;
    props[blockOf(node.kind)?.text ?? 'text'] = text;
  }
  return {
    ...node,
    id: newId(node.id),
    props,
    ...(text !== undefined && node.content !== undefined && { content: text }),
    children: node.children.map((child) => said(child, own, newId)),
  } as Node;
}

export type Parts = Readonly<Record<string, SharedPart | undefined>>;

/**
 * The page with the blocks of its parts in place, for the canvas. A part stays in the tree as a
 * node with these blocks inside, which are no blocks of the page. Returns `node` itself when it has none.
 */
export function withParts(node: Node, parts: Parts): Node {
  if (node.kind === 'part') {
    const blocks = parts[node.props.part]?.blocks ?? [];
    return { ...node, children: blocks.map((block) => said(block, node.props.own ?? {}, (id) => `${node.id}.${id}`)) };
  }
  const children = node.children.map((child) => withParts(child, parts));
  return children.some((child, i) => child !== node.children[i]) ? { ...node, children } : node;
}

/** These trees of one site as they are drawn, with the drafts of their parts. */
export async function placeParts(site: string, trees: Node[], signal?: AbortSignal): Promise<Node[]> {
  const ids = [...new Set(trees.flatMap(partIds))];
  if (!ids.length) return trees;
  const parts = Object.fromEntries((await loadParts(site, ids, signal)).map((part) => [part.id, part]));
  return trees.map((tree) => withParts(tree, parts));
}

/** The blocks of a part as blocks of the page, with ids of their own. */
export function asSections(node: Extract<Node, { kind: 'part' }>, part: SharedPart, newId: () => string): Node[] {
  return (part.blocks ?? []).map((block) => said(block, node.props.own ?? {}, newId));
}
