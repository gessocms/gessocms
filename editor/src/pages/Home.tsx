import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { firstPost, newItemUrl } from '../collections/newItem';
import { Icon, PLUS } from '../collections/Icon';
import { lower, sinceText, singular, type Collection } from '../collections/model';
import { HERE } from '../collections/zones';
import { besideIt, stateLine, tone } from '../publish/standing';
import { plannedText } from '../publish/siteZone';
import { can } from '../state/role';
import type { Standing } from '../state/types';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded, useScreen } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { editorHref } from './activity';
import type { DeskState } from './desk';
import type { Site } from './liveApi';
import { tabUrl } from './settingsTabs';
import { WaitingList } from './WaitingList';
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
}
interface HomeData {
  drafts: Work[];
  next: Work[];
}
interface Views {
  enabled: boolean;
  days: [number, number][];
}

/** As many as the server sends before somebody asks for all. */
const FEW = 6;

function greeting(name: string): string {
  const hour = new Date().getHours();
  const hello = hour < 12 ? t('pages.home.morning') : hour < 18 ? t('pages.home.afternoon') : t('pages.home.evening');
  return name ? t('pages.home.hello', { hello, name }) : hello;
}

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
        <p>{note}</p>
      </div>
      <span class="row-state">{state}</span>
    </li>
  );
}

function Drafts({ siteId, first, collections }: { siteId: string; first: Work[]; collections: Collection[] }) {
  const [rows, set] = useState(first);
  const [failed, fail] = useState(false);
  const more = () =>
    request<HomeData>(`/sites/${encodeURIComponent(siteId)}/home?all=true`).then(({ drafts }) => set(drafts), () => fail(true));
  return (
    <section aria-labelledby="home-drafts">
      <header>
        <h2 id="home-drafts">{t('pages.home.drafts')}</h2>
        {rows === first && first.length === FEW && <Button variant="ghost" onClick={() => void more()}>{t('pages.home.all_drafts')}</Button>}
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

function Next({ rows, collections }: { rows: Work[]; collections: Collection[] }) {
  return (
    <section aria-labelledby="home-next">
      <header>
        <h2 id="home-next">{t('pages.home.next')}</h2>
        <a href={tabUrl('Calendar')} onClick={follow}>{t('pages.home.calendar')}</a>
      </header>
      {rows.length ? (
        <ul class="rows">
          {rows.map((work) => (
            <Row key={work.id} work={work} note={kindOf(work, collections)} state={<span class="state scheduled">{plannedText(work.at)}</span>} />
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
      <p>{!value ? t('pages.home.statistics_hint') : value.enabled ? t('pages.home.views', { count: views, number: views.toLocaleString() }) : t('pages.home.not_counted')}</p>
    </a>
  );
}

/** The way of a new site to its first visitors. It stays to say that they can see it now. */
function Online({ siteId, url, changed }: { siteId: string; url: string | null; changed: () => void }) {
  const { screen, failed } = useScreen<typeof import('./Start')>(() => {
    const url = './start.js';
    return import.meta.env.DEV ? import('./Start') : import(/* @vite-ignore */ url);
  });
  if (failed) return <p role="alert">{t('pages.start.failed')} <a href="">{t('pages.home.reload')}</a></p>;
  return screen ? <screen.Start siteId={siteId} url={url} changed={changed} /> : <Skeleton label={t('pages.start.loading')} lines={5} />;
}

/** The request that a link in a mail or in the list names. */
function Asked({ id, decided }: { id: string; decided: () => void }) {
  const { screen, failed } = useScreen<typeof import('./Requests')>(() => {
    const url = './requests.js';
    return import.meta.env.DEV ? import('./Requests') : import(/* @vite-ignore */ url);
  });
  if (failed) return <p role="alert">{t('pages.home.failed')} <a href="">{t('pages.home.reload')}</a></p>;
  return screen ? <screen.RequestDialog id={id} close={() => go(tabUrl('Overview'))} decided={decided} /> : null;
}

export function Home({ siteId, name, main, lacksPosts, collections, state, asked, newPage }: {
  siteId: string;
  name: string;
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
  const { desk, failed, reload } = state;
  const writer = can('edit');
  const data = useLoaded((signal) => request<HomeData>(`/sites/${encodeURIComponent(siteId)}/home`, { signal }), [siteId]);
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
  const waits = desk?.waiting.length ?? 0;
  const [starting, start] = useState(false);
  const [making, make] = useState(false);
  useEffect(() => {
    if (desk && !desk.url && can('publish')) start(true);
  }, [desk]);
  return (
    <section class="home">
      <header class="home-head">
        <div>
          <h1>{greeting(name)}</h1>
          <p>{desk ? `${desk.url ? t('pages.home.online') : t('pages.home.offline')} ${waits ? t('pages.home.waits', { count: waits }) : ''}` : ' '}</p>
        </div>
        {writer && (
          <div class="home-new">
            <Button variant={main || starting ? 'secondary' : 'primary'} onClick={newPage}><Icon path={PLUS} /> {t('pages.home.new_page')}</Button>
            {main && <Button variant={starting && !desk?.url ? 'secondary' : 'primary'} onClick={() => go(newItemUrl(main.id))}><Icon path={PLUS} /> {t('pages.home.new_one', { one: lower(singular(main)) })}</Button>}
            {lacksPosts && can('manageSchema') && <Button variant="secondary" disabled={making} onClick={() => { make(true); void firstPost(siteId).finally(() => make(false)); }}><Icon path={PLUS} /> {t('collections.posts.start')}</Button>}
          </div>
        )}
      </header>
      {asked && <Asked key={asked} id={asked} decided={reload} />}
      {starting && <Online siteId={siteId} url={desk?.url ?? null} changed={reload} />}
      {Offer && (desk?.url || !starting) && <Offer siteId={siteId} answered={() => offerZone(undefined)} />}
      {site && desk?.url && site.effectiveUrl === null && (
        <p class="home-hint">{t('pages.home.no_address')} <a href={tabUrl('Site settings')} onClick={follow}>{t('pages.home.add_address')}</a></p>
      )}
      {failed && !desk && <LoadError retry={reload}>{t('pages.waiting.failed')}</LoadError>}
      {waits > 0 && (
        <section aria-labelledby="home-waiting">
          <header><h2 id="home-waiting">{t('pages.waiting.title')}</h2></header>
          <div class="home-card"><WaitingList rows={desk!.waiting} changed={reload} /></div>
        </section>
      )}
      {data.error ? <LoadError retry={data.reload}>{t('pages.home.failed')}</LoadError>
        : !data.value ? <Skeleton label={t('pages.home.loading')} lines={5} />
        : (
          <div class="home-columns">
            {writer && <Drafts siteId={siteId} first={data.value.drafts} collections={collections} />}
            <Next rows={data.value.next} collections={collections} />
          </div>
        )}
      <Statistics siteId={siteId} />
    </section>
  );
}
