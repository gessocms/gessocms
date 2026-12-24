import { HERE } from '../collections/zones';
import { besideIt, stateLine } from '../publish/standing';
import type { Standing } from '../state/types';
import { states } from '../words/states';
import { Button, Dialog } from '../ui/controls';
import { can } from '../state/role';
import { useEffect, useRef, useState } from 'preact/hooks';
import { newItemId } from '../collections/ids';
import { follow } from '../ui/route';
import { shortDay } from '../ui/time';
import { forgetUnsaved, useUnsaved } from '../ui/unsaved';
import { activityLine } from './activity';
import './overview.css';
import { t } from '../words';

type Page = { id: string; name: string; standing: Standing; updatedAt: number };
type Draft = Omit<Page, 'standing'> & { kind?: 'item'; note: string };
type Collection = { id: string; name: string; singular_name: string; items: number; live: number };
type Found = { id: string; collectionId: string; title: string; standing: Standing; updatedAt: number };
type Batch = { pages: Page[]; more: boolean };
type Change = { id: number; actor: string | null; kind: string; page: string; title: string; at: number; action: string; open: boolean };
type Counts = { total: number; live: number; draft: number; changed: number; scheduled: number };
type Summary = Counts & { items: Counts };
const STATUS = ['live', 'changed', 'scheduled', 'draft'] as const;
const href = (id: string, kind = 'page') => `?${kind}=` + encodeURIComponent(id);

/** Nobody counts back more than a month, so that gets its date. */
export function ago(at: number, now = Date.now()) {
  const minutes = Math.floor((now - at) / 60000);
  if (minutes >= 43200) return shortDay(at, now);
  if (minutes < 1) return t('pages.Overview.just_now');
  if (minutes < 60) return minutes + t('pages.Overview.min_ago');
  if (minutes < 1440) return Math.floor(minutes / 60) + t('pages.Overview.hr_ago');
  return Math.floor(minutes / 1440) === 1 ? t('pages.Overview.1_day_ago') : Math.floor(minutes / 1440) + t('pages.Overview.days_ago');
}

async function read<T>(path: string, signal: AbortSignal, base = 'dashboard/'): Promise<T> {
  const response = await fetch('/api/editor/' + base + path, { signal });
  if (!response.ok) throw Error();
  return response.json();
}

function ChoosePage({ prompt, close }: { prompt: string; close: () => void }) {
  const [offset, move] = useState(0);
  const [batch, setBatch] = useState<Batch>();
  const [error, fail] = useState('');
  useEffect(() => {
    const controller = new AbortController();
    setBatch(undefined);
    void read<Batch>('pages?offset=' + offset, controller.signal).then(setBatch).catch(() => {
      if (!controller.signal.aborted) fail(t('pages.Overview.couldnt_load_pages'));
    });
    return () => controller.abort();
  }, [offset]);

  function open(id: string) {
    try {
      sessionStorage.setItem('gesso:prompt:' + id, prompt);
      forgetUnsaved();
      location.assign(href(id) + '&assist=1#ai');
    } catch { fail(t('pages.Overview.allow_browser_storage_to_carry')); }
  }
  return <Dialog title={t('pages.Overview.choose_a_page')} onDismiss={close}>
    <div class="overview-chooser">
      <p>{t('pages.Overview.review_your_prompt_in_the')}</p>
      {error && <p role="alert">{error}</p>}
      {batch?.pages.map(p => <Button variant="ghost" key={p.id} onClick={() => open(p.id)}>{p.name}<span>{stateLine(p.standing)}</span></Button>)}
      {batch && !batch.pages.length && <p>{t('pages.Overview.create_a_page_first_to')}</p>}
      {offset > 0 && <Button variant="ghost" onClick={() => move(offset - 12)}>{t('pages.Overview.previous')}</Button>}
      {batch?.more && <Button variant="ghost" onClick={() => move(offset + 12)}>{t('pages.Overview.next')}</Button>}
    </div>
  </Dialog>;
}

const IDEAS = [t('pages.Overview.draft_a_post'), t('pages.Overview.rewrite_a_heading'), t('pages.Overview.improve_copy')];

