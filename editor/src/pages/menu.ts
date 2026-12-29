/** What stands in the menu of the workspace, for whom, and where an address belongs. */
import { collectionUrl, type Collection, type SubField } from '../collections/model';
import type { Permission } from '../state/role';
import { t } from '../words';
import type { Desk } from './desk';
import { tabLabel, tabOf, tabUrl } from './settingsTabs';
import { viewUrl } from './views';

/** Kinds of posts in the menu before the rest goes under "More content". */
const IN_MENU = 5;

/** Tab of one view of the screen with all locations. */
export const viewTab = (view: string) => `locations.${view}`;

export interface Entry {
  /** A screen of tabs.ts, or the id of a collection. */
  id: string;
  label: string;
  url: string;
  icon: string;
  /** What waits there for somebody. */
  count?: number;
}

export interface Tab {
  /** A screen of tabs.ts, or the id of a collection. */
  id: string;
  label: string;
  url: string;
}

/** A name with what waits there. */
const waits = (label: string, count: number) => (count > 0 ? `${label} (${count})` : label);

/** The parts of the screen with all locations: those with a page in this website, and those with a website of their own. */
export function officeTabs(pages: boolean, brand?: Desk['brand'], publishes = true): Tab[] {
  const view = (name: string, label: string): Tab => ({ id: viewTab(name), label, url: viewUrl(name) });
  const office = brand?.side === 'office';
  if (!pages && !office) return [];
  return [
    view('changes', t('pages.menu.for_many')),
    view('services', waits(t('pages.menu.who_offers'), office ? brand.requests - brand.content : 0)),
    // Whoever only writes asks for a change of the first two. What locations added is for whoever answers for it.
    ...(publishes ? [view('added', waits(t('pages.menu.added'), office ? brand.content : 0))] : []),
    ...(office ? [view('shared', t('pages.menu.shared'))] : []),
  ];
}

type May = (permission: Permission) => boolean;

export interface Sorted {
  /** In the menu, under their own names. */
  main: Collection[];
  /** Behind "More content". */
  more: Collection[];
  /** What is only a label for one other collection, by the id of that one. */
  under: Map<string, Collection[]>;
}

const targets = (fields: SubField[]): string[] =>
  fields.flatMap(({ type, options }) =>
    type === 'repeater' ? targets(options?.fields ?? []) : (type === 'ref' || type === 'multiref') && options?.collection ? [options.collection] : [],
  );

/**
 * Tags and authors of posts are tabs of the posts, because nothing else refers to them.
 * The others stand in the menu while there is room, also those without pages of their own.
 */
export function sortOut(all: Collection[]): Sorted {
  const usedBy = new Map<string, Set<Collection>>();
  for (const c of all)
    for (const slug of targets(c.fields)) if (slug !== c.slug) usedBy.set(slug, (usedBy.get(slug) ?? new Set()).add(c));
  const above = (c: Collection) => {
    const users = usedBy.get(c.slug);
    return users?.size === 1 ? [...users][0] : undefined;
  };
  const rootOf = (c: Collection): Collection => {
    const seen: Collection[] = [];
    let at = c;
    for (let top = above(at); top && !seen.includes(at); top = above(at)) {
      seen.push(at);
      at = top;
    }
    // Those that refer to each other in a circle belong to the first of them.
    const circle = seen.includes(at) ? seen.slice(seen.indexOf(at)) : [at];
    return all.find((one) => circle.includes(one))!;
  };
  const under = new Map<string, Collection[]>();
  const roots: Collection[] = [];
  for (const c of all) {
    const root = rootOf(c);
    if (root === c) roots.push(c);
    else under.set(root.id, [...(under.get(root.id) ?? []), c]);
  }
  // What locations offer belongs to the locations.
  const chain = roots.find((c) => c.chain === 'locations');
  const theirs = chain ? roots.filter((c) => c.chain && c !== chain) : [];
  if (chain && theirs.length) under.set(chain.id, [...theirs, ...theirs.flatMap((c) => under.get(c.id) ?? []), ...(under.get(chain.id) ?? [])]);
  const own = roots.filter((c) => !theirs.includes(c));
  // Those with pages of their own come first, and of them those that belong to several others go last: posts
  // and recipes before the authors of both. One entry for a single kind would only hide its name.
  const order = (c: Collection) => (c.route === null ? 2 : +(usedBy.get(c.slug)?.size! > 1));
  const inOrder = [...own].sort((a, b) => order(a) - order(b));
  const main = inOrder.slice(0, own.length === IN_MENU + 1 ? own.length : IN_MENU);
  return { main, more: own.filter((c) => !main.includes(c)), under };
}

const listUrl = (c: Collection) => (c.chain === 'locations' ? tabUrl('Locations') : collectionUrl(c.id));

/** The entries of the menu, without the one of the person. */
export function entries(sorted: Sorted, may: May, forms: boolean, whole = true, brand?: Desk['brand'], others?: boolean): Entry[] {
  const chain = sorted.main.some((c) => c.chain === 'locations');
  const office = !!brand && brand.side !== 'home' && whole && may('manageSettings');
  const screen = (id: string, label = tabLabel(id)): Entry => ({ id, label, url: tabUrl(id), icon: id });
  return [
    screen('Overview'),
    ...sorted.main.map((c) => ({ id: c.id, label: c.name, url: listUrl(c), icon: 'post', ...(office && c.chain === 'locations' && { count: brand.requests }) })),
    ...(sorted.more.length ? [screen('More')] : []),
    screen('Pages'),
    ...(may('edit') ? [screen('Media')] : []),
    ...(forms && may('messages') ? [screen('Forms')] : []),
    ...(office && !chain ? [{ ...screen('Locations'), count: brand.requests }] : []),
    ...(brand?.side === 'home' && whole && may('publish') ? [screen('Head office')] : []),
    // Only for whoever looks after some.
    ...(others ? [screen('Other sites')] : []),
    ...(!whole ? [] : may('design') ? [{ ...screen('Themes', t('pages.menu.design')), id: 'design' }] : may('publish') ? [screen('Navigation', t('pages.menu.menu'))] : []),
    ...(may('manageSettings') ? [{ ...screen('Site settings', t('pages.menu.settings')), id: 'settings' }] : may('manageTeam') ? [screen('Team')] : []),
  ];
}

