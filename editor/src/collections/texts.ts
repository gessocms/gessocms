/** The search in every text of the site, and where its answers lead. */
import { request } from '../api/request';
import { besideIt, stateLine } from '../publish/standing';
import type { Standing } from '../state/types';
import { t } from '../words';
import type { Command } from './commands';
import { itemUrl } from './model';
import { tabUrl } from '../pages/settingsTabs';

export interface Hit {
  kind: 'page' | 'layout' | 'section' | 'media' | 'item' | 'menu';
  id: string;
  title: string;
  collectionId?: string;
  /** The block of a page or the field of an item. */
  at?: string;
  before: string;
  found: string;
  after: string;
  /** What was found is the title. */
  inTitle: boolean;
  path?: string;
  standing?: Standing;
  /** What its language is called, on a site with several. */
  language?: string;
}
export interface Answer {
  hits: Hit[];
  /** How many pages, items and files were read, of how many. */
  searched: { read: number; all: number };
  next: string | null;
}

/** The server needs this many letters. */
export const ENOUGH = 2;

export const findTexts = (site: string, q: string, after: string, signal?: AbortSignal) =>
  request<Answer>(`/sites/${encodeURIComponent(site)}/find?${new URLSearchParams({ in: 'all', q, limit: '20', ...(after && { after }) })}`, { signal });

const KIND: Record<Exclude<Hit['kind'], 'item'>, string> = {
  page: t('collections.texts.page'),
  layout: t('collections.texts.layout'),
  section: t('collections.texts.shared_part'),
  media: t('collections.texts.file'),
  menu: t('collections.texts.menu'),
};

export function hitCommand(hit: Hit): Command {
  const { kind, id, at, standing, language } = hit;
  const state = standing ? [stateLine(standing), ...besideIt(standing)] : [];
  const params = new URLSearchParams({ page: id, ...(at && { block: at }) });
  return {
    id: `${kind}:${id}`, kind: 'found', name: hit.title,
    collection: hit.collectionId, note: [...(kind === 'item' ? [] : [KIND[kind]]), ...(language ? [language] : []), ...state].join(' · '),
    around: hit.inTitle ? undefined : [hit.before, hit.found, hit.after],
    ...(kind === 'item' ? { url: itemUrl(id) + (at ? '&field=' + encodeURIComponent(at) : '') }
    : kind === 'menu' ? { url: tabUrl('Navigation') + (id === 'footer' ? '&at=footer' : id === 'button' ? '&at=header' : '') }
    : kind === 'media' ? { url: tabUrl('Media') + '&file=' + encodeURIComponent(id) }
    : { page: id, url: '?' + params }),
  };
}
