import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { useCollections } from '../collections/collectionList';
import { onOpened } from '../collections/opened';
import { Icon, SEARCH } from '../collections/Icon';
import { lacksPosts } from '../collections/model';
import { can, everywhere } from '../state/role';
import { store, stored } from '../collections/remember';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain, useScreen, Within } from '../ui/loaded';
import { Around, Screen } from '../ui/Screen';
import { go, useSearch } from '../ui/route';
import { ahead } from './ahead';
import { useDesk, waitsIn } from './desk';
import { LeftEdits } from './LeftEdits';
import { collectionAt, DESIGN, entries, entryOf, officeTabs, PAGES, partOf, SETTINGS, sortOut, tabsOf, viewTab, type Entry } from './menu';
import { PageList } from './PageList';
import { Parts } from './Parts';
import { SideMenu } from './SideMenu';
import { SITE_TABS, tabLabel, tabOf, tabUrl } from './settingsTabs';
import { Thumbnail } from './Thumbnail';
import { Timeline } from './Timeline';
import { Workspace } from './Workspace';
import './navigation.css';
import './frame.css';
import { t } from '../words';

export type SiteTools = {
  site: { name: string; id: string; domain?: string };
  rename: (name: string) => void;
  useLayout: (layout: string) => void;
};

const BELL = 'M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4';
const OUT = 'M7 17L17 7 M8 7h9v9';

/** A screen of a file of its own. `load` picks the component out of it. */
function Fetched<P extends object>({ load, ...props }: { load: () => Promise<ComponentType<P>> } & P) {
  const { screen: View, failed } = useScreen(load);
  if (View) return <View {...(props as unknown as P)} />;
  return failed ? <Broken /> : <Screen><Skeleton rows label={t('pages.frame.opening')} /></Screen>;
}

const Broken = () => <Screen><LoadError retry={startAgain}>{t('pages.frame.failed')}</LoadError></Screen>;

