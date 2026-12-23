import type { Node } from '../state/types';

/** `posts.title,posts.cover,people`: the collections a page lists and the fields its blocks show. */
export function listFields(root: Node): string {
  const found = new Set<string>();
  const visit = (node: Node, list: string) => {
    const b = node.binding;
    if (node.kind === 'collection-list' && b) {
      list = b.collection;
      found.add(list);
    } else if (list && b) {
      for (const field of [b.field, b.href]) if (field) found.add(list + '.' + field);
    }
    for (const child of node.children) visit(child, list);
  };
  visit(root, '');
  return [...found].sort().join(',');
}

/** The same without what stands around a part of a page: header, menu, footer and plugin output. */
export function onlyPart(site: Record<string, unknown> | null): Record<string, unknown> | null {
  return site && { ...site, before: [], after: [], extras: null };
}

/**
 * What the published page shows besides this tree: theme, header, menu, footer, plugin output and
 * collection items. Null when it cannot be read, so the page itself still shows.
 */
export async function loadSite(pageId: string, fields: string, signal: AbortSignal): Promise<Record<string, unknown> | null> {
  try {
    const res = await fetch(
      '/api/editor/pages/' + encodeURIComponent(pageId) + '/canvas?fields=' + encodeURIComponent(fields),
      { signal },
    );
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}