function Composer() {
  const [prompt, setPrompt] = useState('');
  useUnsaved(!!prompt.trim() && !IDEAS.includes(prompt.trim()));
  const [chooser, choose] = useState(false);
  const input = useRef<HTMLTextAreaElement>(null);
  return <>
    <form class="overview-prompt" onSubmit={e => { e.preventDefault(); if (prompt.trim()) choose(true); }}>
      <span class="spark" aria-hidden="true">✦</span>
      <textarea ref={input} aria-label={t('pages.Overview.ask_gesso')} placeholder={t('pages.Overview.ask_gesso_to_refine_copy')}
        value={prompt} onInput={e => setPrompt(e.currentTarget.value)} />
      <div class="prompt-actions">
        {IDEAS.map(label =>
          <button key={label} type="button" onClick={() => {
            setPrompt(label + ' ');
            input.current?.focus();
          }}>{label}</button>)}
        <button class="prompt-send" aria-label={t('pages.Overview.continue')} type="submit" disabled={!prompt.trim()}>↑</button>
      </div>
    </form>
    {chooser && <ChoosePage prompt={prompt.trim()} close={() => choose(false)} />}
  </>;
}

/** What is not on the site yet, pages and items together, last edited first. */
function draftsOf(pages: Page[], items: Found[], collections: Collection[]): Draft[] {
  const names = new Map(collections.map(c => [c.id, c.name]));
  return [
    ...pages.map(p => ({ ...p, note: [t('pages.Overview.page'), ...besideIt(p.standing)].join(' · ') })),
    ...items.filter(i => !i.standing.public && i.standing.pending !== 'planned').map(i => ({
      id: i.id, name: i.title, updatedAt: i.updatedAt, kind: 'item' as const, note: [names.get(i.collectionId) ?? t('pages.Overview.item'), ...besideIt(i.standing)].join(' · '),
    })),
  ].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 6);
}

function Content({ collections, select }: { collections: Collection[]; select: (tab: string) => void }) {
  return <section class="overview-card overview-content">
    <header><h2>{t('pages.Overview.content')}</h2><button onClick={() => select('Collections')}>{t('pages.Overview.collections_2')}</button></header>
    {collections.slice(0, 8).map(c => <div key={c.id}>
      <a href={'?collection=' + encodeURIComponent(c.id)} onClick={follow}>{c.name}</a>
      <span>{t('pages.Overview.live', { items: c.items.toLocaleString(), value: c.items === 1 ? t('pages.Overview.item_2') : t('pages.Overview.items'), live: c.live.toLocaleString() })}</span>
      {can('edit') && <a class="g-button g-button--secondary" href={`?collection=${encodeURIComponent(c.id)}&new=${newItemId()}`} onClick={follow}>
        {t('pages.Overview.new', { singular_name: (c.singular_name || 'item').toLowerCase() })}</a>}
    </div>)}
  </section>;
}

