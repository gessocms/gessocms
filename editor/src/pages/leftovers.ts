import type { Node } from '../state/types';

/** Published items by collection, as the canvas endpoint lists them. */
export type Lists = Record<string, { name: string; items: unknown[] }>;

/** Domains reserved for examples, and one account that an earlier starter embedded. */
const SAMPLE = /(?:[\w.+-]+@|https?:\/\/(?:[\w-]+\.)*)(?:[\w-]+\.)*(?:example\.(?:com|net|org)|[\w-]+\.example)\b|https:\/\/calendly\.com\/studio-maya\b/gi;

export function listed(root: Node): string[] {
  const slugs = new Set<string>();
  const visit = (node: Node) => {
    if (node.kind === 'collection-list' && node.binding) slugs.add(node.binding.collection);
    node.children.forEach(visit);
  };
  visit(root);
  return [...slugs];
}

/** Published items of the collections on this page. Null when they cannot be read. */
export async function loadLists(id: string, root: Node, signal: AbortSignal): Promise<Lists | null> {
  const slugs = listed(root);
  if (!slugs.length) return {};
  try {
    const path = `/api/editor/pages/${encodeURIComponent(id)}/canvas?fields=${encodeURIComponent(slugs.join(','))}`;
    const reply = await fetch(path, { signal });
    return reply.ok ? (await reply.json()).lists : null;
  } catch {
    return null;
  }
}

/** What a starter brings that is not ready for visitors: lists that show nothing and sample addresses. */
export function leftovers(root: Node, lists?: Lists | null): string[][] {
  const rows: string[][] = [];
  const slugs = listed(root);
  if (slugs.length && lists !== undefined) {
    const empty = slugs.filter((slug) => !lists?.[slug]?.items.length);
    rows.push([
      'Collection lists',
      !lists
        ? 'Could not check for published items.'
        : empty
            .map((slug) =>
              lists[slug]
                ? `${lists[slug].name} has no published items, so its list shows nothing.`
                : `The collection “${slug}” no longer exists, so its list shows nothing.`,
            )
            .join(' '),
    ]);
  }
  const found = new Set<string>();
  const visit = (node: Node) => {
    const words = Object.values(node.props).filter((value) => typeof value === 'string');
    for (const text of words) for (const [address] of text.matchAll(SAMPLE)) found.add(address);
    node.children.forEach(visit);
  };
  visit(root);
  if (found.size) rows.push(['Sample addresses', `Replace ${[...found].join(', ')} with your own.`]);
  return rows;
}

/** Rows with something to do come first, so that they are seen without scrolling. */
export const openFirst = (rows: string[][]) => [...rows.filter(([, message]) => message), ...rows.filter(([, message]) => !message)];
