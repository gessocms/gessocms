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
  /** The page waits because of it: a made-up fact, or words for another trade. */
  holds: boolean;
}
export interface StartPage {
  id: string;
  title: string;
  slug: string;
  left: Left[];
  /** It waits for what somebody else wrote, or for a review. */
  held: boolean;
  /** Ids of the pages that its links and buttons lead to. */
  leads: string[];
  /** What its language is called, on a site with several. */
  language?: string;
}
export interface StartState {
  /** Visitors find a page at the address of the site. */
  online: boolean;
  /** Another page is online already. The list has those that are not. */
  begun: boolean;
  facts: Sample[];
  /** What somebody has put in for a fact of the example. */
  own: (Sample & { now: string })[];
  /** What the example has not got, and somebody can add: the words of a section that asks for it. */
  asks?: Sample[];
  /** A page has a place for a map of the address. */
  map: boolean;
  mapOn: boolean;
  /** The words of the example are English, whatever the language of the site. */
  inEnglish: boolean;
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
const BARE: Partial<Record<What, string>> = { phone: t('pages.start.phone_number'), hours: t('pages.start.opening_hours'), address: t('pages.start.the_place'), mail: t('pages.start.mail_address') };
export const factName = (what: What) => NAMES[what] ?? what;

export const home = (pages: StartPage[]) => pages.find((page) => page.slug === '');

const ORDER: What[] = ['phone', 'hours', 'address', 'mail'];
/** A field for each fact of the example, also when one's own is in its place. */
export const fields = ({ facts, own }: Pick<StartState, 'facts' | 'own'>) =>
  [...own, ...facts.map((fact) => ({ ...fact, now: '' }))].sort((a, b) => ORDER.indexOf(a.what) - ORDER.indexOf(b.what));

export const keyOf = ({ what, text }: Sample) => `${what} ${text}`;

/** Many a shop is open as the example says. Any other detail that is the same is nobody's own. */
export const isOwn = ({ what, text }: Sample, typed: string) => typed !== '' && (typed !== text || what === 'hours');

export const listed = (names: string[]) => new Intl.ListFormat('en-GB').format(names);

/** What the button says while made-up facts are left and nobody has ticked a page. */
export const firstPut = (facts: Sample[]) => t('pages.start.first', { list: listed([...new Set(facts.map(({ what }) => BARE[what] ?? what))]) });

/** The button names the pages, and says when words on them are not the owner's. */
export function goLabel(names: string[], left: Left[]): string {
  const what = names.length > 3 ? t('pages.start.many', { count: names.length }) : listed(names);
  if (left.some(({ holds }) => holds)) return t('pages.start.publish_made_up', { list: what });
  return left.length ? t('pages.start.publish_ours', { list: what }) : t('pages.start.publish', { list: what });
}

/** Everything of the example on these pages. What stands on several counts once. */
export function leftOn(pages: { left: Left[] }[]): Left[] {
  const seen = new Set<string>();
  return pages.flatMap(({ left }) => left).filter((one) => {
    const key = `${one.pageId} ${one.nodeId} ${keyOf(one)}`;
    return !seen.has(key) && seen.add(key);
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

/** "the phone number, 3 prices and 5 texts" */
export function stillMadeUp(left: Pick<Left, 'what'>[]): string {
  const whats = left.map(({ what }) => kind(what));
  return listed((Object.keys(ONE) as (keyof typeof ONE)[]).flatMap((what) => {
    const count = whats.filter((one) => one === what).length;
    return count ? [ONE[what](count)] : [];
  }));
}

/** What is said about one page, why it waits first. What stands on every page is said once, unless this one waits for it. */
export const placesOf = ({ left }: Pick<StartPage, 'left'>) => left.filter(({ pageId, holds }) => pageId || holds).sort((a, b) => Number(b.holds) - Number(a.holds));

/** What a page still has that is not the owner's, the most important first. */
export function stateOf(page: Pick<StartPage, 'left'>): string {
  const rest = placesOf(page);
  const facts = rest.filter(({ what }) => ORDER.includes(what));
  if (facts.length) return t('pages.start.waits', { list: stillMadeUp(facts) });
  const holding = rest.filter(({ holds }) => holds);
  if (holding.some(({ what }) => what === 'text' || what === 'picture')) return t('pages.start.still', { list: stillMadeUp(rest) });
  const more = rest.filter(({ holds }) => !holds);
  if (holding.length) return t('pages.start.made_up', { list: stillMadeUp(holding) }) + (more.length ? `. ${t('pages.start.suggested', { list: stillMadeUp(more) })}` : '');
  return rest.length ? t('pages.start.suggested', { list: stillMadeUp(rest) }) : t('pages.start.ready');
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
