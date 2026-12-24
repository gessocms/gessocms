/** What the card "Put your site online" works out from the answer of the server. */
import { t } from '../words';
import { tabUrl } from './settingsTabs';

export type What = 'phone' | 'hours' | 'address' | 'mail' | 'price' | 'claim' | 'text' | 'link' | 'picture';
/** A text or picture of the example. A picture has its description. */
export interface Sample { text: string; what: What }
export interface Left extends Sample {
  /** The page or the shared part it stands in. Null for what stands around every page. */
  pageId: string | null;
  /** Null for what search engines read. */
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
  /** A page has an empty place for a map of the address. */
  map: boolean;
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

/** People change a promise the same way as any other text. */
const kind = (what: What) => (what === 'claim' || what === 'link' ? 'text' : what);
const ONE: Record<ReturnType<typeof kind>, (count: number) => string> = {
  phone: () => t('pages.start.the_phone'),
  hours: () => t('pages.start.the_hours'),
  address: () => t('pages.start.the_address'),
  mail: () => t('pages.start.the_mail'),
  price: (count) => t('pages.start.prices', { count }),
  text: (count) => t('pages.start.texts', { count }),
  picture: (count) => t('pages.start.pictures', { count }),
};

/** "the phone number, 3 prices, 5 texts" */
export function stillMadeUp(left: Left[]): string {
  const whats = left.map(({ what }) => kind(what));
  return (Object.keys(ONE) as (keyof typeof ONE)[]).flatMap((what) => {
    const count = whats.filter((one) => one === what).length;
    return count ? [ONE[what](count)] : [];
  }).join(', ');
}

/** One of them in a list. */
export const leftName = ({ what, text, pageId, nodeId }: Left) =>
  what === 'picture' ? t('pages.start.picture', { text })
    : !pageId ? t('pages.start.footer', { text })
    : !nodeId ? t('pages.start.google', { text }) : text;

/** Where it can be changed. */
export function placeUrl({ pageId, nodeId }: Pick<Left, 'pageId' | 'nodeId'>): string {
  if (!pageId) return tabUrl('Navigation');
  return `?page=${encodeURIComponent(pageId)}${nodeId ? `&block=${encodeURIComponent(nodeId)}` : '&google=1'}`;
}
