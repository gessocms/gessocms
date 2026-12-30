import { request } from '../api/request';
import { t } from '../words';

/** Paths of this site without slashes around them, and what visitors find there. */
export type Addresses = Map<string, 'live' | 'draft' | 'nothing'>;

/** Answered by the server itself, or by something that is no page. */
const PAGE = /^\/(?!(?:media|api|forms|editor)\/)([a-z0-9-]+(?:\/[a-z0-9-]+)*)\/?$/;
const pathOf = (href: string) => href.split(/[?#]/, 1)[0];
const slugOf = (href: string) => PAGE.exec(pathOf(href))?.[1];

/** Those that these links lead to and nothing is known of yet. */
export function unknownIn(hrefs: string[], known: Addresses): string[] {
  const slugs = hrefs.map(slugOf).filter((slug): slug is string => !!slug && !known.has(slug));
  return [...new Set(slugs)];
}

/** Many long links do not fit in one address: some proxies refuse more than a few thousand characters. */
const LONGEST = 2000;

export async function loadAddresses(siteId: string, slugs: string[], signal: AbortSignal): Promise<Addresses> {
  const parts: string[] = [];
  for (const slug of slugs) {
    const last = parts.length - 1;
    if (last >= 0 && parts[last].length + slug.length < LONGEST) parts[last] += ',' + slug;
    else parts.push(slug);
  }
  const found = await Promise.all(parts.map((at) => request<{ live: string[]; drafts: string[] }>(
    `/sites/${encodeURIComponent(siteId)}/addresses?at=${at}`,
    { signal },
  )));
  const live = found.flatMap((part) => part.live), drafts = found.flatMap((part) => part.drafts);
  return new Map(slugs.map((slug) => [slug, live.includes(slug) ? 'live' : drafts.includes(slug) ? 'draft' : 'nothing']));
}

/** What a link to this site leads to when that is no live page. */
export function addressHint(href: string, known: Addresses): string {
  const path = pathOf(href);
  const found = known.get(slugOf(href) ?? '');
  if (!found || found === 'live') return '';
  return found === 'draft'
    ? t('pages.addresses.the_page_at_is_a', { path })
    : t('pages.addresses.no_page_has_the_address', { path });
}
