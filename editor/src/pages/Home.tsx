import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { AskAi } from '../assist/offer';
import { firstPost, newItemUrl } from '../collections/newItem';
import { Icon, PLUS } from '../collections/Icon';
import { lower, sinceText, singular, type Collection } from '../collections/model';
import { HERE } from '../collections/zones';
import { besideIt, stateLine, tone } from '../publish/standing';
import { plannedText } from '../publish/siteZone';
import { can, everywhere } from '../state/role';
import type { Standing } from '../state/types';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain, useLoaded, useScreen } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { Screen } from '../ui/Screen';
import { editorHref } from './activity';
import { addsPages, asksIn, waitsIn, type DeskState } from './desk';
import { HostPart, type News, type NoBackup } from './hostParts';
import type { Site } from './liveApi';
import { viewUrl } from './views';
import { tabUrl } from './settingsTabs';
import { StillOpen } from './StillOpen';
import { ToInternet } from './toInternet';
import { OpenComments, WaitingList } from './WaitingList';
import './home.css';
import { t } from '../words';

interface Work {
  /** `page`, `item`, or `part` for a shared part. */
  kind: string;
  id: string;
  collectionId: string | null;
  title: string;
  /** When it was edited last, or when it goes live. */
  at: number;
  standing: Standing;
  /** What its language is called, on a site with several: two pages can have the same title. */
  language?: string;
}
interface HomeData {
  drafts: Work[];
  next: Work[];
  many?: Planned[];
  /** A newer Gesso, where an owner lets the server look for one. */
  update?: News;
  /** For whoever looks after the site: that new work is in no backup. */
  backup?: NoBackup;
}
/** What head office planned for many locations. */
export interface Planned { id: string; title: string; at: number; network?: boolean }
interface Views {
  enabled: boolean;
  days: [number, number][];
}

/** As many as the server sends before somebody asks for all. */
const FEW = 6;

/** What it is, in the words of the site: Page, or the name of one post. */
function kindOf(work: Work, collections: Collection[]): string {
  if (work.kind === 'part') return t('pages.home.part');
  const collection = collections.find((c) => c.id === work.collectionId);
  return work.kind === 'page' ? t('pages.home.page') : collection ? singular(collection) : t('pages.home.post');
}

function Row({ work, note, state }: { work: Work; note: string; state: preact.ComponentChildren }) {
  return (
    <li>
      <div>
        <a href={editorHref(work.id, work.kind)} onClick={work.kind === 'item' ? follow : undefined}>{work.title || t('pages.home.untitled')}</a>
        <p>{note}{work.language && ` · ${work.language}`}</p>
      </div>
      <span class="row-state">{state}</span>
    </li>
  );
}

function Drafts({ siteId, first, collections }: { siteId: string; first: Work[]; collections: Collection[] }) {
  const [all, set] = useState<Work[]>();
  const [failed, fail] = useState(false);
  const rows = all ?? first;
  const more = () =>
    request<HomeData>(`/sites/${encodeURIComponent(siteId)}/home?all=true`).then(({ drafts }) => set(drafts), () => fail(true));
  // Something was decided on this screen. Whoever had asked for all keeps them, as they are now.
  useEffect(() => { if (all) void more(); }, [first]);
  return (
    <section aria-labelledby="home-drafts">
      <header>
        <h2 id="home-drafts">{t('pages.home.drafts')}</h2>
        {!all && first.length === FEW && <Button variant="ghost" onClick={() => void more()}>{t('pages.home.all_drafts')}</Button>}
      </header>
      {failed && <LoadError retry={() => { fail(false); void more(); }}>{t('pages.home.failed')}</LoadError>}
      {rows.length ? (
        <ul class="rows">
          {rows.map((work) => (
            <Row key={work.id} work={work} note={t('pages.home.edited', { kind: kindOf(work, collections), when: sinceText(work.at) })}
              state={<>
                <span class={'state ' + tone(work.standing)}>{stateLine(work.standing)}</span>
                {besideIt(work.standing).map((label) => <span class="state beside" key={label}>{label}</span>)}
              </>} />
          ))}
        </ul>
      ) : <p>{t('pages.home.no_drafts')}</p>}
    </section>
  );
}

