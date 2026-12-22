import { request } from '../api/request';
import { livePage } from './liveApi';

/** Where visitors can go on this site, by path without slashes around it. */
export interface Addresses {
  live: Set<string>;
  drafts: Set<string>;
}

/** Answered by the server itself, or by something that is no page. */
const PAGE = /^\/(?!(?:media|api|forms|editor)\/)([a-z0-9-]+(?:\/[a-z0-9-]+)*)\/?$/;
const bare = (path: string) => path.replace(/^\/|\/$/g, '');

export async function loadAddresses(signal: AbortSignal): Promise<Addresses> {
  const { pages } = await request<{ pages: { id: string }[] }>('/dashboard/pages', { signal });
  if (!pages.length) return { live: new Set(), drafts: new Set() };
  // The server tells where one page can link to. Where that page is live itself completes the site.
  const id = pages[0].id;
  const [own, targets] = await Promise.all([
    livePage(id),
    request<{ current: string | null; published: string[]; drafts: string[]; redirects: string[] }>(
      `/pages/${encodeURIComponent(id)}/link-targets`,
      { signal },
    ),
  ]);
  const live = new Set([...targets.published, ...targets.redirects]);
  if (own.path) live.add(bare(own.path));
  const drafts = new Set(targets.drafts);
  if (targets.current !== null && !live.has(targets.current)) drafts.add(targets.current);
  return { live, drafts };
}

/** What a link to this site leads to when that is no live page. */
export function addressHint(href: string, known: Addresses | undefined): string {
  const path = href.split(/[?#]/, 1)[0];
  const slug = PAGE.exec(path)?.[1];
  if (!known || !slug || known.live.has(slug)) return '';
  return known.drafts.has(slug)
    ? `The page at ${path} is a draft. Visitors see this link once it is published.`
    : `No page has the address ${path}, so visitors who follow this link find nothing.`;
}
