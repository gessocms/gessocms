import { host } from './host';

/** Public path for an internal page. Empty slug is the home page. */
export function pageHref(slug: string): string {
  return slug ? `/${slug}` : '/';
}

export type PageChoice = { id: string; title: string; slug: string };

function isPageChoice(v: unknown): v is PageChoice {
  const { isRecord } = host();
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.title === 'string' &&
    typeof v.slug === 'string'
  );
}

export function pagesFromList(data: unknown): PageChoice[] {
  const { isRecord } = host();
  if (!isRecord(data) || !Array.isArray(data.pages)) return [];
  const out: PageChoice[] = [];
  for (const row of data.pages) {
    if (!isPageChoice(row)) continue;
    out.push({ id: row.id, title: row.title, slug: row.slug });
  }
  return out;
}

/** More pages than this are searched instead of listed. */
const LISTED = 200;
/** The site that has more, so that nobody loads the start of its list again. */
let large = '';

type Get = (url: string) => Promise<unknown>;
const getJson: Get = async (url) => {
  const res = await fetch(url);
  if (!res.ok) throw new Error(String(res.status));
  return res.json();
};
const pagesUrl = (siteId: string, query: Record<string, string>) =>
  `/api/editor/sites/${encodeURIComponent(siteId)}/pages?${new URLSearchParams(query)}`;

/** All pages of the site, or null when they are too many for a list. */
export async function listPages(siteId: string, get = getJson): Promise<PageChoice[] | null> {
  if (large === siteId) return null;
  const data = await get(pagesUrl(siteId, { limit: String(LISTED) }));
  if (!host().isRecord(data) || !data.next_after) return pagesFromList(data);
  large = siteId;
  return null;
}

/** Whether a page can be at this address. Files have addresses of their own. */
export const isPagePath = (href: string): boolean => href.startsWith('/') && !href.startsWith('/media/');

/** The page at an address, if there is one. Another one follows when it has the same title. */
export async function pagesAt(siteId: string, href: string, get = getJson): Promise<PageChoice[]> {
  return pagesFromList(await get(pagesUrl(siteId, { at: href.slice(1) })));
}
