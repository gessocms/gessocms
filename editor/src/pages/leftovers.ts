import type { Node } from '../state/types';
import { t } from '../words';

/** Published items by collection, as the canvas endpoint lists them. */
export type Lists = Record<string, { name: string; items: unknown[] }>;

/** Domains reserved for examples, and one account that an earlier starter embedded. */
const SAMPLE = /(?:[\w.+-]+@|https?:\/\/(?:[\w-]+\.)*)(?:[\w-]+\.)*(?:example\.(?:com|net|org)|[\w-]+\.example)\b|https:\/\/calendly\.com\/studio-maya\b/gi;

function lists(root: Node): Node[] {
  return [...(root.kind === 'collection-list' ? [root] : []), ...root.children.flatMap(lists)];
}

export function listed(root: Node): string[] {
  return [...new Set(lists(root).flatMap((list) => list.binding?.collection ?? []))];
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
export function leftovers(root: Node, found?: Lists | null): string[][] {
  const rows: string[][] = [];
  const slugs = listed(root);
  const unset = lists(root).filter((list) => !list.binding).length;
  if (unset || (slugs.length && found !== undefined)) {
    const problems = [
      unset === 1 ? t('pages.leftovers.choose_a_collection_for_the') : '',
      unset > 1 ? t('pages.leftovers.choose_a_collection_for_lists', { unset }) : '',
      slugs.length && found === null ? t('pages.leftovers.could_not_check_for_published') : '',
      ...(found ? slugs.filter((slug) => !found[slug]?.items.length) : []).map((slug) =>
        found?.[slug]
          ? t('pages.leftovers.has_no_published_items_so', { name: found[slug].name })
          : t('pages.leftovers.the_collection_no_longer_exists', { slug }),
      ),
    ];
    rows.push([t('pages.leftovers.collection_lists'), problems.filter(Boolean).join(' ')]);
  }
  const samples = new Set<string>();
  const visit = (node: Node) => {
    const words = Object.values(node.props).filter((value) => typeof value === 'string');
    for (const text of words) for (const [address] of text.matchAll(SAMPLE)) samples.add(address);
    node.children.forEach(visit);
  };
  visit(root);
  if (samples.size) rows.push([t('pages.leftovers.sample_addresses'), t('pages.leftovers.replace_with_your_own', { value: [...samples].join(', ') })]);
  return rows;
}

/** Rows with something to do come first, so that they are seen without scrolling. */
export const openFirst = (rows: string[][]) => [...rows.filter(([, message]) => message), ...rows.filter(([, message]) => !message)];