function Next({ rows, many = [], collections }: { rows: Work[]; many?: Planned[]; collections: Collection[] }) {
  const next = [...rows, ...many].sort((a, b) => a.at - b.at).slice(0, FEW);
  return (
    <section aria-labelledby="home-next">
      <header>
        <h2 id="home-next">{t('pages.home.next')}</h2>
        <a class="g-button g-button--ghost" href={tabUrl('Calendar')} onClick={follow}>{t('pages.home.calendar')}</a>
      </header>
      {next.length ? (
        <ul class="rows">
          {next.map((work) => ('standing' in work
            ? <Row key={work.id} work={work} note={kindOf(work, collections)} state={<span class="state scheduled">{plannedText(work.at)}</span>} />
            : <li key={work.id}><div><a href={viewUrl('changes')} onClick={follow}>{work.title}</a><p>{t('pages.menu.for_many')}</p></div><span class="row-state"><span class="state scheduled">{plannedText(work.at)}</span></span></li>
          ))}
        </ul>
      ) : <p>{t('pages.home.no_next')}</p>}
    </section>
  );
}

/** How many times pages were looked at this week, and the way to the rest. */
function Statistics({ siteId }: { siteId: string }) {
  const { value } = useLoaded((signal) => request<Views>(`/sites/${encodeURIComponent(siteId)}/metrics?days=7`, { signal }), [siteId]);
  const views = value?.days.reduce((sum, [, count]) => sum + count, 0) ?? 0;
  return (
    <a class="home-statistics" href={tabUrl('Analytics')} onClick={follow}>
      <h2>{t('pages.home.statistics')}</h2>
      <p>{!value ? t('pages.home.statistics_hint') : value.enabled ? t('pages.home.views', { count: views, number: views.toLocaleString() }) : can('manageSettings') ? t('pages.home.not_counted') : t('pages.home.not_counted_owner')}</p>
    </a>
  );
}

/** The way of a new site to its first visitors. It stays to say that they can see it now. */
function Online({ siteId, desk, url, onlyHere, changed }: { siteId: string; desk?: object; url: string | null; onlyHere?: boolean; changed: () => void }) {
  const { screen, failed } = useScreen<typeof import('./Start')>(() => {
    const url = './start.js';
    return import.meta.env.DEV ? import('./Start') : import(/* @vite-ignore */ url);
  });
  if (failed) return <LoadError retry={startAgain}>{t('pages.start.failed')}</LoadError>;
  return screen ? <screen.Start siteId={siteId} desk={desk} url={url} onlyHere={onlyHere} changed={changed} /> : <Skeleton label={t('pages.start.loading')} lines={5} />;
}

/** The request that a link in a mail or in the list names. */
function Asked({ id, decided }: { id: string; decided: () => void }) {
  const { screen, failed } = useScreen<typeof import('./Requests')>(() => {
    const url = './requests.js';
    return import.meta.env.DEV ? import('./Requests') : import(/* @vite-ignore */ url);
  });
  if (failed) return <LoadError retry={startAgain}>{t('pages.home.failed')}</LoadError>;
  return screen ? <screen.RequestDialog id={id} close={() => go(tabUrl('Overview'))} decided={decided} /> : null;
}