const tab = (id: string, label = tabLabel(id)): Tab => ({ id, label, url: tabUrl(id) });

/** The parts of Design. */
export const DESIGN: Tab[] = ['Themes', 'Navigation', 'Components', 'Templates', 'Collections'].map((id) => tab(id));

/** What stands beside the pages on a site with several languages. */
export const PAGES: Tab[] = ['Pages', 'Languages'].map((id) => tab(id));

interface Part {
  label: string;
  /** The first one opens. */
  screens: Tab[];
}

/** The parts of Settings, each with the screens in it. */
export const SETTINGS: Part[] = [
  { label: t('pages.menu.site'), screens: [tab('Site settings')] },
  // Those who may look in: the team, and guests with a link.
  { label: tabLabel('Team'), screens: ['Team', 'Preview links'].map((id) => tab(id)) },
  { label: t('pages.menu.ai'), screens: ['AI apps', 'AI settings'].map((id) => tab(id)) },
  { label: tabLabel('Marketplace'), screens: [tab('Marketplace')] },
  { label: t('pages.menu.connections'), screens: ['Webhooks', 'Integrations', 'API keys', 'Mail', 'Other sites', 'Outside code'].map((id) => tab(id)) },
  ...['Import', 'Backups'].map((id) => ({ label: tabLabel(id), screens: [tab(id)] })),
  { label: tabLabel('Activity'), screens: ['Activity', 'Audit log'].map((id) => tab(id)) },
];

/** The part of Settings that holds a screen. */
export const partOf = (screen: string) => SETTINGS.find(({ screens }) => screens.some(({ id }) => id === screen));

/** The collection that an address is about. A post says nothing about its own: `open` is what the screen found out. */
export function collectionAt(search: string, all: Collection[], open?: string): Collection | undefined {
  const link = new URLSearchParams(search);
  // The calendar shows the days of every kind, and `from` says whose tab was opened.
  const id = link.get('collection') ?? link.get('from') ?? (link.has('item') ? open : undefined);
  return all.find((c) => c.id === id);
}

/** A kind of posts and what belongs to it, as tabs above their lists. Empty for one that is gone. */
export function tabsOf(sorted: Sorted, id: string, may?: May, brand?: Desk['brand']): Tab[] {
  const all = [...sorted.main, ...sorted.more];
  const root = all.find((c) => c.id === id || sorted.under.get(c.id)?.some((other) => other.id === id));
  if (!root) return [];
  const list = (c: Collection): Tab => ({ id: c.id, label: c.name, url: listUrl(c) });
  if (root.chain === 'locations') {
    return [
      list(root),
      ...officeTabs(!!may?.('edit'), may?.('manageSettings') ? brand : undefined, may?.('publish')),
      ...(sorted.under.get(root.id) ?? []).map(list),
    ];
  }
  return [
    list(root),
    ...(root.route === null ? [] : [{ id: 'Calendar', label: tabLabel('Calendar'), url: `${tabUrl('Calendar')}&from=${encodeURIComponent(root.id)}` }]),
    ...(sorted.under.get(root.id) ?? []).map(list),
  ];
}

/** The entry of the menu that an address belongs to. */
export function entryOf(search: string, shown: Entry[], sorted: Sorted, open?: string): string {
  const has = (id: string) => shown.some((entry) => entry.id === id);
  const all = [...sorted.main, ...sorted.more, ...[...sorted.under.values()].flat()];
  const collection = collectionAt(search, all, open);
  if (collection) {
    const root = tabsOf(sorted, collection.id)[0]?.id;
    return has(root) ? root : 'More';
  }
  // The kinds of posts are not read yet. The menu of the last visit may know this one, and else nothing is marked.
  const link = new URLSearchParams(search);
  if (link.has('collection') || link.has('item')) return shown.find(({ id }) => id === (link.get('collection') ?? open))?.id ?? '';
  const screen = tabOf(search);
  if (screen === 'Calendar') return sorted.main.find((c) => c.route !== null)?.id ?? 'Overview';
  if (screen === 'Locations') return all.find((c) => c.chain === 'locations')?.id ?? (has(screen) ? screen : has('Head office') ? 'Head office' : 'settings');
  if (screen === 'Head office') return has(screen) ? screen : 'settings';
  if (screen === 'Other sites' && has(screen)) return screen;
  if (screen === 'Analytics') return 'Overview';
  if (screen === 'Languages') return 'Pages';
  if (DESIGN.some(({ id }) => id === screen) && has('design')) return 'design';
  if (partOf(screen) && has('settings')) return 'settings';
  if (screen === 'Collections') return has('More') ? 'More' : '';
  // Everybody has a key and apps of their own, and the way there from their account.
  if (['AI apps', 'AI settings', 'API keys'].includes(screen)) return 'Account';
  return screen;
}
