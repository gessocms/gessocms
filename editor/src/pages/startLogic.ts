/** What the card "Put your site online" works out from the answer of the server. */
import { t } from '../words';
import { tabUrl } from './settingsTabs';

export type What = 'phone' | 'hours' | 'address' | 'mail' | 'price' | 'claim' | 'text' | 'link';
/** A made-up text of a starter. */
export interface Sample { text: string; what: What }
export interface Left extends Sample {
  /** The page or the shared part it stands in. Null for what stands around every page. */
  pageId: string | null;
  nodeId: string | null;
}
export interface StartPage {
  id: string;
  title: string;
  slug: string;
  left: Left[];
  /** Ids of the pages that its links and buttons lead to. */
  leads: string[];
}
export interface StartState {
  online: boolean;
  facts: Sample[];
  pages: StartPage[];
  more: boolean;
  exampleItems: number;
  /** The last time that facts were put in, as long as it can be taken back. */
  filled: { id: string; places: number } | null;
}

const NAMES: Partial<Record<What, string>> = {
  phone: t('pages.start.phone'),
  hours: t('pages.start.hours'),
  address: t('pages.start.address'),
  mail: t('pages.start.mail'),
};
export const factName = (what: What) => NAMES[what] ?? what;

export const home = (pages: StartPage[]) => pages.find((page) => page.slug === '');

/** The facts that somebody has typed, as the server takes them, with their place in the form. */
export function toFill(facts: Sample[], own: Record<string, string>) {
  return facts.flatMap(({ what, text }, at) => {
    const now = (own[at] ?? '').trim();
    return now ? [{ at, what, was: text, now }] : [];
  });
}

const ONE: Record<What, (count: number) => string> = {
  phone: () => t('pages.start.the_phone'),
  hours: () => t('pages.start.the_hours'),
  address: () => t('pages.start.the_address'),
  mail: () => t('pages.start.the_mail'),
  price: (count) => t('pages.start.prices', { count }),
  claim: (count) => t('pages.start.claims', { count }),
  text: (count) => t('pages.start.texts', { count }),
  link: (count) => t('pages.start.links', { count }),
};

/** "the phone number, 3 prices" */
export function stillMadeUp(left: Left[]): string {
  const counts = new Map<What, number>();
  for (const { what } of left) counts.set(what, (counts.get(what) ?? 0) + 1);
  return [...counts].map(([what, count]) => ONE[what](count)).join(', ');
}

/** Where a made-up text can be changed. */
export function placeUrl(left?: Left): string {
  if (!left?.pageId) return tabUrl('Navigation');
  const block = left.nodeId ? `&block=${encodeURIComponent(left.nodeId)}` : '';
  return `?page=${encodeURIComponent(left.pageId)}${block}`;
}

/** The next thing to do about a page with made-up texts, by the first of them. */
export function taskOf([first]: Left[]): string {
  switch (first?.what) {
    case 'price': return t('pages.start.do_prices');
    case 'claim': return t('pages.start.do_claims');
    case 'text': return t('pages.start.do_texts');
    case 'link': return t('pages.start.do_links');
    default: return t('pages.start.do_details');
  }
}
