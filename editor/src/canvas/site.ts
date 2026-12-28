/** The same without what stands around a part of a page: header, menu, footer and plugin output. */
export function onlyPart(site: Record<string, unknown> | null): Record<string, unknown> | null {
  if (!site) return null;
  // Its styles stay: they hold the names, and the text and button styles of the site.
  const { css, parts } = (site.extras ?? {}) as { css?: string; parts?: string };
  return { ...site, before: [], after: [], extras: css ? { css, parts } : null };
}

/**
 * What the published page shows besides its own tree: theme, header, menu, footer and plugin
 * output. Null when it cannot be read, so the page itself still shows.
 */
export async function loadSite(pageId: string, signal: AbortSignal): Promise<Record<string, unknown> | null> {
  try {
    const res = await fetch('/api/editor/pages/' + encodeURIComponent(pageId) + '/canvas', { signal });
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}
