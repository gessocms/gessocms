import { request } from '../api/request';
import { blockOf } from '../blocks/registry';
import type { Spread } from './uses';
import type { Node, OwnWords, Shared, Standing, Variant } from '../state/types';

/** A section that is stored once and stands on several pages. */
export interface SharedPart {
  id: string;
  name: string;
  revision: number;
  updatedAt: number;
  /** Null until it is published: visitors see nothing in its place. */
  publishedAt: number | null;
  standing: Standing;
  /** Where it is shown, when that was asked for. */
  used?: Spread;
  /** Its draft, for the parts that were asked for. */
  blocks?: Node[];
  /** The same in other looks, by the id of the look. */
  looks?: Record<string, Node[]>;
  /** The looks it has beside the usual one. */
  variants?: Variant[];
}

export const path = (site: string) => `/sites/${encodeURIComponent(site)}/parts`;

/** The parts of a site, and the blocks of those in `ids`, which are those of {@link partIds}, in the language of a page. */
export async function loadParts(site: string, ids: string[], signal?: AbortSignal, lang?: string): Promise<SharedPart[]> {
  const asked = ids.length ? '?blocks=' + ids.map(encodeURIComponent).join() + (lang ? '&lang=' + lang : '') : '';
  return (await request<{ parts: SharedPart[] }>(path(site) + asked, { signal })).parts;
}

/** Store a section as a part. Without one it starts empty. Returns the id. */
export async function createPart(site: string, name: string, node?: Node): Promise<string> {
  const made = await request<{ id: string }>(path(site), { method: 'POST', body: { name, node } });
  return made.id;
}

/** The parts on a page, each once. One in another look has its id after a colon. */
export function partIds(root: Node): string[] {
  const ids = new Set<string>();
  const walk = (node: Node) => {
    if (node.kind === 'part') ids.add(node.props.part + (node.props.variant ? ':' + node.props.variant : ''));
    node.children.forEach(walk);
  };
  walk(root);
  return [...ids];
}

/** A block of a part with what the page says itself, as `say` in gesso-core's parts.rs. None when the page leaves it out. */
function said(node: Node, own: OwnWords, newId: (id: string) => string, keep: boolean): Node[] {
  const { shared, ...plain } = node.props as { shared?: Shared } & Record<string, unknown>;
  const { text, hidden, ...rest } = own[node.id] ?? {};
  if (hidden && shared?.hideable) return [];
  const props: Record<string, unknown> = shared?.fixed ? plain : { ...plain, ...rest };
  const words = shared?.fixed ? undefined : text;
  if (words !== undefined) {
    delete props.text;
    props[blockOf(node.kind)?.text ?? 'text'] = words;
  }
  if (keep && shared) props.shared = shared;
  return [{
    ...node,
    id: newId(node.id),
    props,
    ...(words !== undefined && node.content !== undefined && { content: words }),
    children: node.children.flatMap((child) => said(child, own, newId, keep)),
  } as Node];
}

type PartNode = Extract<Node, { kind: 'part' }>;

/** The blocks of a part in the look this place wears. Until those have come, the usual ones. */
export const blocksOf = ({ props: { variant } }: PartNode, part?: SharedPart): Node[] =>
  (variant && part?.looks?.[variant]) || (part?.blocks ?? Object.values(part?.looks ?? {})[0] ?? []);

export type Parts = Readonly<Record<string, SharedPart | undefined>>;

/**
 * The page with the blocks of its parts in place, for the canvas. A part stays in the tree as a
 * node with these blocks inside, which are no blocks of the page. Returns `node` itself when it has none.
 */
export function withParts(node: Node, parts: Parts): Node {
  if (node.kind === 'part') {
    const blocks = blocksOf(node, parts[node.props.part]);
    return { ...node, children: blocks.flatMap((block) => said(block, node.props.own ?? {}, (id) => `${node.id}.${id}`, true)) };
  }
  const children = node.children.map((child) => withParts(child, parts));
  return children.some((child, i) => child !== node.children[i]) ? { ...node, children } : node;
}

/** These trees of one site as they are drawn, with the drafts of their parts. */
export async function placeParts(site: string, trees: Node[], signal?: AbortSignal, lang?: string): Promise<Node[]> {
  const ids = [...new Set(trees.flatMap(partIds))];
  if (!ids.length) return trees;
  const parts = Object.fromEntries((await loadParts(site, ids, signal, lang)).map((part) => [part.id, part]));
  return trees.map((tree) => withParts(tree, parts));
}

/** The blocks of a part as blocks of the page, with ids of their own. */
export function asSections(node: PartNode, part: SharedPart, newId: () => string): Node[] {
  return blocksOf(node, part).flatMap((block) => said(block, node.props.own ?? {}, newId, false));
}