export function Overview({ select, name, siteId }: { select: (tab: string) => void; name: string; siteId: string }) {
  const [data, setData] = useState<{ events: Change[]; drafts: Draft[]; summary: Summary; collections: Collection[]; homeless: boolean }>();
  const [recent, showRecent] = useState(true);
  const [error, fail] = useState(false);
  const [Offer, offerZone] = useState<typeof import('../publish/ZoneOffer').ZoneOffer>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const site = `sites/${encodeURIComponent(siteId)}/`;
    void Promise.all([
      read<{events: Change[]}>('activity', signal),
      read<Batch>('pages?status=draft', signal),
      read<Summary>('summary', signal),
      siteId ? read<{ collections: Collection[] }>('collections', signal, site) : { collections: [] },
      siteId ? read<{ items: Found[] }>('find?q=&limit=50', signal, site) : { items: [] },
      can('manageSettings') ? read<{ sites: { effectiveUrl: string | null; timeZone: string | null }[] }>('sites', signal, '') : { sites: [] },
    ]).then(([activity, drafts, summary, { collections }, { items }, { sites }]) => {
      setData({ events: activity.events.slice(0, 6), drafts: draftsOf(drafts.pages, items, collections), summary, collections, homeless: sites[0]?.effectiveUrl === null });
      if (sites[0]?.timeZone !== null || HERE === 'UTC') return;
      const url = './zoneOffer.js';
      // Nobody misses it: the settings have the same choice.
      void (import.meta.env.DEV ? import('../publish/ZoneOffer') : import(/* @vite-ignore */ url)).then(mod => offerZone(() => mod.ZoneOffer), () => {});
    }).catch(() => { if (!signal.aborted) fail(true); });
    return () => controller.abort();
  }, [siteId]);

  const hour = new Date().getHours();
  const greeting = hour < 12 ? t('pages.Overview.good_morning') : hour < 18 ? t('pages.Overview.good_afternoon') : t('pages.Overview.good_evening');
  const writer = can('edit');
  const counts = data?.summary;
  return <section class="overview">
    <h1>{greeting}{name && ', ' + name}</h1>
    <p class="overview-subtitle">{writer ? t('pages.Overview.what_are_we_working_on') : t('pages.Overview.heres_whats_happening_on_your')}</p>
    {writer && <Composer />}
    {error ? <p role="alert">{t('pages.Overview.couldnt_load_the_overview')} <a href="">{t('pages.Overview.reload')}</a></p> :
      !data || !counts ? <p role="status">{t('pages.Overview.loading_site_activity')}</p> :
      <div class="overview-grid">
        {Offer && <Offer siteId={siteId} answered={() => offerZone(undefined)} />}
        <section class="overview-card">
          <header><h2>{t('pages.Overview.recent_activity')}</h2><button onClick={() => select(recent ? 'Activity' : 'Pages')}>{t('pages.Overview.view_all')}</button></header>
          <nav class="overview-tabs">
            <button aria-pressed={recent} onClick={() => showRecent(true)}>{t('pages.Overview.recent')}</button>
            <button aria-pressed={!recent} onClick={() => showRecent(false)}>{t('pages.Overview.drafts')}</button>
          </nav>
          {recent ? data.events.map(ev => {
            const { who, what } = activityLine(ev.action, ev.actor);
            // A page in the trash or gone has nothing to open.
            return <a key={ev.id} class="overview-event" href={ev.open ? href(ev.page, ev.kind) : undefined}>
              <span class="overview-avatar">{(ev.actor || 'G')[0]}</span>
              <span>{who} {what} <b>{ev.title}</b></span>
              <time>{ago(ev.at)}</time>
            </a>;
          }) : data.drafts.map(p => <a key={p.id} class="overview-event" href={href(p.id, p.kind)}>
            <span class="draft-icon">▤</span><span><b>{p.name}</b><small>{t('pages.Overview.edited', { note: p.note, updatedAt: ago(p.updatedAt) })}</small></span>→
          </a>)}
          {recent && !data.events.length && <p>{t('pages.Overview.no_recent_activity')}</p>}
          {!recent && !data.drafts.length && <p>{t('pages.Overview.no_drafts_yet')}</p>}
        </section>
        <section class="overview-card site-overview">
          <header><h2>{t('pages.Overview.site_overview')}</h2><button onClick={() => select('Pages')}>{t('pages.Overview.pages_2')}</button></header>
          {data.homeless && counts.live + counts.items.live > 0 && <p>{t('pages.Overview.search_engines_feeds_and_shared')} <button onClick={() => select('Site settings')}>{t('pages.Overview.add_it')}</button></p>}
          <div class="overview-muted">{t('pages.Overview.total_pages')}</div>
          <strong class="overview-count">{counts.total}</strong>
          <progress aria-label={t('pages.Overview.pages_that_visitors_see')} value={counts.live} max={counts.total || 1} />
          <div class="overview-rule" />
          <table class="status-totals">
            <thead><tr><th scope="col">{t('pages.Overview.publishing_status')}</th><th scope="col">{t('pages.Overview.pages')}</th>{counts.items.total > 0 && <th scope="col">{t('pages.Overview.items_2')}</th>}</tr></thead>
            <tbody>{STATUS.map(key => <tr key={key} class={`status-total ${key}`}>
              <th scope="row">{states.filters[key]}</th><td>{counts[key].toLocaleString()}</td>{counts.items.total > 0 && <td>{counts.items[key].toLocaleString()}</td>}
            </tr>)}</tbody>
          </table>
        </section>
        {data.collections.length > 0 && <Content collections={data.collections} select={select} />}
      </div>}
  </section>;
}
