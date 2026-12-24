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
  if (minutes < 1) return 'Just now';
  if (minutes < 60) return minutes + ' min ago';
  if (minutes < 1440) return Math.floor(minutes / 60) + ' hr ago';
  return Math.floor(minutes / 1440) === 1 ? '1 day ago' : Math.floor(minutes / 1440) + ' days ago';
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
      if (!controller.signal.aborted) fail('Couldn’t load pages.');
    });
    return () => controller.abort();
  }, [offset]);

  function open(id: string) {
    try {
      sessionStorage.setItem('gesso:prompt:' + id, prompt);
      forgetUnsaved();
      location.assign(href(id) + '&assist=1#ai');
    } catch { fail('Allow browser storage to carry your prompt into the editor.'); }
  }
  return <Dialog title="Choose a page" onDismiss={close}>
    <div class="overview-chooser">
      <p>Review your prompt in the editor before sending it.</p>
      {error && <p role="alert">{error}</p>}
      {batch?.pages.map(p => <Button variant="ghost" key={p.id} onClick={() => open(p.id)}>{p.name}<span>{stateLine(p.standing)}</span></Button>)}
      {batch && !batch.pages.length && <p>Create a page first to continue.</p>}
      {offset > 0 && <Button variant="ghost" onClick={() => move(offset - 12)}>Previous</Button>}
      {batch?.more && <Button variant="ghost" onClick={() => move(offset + 12)}>Next</Button>}
    </div>
  </Dialog>;
}

const IDEAS = ['Draft a post', 'Rewrite a heading', 'Improve copy'];

function Composer() {
  const [prompt, setPrompt] = useState('');
  useUnsaved(!!prompt.trim() && !IDEAS.includes(prompt.trim()));
  const [chooser, choose] = useState(false);
  const input = useRef<HTMLTextAreaElement>(null);
  return <>
    <form class="overview-prompt" onSubmit={e => { e.preventDefault(); if (prompt.trim()) choose(true); }}>
      <span class="spark" aria-hidden="true">✦</span>
      <textarea ref={input} aria-label="Ask Gesso" placeholder="Ask Gesso to refine copy, rewrite a heading, or improve a page…"
        value={prompt} onInput={e => setPrompt(e.currentTarget.value)} />
      <div class="prompt-actions">
        {IDEAS.map(label =>
          <button key={label} type="button" onClick={() => {
            setPrompt(label + ' ');
            input.current?.focus();
          }}>{label}</button>)}
        <button class="prompt-send" aria-label="Continue" type="submit" disabled={!prompt.trim()}>↑</button>
      </div>
    </form>
    {chooser && <ChoosePage prompt={prompt.trim()} close={() => choose(false)} />}
  </>;
}

/** What is not on the site yet, pages and items together, last edited first. */
function draftsOf(pages: Page[], items: Found[], collections: Collection[]): Draft[] {
  const names = new Map(collections.map(c => [c.id, c.name]));
  return [
    ...pages.map(p => ({ ...p, note: ['Page', ...besideIt(p.standing)].join(' · ') })),
    ...items.filter(i => !i.standing.public && i.standing.pending !== 'planned').map(i => ({
      id: i.id, name: i.title, updatedAt: i.updatedAt, kind: 'item' as const, note: [names.get(i.collectionId) ?? 'Item', ...besideIt(i.standing)].join(' · '),
    })),
  ].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 6);
}

function Content({ collections, select }: { collections: Collection[]; select: (tab: string) => void }) {
  return <section class="overview-card overview-content">
    <header><h2>Content</h2><button onClick={() => select('Collections')}>Collections ↗</button></header>
    {collections.slice(0, 8).map(c => <div key={c.id}>
      <a href={'?collection=' + encodeURIComponent(c.id)} onClick={follow}>{c.name}</a>
      <span>{c.items.toLocaleString()} {c.items === 1 ? 'item' : 'items'}, {c.live.toLocaleString()} live</span>
      {can('edit') && <a class="g-button g-button--secondary" href={`?collection=${encodeURIComponent(c.id)}&new=${newItemId()}`} onClick={follow}>
        New {(c.singular_name || 'item').toLowerCase()}</a>}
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
  const greeting = hour < 12 ? 'Good Morning' : hour < 18 ? 'Good Afternoon' : 'Good Evening';
  const writer = can('edit');
  const counts = data?.summary;
  return <section class="overview">
    <h1>{greeting}{name && ', ' + name}</h1>
    <p class="overview-subtitle">{writer ? 'What are we working on today?' : 'Here’s what’s happening on your site.'}</p>
    {writer && <Composer />}
    {error ? <p role="alert">Couldn’t load the overview. <a href="">Reload</a></p> :
      !data || !counts ? <p role="status">Loading site activity…</p> :
      <div class="overview-grid">
        {Offer && <Offer siteId={siteId} answered={() => offerZone(undefined)} />}
        <section class="overview-card">
          <header><h2>Recent activity</h2><button onClick={() => select(recent ? 'Activity' : 'Pages')}>View all ↗</button></header>
          <nav class="overview-tabs">
            <button aria-pressed={recent} onClick={() => showRecent(true)}>Recent</button>
            <button aria-pressed={!recent} onClick={() => showRecent(false)}>Drafts</button>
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
            <span class="draft-icon">▤</span><span><b>{p.name}</b><small>{p.note} · edited {ago(p.updatedAt)}</small></span>→
          </a>)}
          {recent && !data.events.length && <p>No recent activity.</p>}
          {!recent && !data.drafts.length && <p>No drafts yet.</p>}
        </section>
        <section class="overview-card site-overview">
          <header><h2>Site overview</h2><button onClick={() => select('Pages')}>Pages ↗</button></header>
          {data.homeless && counts.live + counts.items.live > 0 && <p>Search engines, feeds and shared links need the public address of this site. <button onClick={() => select('Site settings')}>Add it</button></p>}
          <div class="overview-muted">Total pages</div>
          <strong class="overview-count">{counts.total}</strong>
          <progress aria-label="Pages that visitors see" value={counts.live} max={counts.total || 1} />
          <div class="overview-rule" />
          <table class="status-totals">
            <thead><tr><th scope="col">Publishing status</th><th scope="col">Pages</th>{counts.items.total > 0 && <th scope="col">Items</th>}</tr></thead>
            <tbody>{STATUS.map(key => <tr key={key} class={`status-total ${key}`}>
              <th scope="row">{states.filters[key]}</th><td>{counts[key].toLocaleString()}</td>{counts.items.total > 0 && <td>{counts.items[key].toLocaleString()}</td>}
            </tr>)}</tbody>
          </table>
        </section>
        {data.collections.length > 0 && <Content collections={data.collections} select={select} />}
      </div>}
  </section>;
}