export function Home({ siteId, main, lacksPosts, collections, state, asked, newPage }: {
  siteId: string;
  /** The collection that "New post" is for. */
  main?: Collection;
  /** There is no place for news and posts yet. */
  lacksPosts?: boolean;
  collections: Collection[];
  state: DeskState;
  /** The request to show. */
  asked: string | null;
  newPage: () => void;
}) {
  const { desk, failed } = state;
  const writer = can('edit');
  const data = useLoaded((signal) => request<HomeData>(`/sites/${encodeURIComponent(siteId)}/home`, { signal }), [siteId]);
  /** What is online now is no draft any more. */
  const reload = () => {
    state.reload();
    data.reload();
  };
  const [site, know] = useState<Site>();
  const [Offer, offerZone] = useState<typeof import('../publish/ZoneOffer').ZoneOffer>();
  useEffect(() => {
    if (!can('manageSettings')) return;
    const wait = new AbortController();
    request<{ sites: Site[] }>('/sites', { signal: wait.signal }).then(({ sites }) => {
      know(sites[0]);
      if (sites[0]?.timeZone !== null || HERE === 'UTC') return;
      const url = './zoneOffer.js';
      // Nobody misses it: the settings have the same choice.
      void (import.meta.env.DEV ? import('../publish/ZoneOffer') : import(/* @vite-ignore */ url)).then((mod) => offerZone(() => mod.ZoneOffer), () => {});
    }, () => {});
    return () => wait.abort();
  }, [siteId]);
  const waits = waitsIn(desk);
  const asks = asksIn(desk);
  const [starting, start] = useState(false);
  const [making, make] = useState(false);
  useEffect(() => {
    if (desk && (!desk.url || desk.homeWaits) && can('edit') && everywhere()) start(true);
  }, [desk]);
  /** Whoever types the address of the site finds something there. */
  const online = desk?.homeWaits ? null : (desk?.url ?? null);
  const noAddress = !!site && !!desk?.url && site.effectiveUrl === null;
  return (
    <Screen class="home" about={desk ? `${desk.homeWaits ? t('pages.home.home_waits') : online ? desk.onlyHere ? t('pages.home.here') : t('pages.home.online') : t('pages.home.offline')} ${asks ? t('pages.home.waits', { count: asks }) : ''}` : ' '}
      actions={writer && <>
        {addsPages() && <Button variant={main || starting ? 'secondary' : 'primary'} onClick={newPage}><Icon path={PLUS} /> {t('pages.home.new_page')}</Button>}
        {main && <Button variant={starting && !online ? 'secondary' : 'primary'} onClick={() => go(newItemUrl(main.id))}><Icon path={PLUS} /> {t('pages.home.new_one', { one: lower(singular(main)) })}</Button>}
        {main && <AskAi class="g-button g-button--ghost" want={() => ({ what: 'entry', collection: main.id, one: lower(singular(main)) })}>{t('pages.home.draft_one', { one: lower(singular(main)) })}</AskAi>}
        {lacksPosts && can('manageSchema') && <Button variant="secondary" disabled={making} onClick={() => { make(true); void firstPost(siteId).finally(() => make(false)); }}><Icon path={PLUS} /> {t('collections.posts.start')}</Button>}
      </>}>
      {asked && <Asked key={asked} id={asked} decided={reload} />}
      {failed && !desk && <LoadError retry={reload}>{t('pages.waiting.failed')}</LoadError>}
      {desk && (waits > 0 || desk.comments > 0) && (
        <section aria-label={asks || !waits ? t('pages.waiting.title') : t('pages.waiting.told')}>
          {waits > 0 && <>
            <header><h2>{asks ? t('pages.waiting.title') : t('pages.waiting.told')}</h2></header>
            <WaitingList desk={desk} changed={reload} titled={!asks} />
          </>}
          <OpenComments siteId={siteId} count={desk.comments} />
        </section>
      )}
      {data.value?.backup && <HostPart part="OldBackup" backup={data.value.backup} />}
      {data.value?.update && <HostPart part="NewVersion" news={data.value.update} />}
      {starting && <Online siteId={siteId} desk={desk} url={online} onlyHere={desk?.onlyHere} changed={reload} />}
      {desk?.url && can('publish') && everywhere() && <StillOpen key={desk.url} siteId={siteId} />}
      {data.error ? <LoadError retry={data.reload}>{t('pages.home.failed')}</LoadError>
        : !data.value ? <Skeleton rows label={t('pages.home.loading')} />
        : (
          <div class="home-columns">
            {writer && <Drafts siteId={siteId} first={data.value.drafts} collections={collections} />}
            <Next rows={data.value.next} many={data.value.many} collections={collections} />
          </div>
        )}
      {everywhere() && <Statistics siteId={siteId} />}
      {desk?.url && (Offer || noAddress) && (
        <section class="home-asks" aria-labelledby="home-asks">
          <h2 id="home-asks">{t('pages.home.asks')}</h2>
          {noAddress && desk.onlyHere && !starting && <div class="home-ask">
            <p>{t('publish.said.onlyHere')}</p>
            <ToInternet />
          </div>}
          {noAddress && <div class="home-ask">
            <p>{t('pages.home.no_address')}</p>
            <a class="g-button" href={tabUrl('Site settings')} onClick={follow}>{t('pages.home.add_address')}</a>
          </div>}
          {Offer && <Offer siteId={siteId} answered={() => offerZone(undefined)} />}
        </section>
      )}
    </Screen>
  );
}