const loadHome = () => {
  const url = './home.js';
  return (import.meta.env.DEV ? import('./Home') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Home')>)).then((mod) => mod.Home);
};
const loadReview = () => {
  const url = './review.js';
  return (import.meta.env.DEV ? import('../suggest/Review') : (import(/* @vite-ignore */ url) as Promise<typeof import('../suggest/Review')>)).then((mod) => mod.Review);
};
const loadCalendar = () => {
  const url = './calendar.js';
  return (import.meta.env.DEV ? import('./Calendar') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Calendar')>)).then((mod) => mod.Calendar);
};
const loadRelease = () => {
  const url = './release.js';
  return (import.meta.env.DEV ? import('../publish/Release') : (import(/* @vite-ignore */ url) as Promise<typeof import('../publish/Release')>)).then((mod) => mod.ReleaseScreen);
};
const loadTeam = () => {
  const url = './team.js';
  return (import.meta.env.DEV ? import('./Team') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Team')>)).then((mod) => mod.Team);
};
const loadLanguages = () => {
  const url = './languages.js';
  return (import.meta.env.DEV ? import('../languages/Languages') : (import(/* @vite-ignore */ url) as Promise<typeof import('../languages/Languages')>)).then((mod) => mod.Languages);
};
const loadLocations = () => {
  const url = './locations.js';
  return (import.meta.env.DEV ? import('../locations/HeadOffice') : (import(/* @vite-ignore */ url) as Promise<typeof import('../locations/HeadOffice')>)).then((mod) => mod.HeadOffice);
};
const loadTemplates = () => {
  const url = './templates.js';
  return (import.meta.env.DEV ? import('./Templates') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Templates')>)).then((mod) => mod.Templates);
};

const loadLive = () => {
  const url = './live.js';
  return (import.meta.env.DEV ? import('./Live') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Live')>)).then((mod) => mod.Live);
};
/** Says what went online, and when the live site could not follow. */
function LiveCard() {
  const { screen: Live } = useScreen(loadLive);
  return Live ? <Within at="" instead={null}><Live /></Within> : null;
}

/** The bell and its list. The list comes with the first click. */
function Bell({ siteId, state }: { siteId: string; state: ReturnType<typeof useDesk> }) {
  const [Panel, set] = useState<typeof import('./Bell').BellPanel>();
  const [open, show] = useState(false);
  // A click on the bell closes the open list already, and must not open it again.
  const was = useRef(false);
  const count = waitsIn(state.desk);
  return (
    <>
      <button type="button" class="bell" aria-haspopup="dialog" aria-expanded={open}
        aria-label={count ? `${t('pages.waiting.title')}: ${count}` : t('pages.waiting.title')}
        onPointerDown={() => (was.current = open)}
        onClick={() => {
          if (was.current) return void (was.current = false);
          show(true);
          state.reload();
          const url = './bell.js';
          void (import.meta.env.DEV ? import('./Bell') : import(/* @vite-ignore */ url)).then((mod) => set(() => mod.BellPanel), () => { show(false); go(tabUrl('Overview')); });
        }}>
        <Icon path={BELL} size={18} />
        {count > 0 && <span aria-hidden="true">{count > 99 ? '99+' : count}</span>}
      </button>
      {open && Panel && <Panel siteId={siteId} {...state} close={() => show(false)} />}
    </>
  );
}

function greeting(name: string): string {
  const hour = new Date().getHours();
  const hello = hour < 12 ? t('pages.home.morning') : hour < 18 ? t('pages.home.afternoon') : t('pages.home.evening');
  return name ? t('pages.home.hello', { hello, name }) : hello;
}

/** The menu of the last visit, so that it stands there before the kinds of posts are read. */
function useEntries(site: string, name: string, now: Entry[], known: boolean): Entry[] {
  const key = 'gesso:menu:' + site;
  const [last] = useState(() => stored(key) as { name: string; entries: Entry[] } | null);
  useEffect(() => {
    if (known) store(key, { name, entries: now });
  }, [known && JSON.stringify(now)]);
  return known || last?.name !== name || !Array.isArray(last.entries) ? now : last.entries;
}

/** The frame of the workspace: the menu, what stands above every screen, and the screen that the address names. */
export function Library({ select, name, search, ...tools }: SiteTools & {
  select: (tab: string) => boolean;
  /** How this person is called. */
  name: string;
  /** Opens the search over everything. */
  search: () => void;
}) {
  const { site, useLayout } = tools;
  const at = useSearch();
  const link = new URLSearchParams(at);
  const collections = useCollections(site.id);
  const sorted = useMemo(() => sortOut((collections ?? []).filter((c) => c.mine !== false)), [collections]);
  const state = useDesk(site.id);
  const asked = tabOf(at);
  // A website of one location has no list of them, and that address leads to what it has from head office.
  const tab = asked === 'Locations' && state.desk?.brand?.side === 'home' && !collections?.some((c) => c.chain === 'locations') ? 'Head office' : asked;
  const [opened, setOpened] = useState<string>();
  useEffect(() => onOpened(setOpened), []);
  const main = useRef<HTMLElement>(null);
  const shown = useEntries(site.id, name, entries(sorted, can, !!state.desk?.messages.forms, everywhere(), state.desk?.brand, state.desk?.installations), !!collections && !!state.desk);
  // The first choice of the menu moves people on into the screen it opened, and so does a link that went with the last one.
  const before = useRef(at);
  useEffect(() => {
    const { activeElement } = document;
    if (before.current !== at && (activeElement === document.body || activeElement?.closest('.site-nav'))) main.current?.focus({ preventScroll: true });
    before.current = at;
  }, [at]);

  const known = !!collections && !!state.desk;
  useEffect(() => (known ? ahead(shown.map(({ url }) => url), at) : undefined), [known, at]);

  const writer = can('edit');
  const designer = can('design');
  const owner = can('manageSettings');
  const one = collectionAt(at, collections ?? [], opened);
  const inItem = link.has('item') || link.has('new');
  const newPage = () => useLayout('blank');
  const settings = partOf(tab);
  // A list of posts, whose name and tabs come with the kinds of posts.
  const list = one?.id ?? link.get('collection') ?? link.get('from');
  const design = DESIGN.some(({ id }) => id === tab) && !list && !inItem;
  const chain = tab === 'Locations' ? collections?.find((c) => c.chain === 'locations') : undefined;
  const kind = one ?? (tab === 'Calendar' ? sorted.main[0] : chain);
  // One brand with many websites is on the same screen as one website with many locations.
  const brand = everywhere() && owner && state.desk?.brand?.side !== 'home' ? state.desk?.brand : undefined;
  const lists = tab === 'Locations' && !chain && brand?.side === 'office' ? [{ id: tab, label: tabLabel(tab), url: tabUrl(tab) }, ...officeTabs(false, brand)]
    : tabsOf(sorted, kind?.id ?? '', (permission) => everywhere() && can(permission), brand);
  const view = link.get('view');
  const title = tab === 'Overview' ? greeting(name)
    : tab === 'Collections' && list ? one?.name ?? shown.find(({ id }) => id === list)?.label ?? ''
    : chain?.name ?? tabLabel(tab);

  function screen(): ComponentChildren {
    const change = link.get('change');
    if (change) return <Fetched key={change} load={loadReview} siteId={site.id} id={change} collections={collections ?? []} />;
    const release = link.get('release');
    if (release) return <Fetched key={release} load={loadRelease} siteId={site.id} id={release} />;
    if (tab === 'Overview') {
      return <Fetched key={tab} load={loadHome} siteId={site.id} main={sorted.main.find((c) => c.adds !== false)} lacksPosts={!!collections && lacksPosts(collections)} collections={collections ?? []} state={state} asked={link.get('request')} newPage={newPage} />;
    }
    if (tab === 'Pages') return <PageList siteId={site.id} newPage={newPage} />;
    if (tab === 'Locations' && !state.desk && !state.failed) return <Screen><Skeleton rows label={t('pages.frame.opening')} /></Screen>;
    if (tab === 'Locations') return <Fetched key={tab} load={loadLocations} siteId={site.id} brand={!!brand} />;
    if (tab === 'Languages') return <Fetched key={tab} load={loadLanguages} siteId={site.id} />;
    if (tab === 'Activity') return <Timeline />;
    if (tab === 'Calendar') return <Fetched key={tab} load={loadCalendar} siteId={site.id} />;
    if (tab === 'Team') return can('manageTeam') ? <Fetched key={tab} load={loadTeam} /> : <Screen about={t('pages.Library.only_owners_can_manage_the')} />;
    if (!designer && ['Themes', 'Components', 'Import'].includes(tab)) return <Screen title={t('pages.design.locked')} about={t('pages.design.ask')} />;
    if (tab === 'Templates' && everywhere()) return <Fetched key={tab} load={loadTemplates} siteId={site.id} Thumbnail={Thumbnail} />;
    return <Workspace writer={writer} key={tab} {...tools} tab={tab} select={select} more={sorted.more} />;
  }

  return (
    <>
      <a class="skip" href="#screen" onClick={(event) => { event.preventDefault(); main.current?.focus(); }}>{t('pages.frame.skip')}</a>
      <header class="dash-bar">
        <span class="wordmark">{t('pages.Dashboard.gesso')}<i /></span>
        <button class="page-search" aria-keyshortcuts={t('pages.Dashboard.metak_controlk')} onClick={search}>
          <Icon path={SEARCH} size={17} /> <span>{t('pages.frame.find')}</span> <kbd aria-hidden="true">{/Mac|iP/.test(navigator.platform) ? '⌘ K' : t('pages.Dashboard.ctrl_k')}</kbd>
        </button>
        {state.desk?.url && <a class="view-site" href={state.desk.url} target="_blank" rel="noopener"><Icon path={OUT} size={15} /> {t('pages.frame.view_site')}</a>}
        {site.id && <Bell siteId={site.id} state={state} />}
      </header>
      <SideMenu entries={shown} open={entryOf(at, shown, sorted, opened)} site={site.name || t('pages.Library.gesso')} name={name} unread={state.desk?.messages.unread ?? 0} />
      <main id="screen" class="workspace" ref={main} tabIndex={-1}>
        {writer && site.id && <LeftEdits />}
        <Around.Provider value={{ title, tabs: !inItem && <>
          {!collections && (list || tab === 'Calendar') && <div class="parts" aria-hidden="true"><a>&nbsp;</a></div>}
          {(one || lists.length > 0 || tab === 'Calendar') && <Parts label={lists[0]?.label ?? SITE_TABS.Calendar} tabs={lists} open={tab === 'Calendar' ? tab : tab === 'Locations' && view ? viewTab(view) : kind?.id ?? tab} />}
          {state.desk?.languages && (tab === 'Pages' || tab === 'Languages') && <Parts label={SITE_TABS.Pages} tabs={PAGES} open={tab} />}
          {design && designer && <Parts label={t('pages.menu.design')} tabs={DESIGN} open={tab} />}
          {settings && owner && <Parts label={t('pages.menu.settings')} tabs={SETTINGS.map(({ label, screens: [first] }) => ({ ...first, label }))} open={settings.screens[0].id} />}
          {settings && owner && <Parts small label={settings.label} tabs={settings.screens} open={tab} />}
        </> }}>
          <Within at={at} instead={<Broken />}>{screen()}</Within>
        </Around.Provider>
      </main>
      {writer && site.id && <LiveCard />}
    </>
  );
}
