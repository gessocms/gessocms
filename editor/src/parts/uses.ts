import { request } from '../api/request';
import { path, type SharedPart } from './parts';
import { t } from '../words';

/** How much of a site shows a shared part, drafts included. */
export interface Spread {
  pages: number;
  /** Layouts of posts: every post of the collection shows it. */
  templates: number;
  header: boolean;
  footer: boolean;
  /** Other shared parts that hold it. The pages of those are counted above. */
  parts?: number;
}

/** `Used on 4 pages`, `At the top of every page`, or that nothing shows it. */
export function usedOn({ pages, templates, header, footer, parts = 0 }: Spread): string {
  const said = [
    header && t('parts.uses.at_the_top_of_every'),
    footer && t('parts.uses.at_the_bottom_of_every'),
    pages > 0 && (pages === 1 ? t('parts.uses.used_on_1_page') : t('parts.uses.used_on_pages', { pages })),
    templates > 0 && (templates === 1 ? t('parts.uses.used_in_1_post_layout') : t('parts.uses.used_in_post_layouts', { templates })),
    parts > 0 && t('parts.uses.in_shared_parts', { count: parts }),
  ].filter((one) => one !== false);
  return said.join(' · ') || t('parts.uses.not_used_yet');
}

/** Every part of a site, with how much of the site shows it. */
export const listParts = async (site: string, signal?: AbortSignal) =>
  (await request<{ parts: SharedPart[] }>(path(site) + '?used=true', { signal })).parts;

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
