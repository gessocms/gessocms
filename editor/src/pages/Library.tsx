import type { ComponentChildren } from 'preact';
import { can } from '../state/role';
import { useEffect, useRef, useState } from 'preact/hooks';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { activityLine } from './activity';
import { SETTINGS_TABS, tabLabel } from './settingsTabs';
import { follow, useSearch } from '../ui/route';
import { readable, shortDay } from '../ui/time';
import { t } from '../words';

const states = { draft: t('pages.Library.draft'), scheduled: t('pages.Library.scheduled'), published: t('pages.Library.published'), changed: t('pages.Library.unpublished_changes') };
type Card = { id: string; name: string; slug: string; status: keyof typeof states; scheduledFor?: string | null; updatedAt: number; live: string | null };
type PageActions = typeof import('./PageAddress');
type Batch = { pages: Card[]; more: boolean };
type Change = { id: number; actor: string | null; kind: string; page: string; title: string; at: number; action: string; open: boolean };
const href = (id: string, kind = 'page') => `?${kind}=` + encodeURIComponent(id);

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch('/api/editor/' + path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
}

// Only mount a sandbox while the card is near the viewport. The same static
// document as the editor receives the tree as data, never as HTML.
function Thumbnail({ page, large = false }: { page: { id: string }; large?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [visible, show] = useState(false);
  const [source, setSource] = useState<Node>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => show(entry.isIntersecting), { rootMargin: '100px' });
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (!visible || source) return;
    const controller = new AbortController();
    void read<{ root: Node }>('pages/' + encodeURIComponent(page.id), controller.signal).then((data) => {
      if (!controller.signal.aborted) setSource(data.root);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [visible, source, page.id]);
  return <div class={large ? 'draft-frame' : 'thumbnail'} ref={box} aria-hidden={!large}>
    {visible && source ? <PagePreview pageId={page.id} root={source} title={large ? t('pages.Library.draft_preview') : t('pages.Library.draft_thumbnail')} inert={!large} /> : failed ? t('pages.Library.preview_unavailable') : null}
  </div>;
}

function Preview({ page, close }: { page: Card; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [mobile, setMobile] = useState(false);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return <dialog class="draft-preview" aria-label={t('pages.Library.draft_preview')} ref={dialog} onClose={close}>
    <header>
      <strong>{page.name}</strong>
      <div class="view-toggle">
        <button aria-pressed={!mobile} onClick={() => setMobile(false)}>{t('pages.Library.desktop')}</button>
        <button aria-pressed={mobile} onClick={() => setMobile(true)}>{t('pages.Library.phone')}</button>
      </div>
      <button class="quiet" onClick={() => dialog.current?.close()}>{t('pages.Library.close')}</button>
    </header>
    <div class={mobile ? 'phone-preview' : ''}><Thumbnail page={page} large /></div>
  </dialog>;
}

function History({ page, close }: { page?: Card; close: () => void }) {
  const [rows, setRows] = useState<Change[]>([]);
  const [before, setBefore] = useState('');
  const [next, setNext] = useState<number | null>(null);
  const [busy, setBusy] = useState(true);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    const params = new URLSearchParams();
    if (page) params.set('page', page.id);
    if (before) params.set('before', before);
    setBusy(true);
    void read<{events: Change[]; next: number | null}>('dashboard/activity?' + params, controller.signal).then(data => {
      if (controller.signal.aborted) return;
      setRows(old => old.concat(data.events));
      setNext(data.next);
      setBusy(false);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [before, page]);
  return <section class="timeline">
    {page && <button class="quiet" onClick={close}>{t('pages.Library.all_activity')}</button>}
    <h1 class="screen-title">{page ? page.name + t('pages.Library.edit_history') : t('pages.Library.activity')}</h1>
    {rows.map(row => {
      const { who, what } = activityLine(row.action, row.actor);
      return <div key={row.id} class="event-row">
        <span class="initial" aria-hidden="true">{Array.from(row.actor || 'G')[0]}</span>
        <span><strong>{who}</strong> {what} {row.open ? <a href={href(row.page, row.kind)}>{row.title}</a> : row.title}</span>
        <time>{readable(row.at)}</time>
      </div>;
    })}
    {!rows.length && !busy && <p>{t('pages.Library.no_page_activity_yet')}</p>}
    {failed ? <p role="alert">{t('pages.Library.couldnt_load_history')} <a href="">{t('pages.Library.reload')}</a></p> : busy ? <p>{t('pages.Library.loading_history')}</p> :
      next !== null && <button class="quiet" onClick={() => setBefore(String(next))}>{t('pages.Library.older_activity')}</button>}
  </section>;
}

function loadTrash(): Promise<typeof import('./Trash')> {
  const url = './trash.js';
  return import.meta.env.DEV ? import('./Trash') : import(/* @vite-ignore */ url);
}

/** What can be done to a page beyond opening it. */
function CardMenu({ page, siteId, done, trashed }: { page: Card; siteId: string; done: () => void; trashed: () => void }) {
  const box = useRef<HTMLDetailsElement>(null);
  const [failed, fail] = useState('');
  const close = () => { if (box.current) box.current.open = false; };
  useEffect(() => {
    const outside = (event: Event) => {
      if (box.current?.open && !box.current.contains(event.target as Element)) close();
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('focusin', outside);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('focusin', outside);
    };
  }, []);
  async function run(act: () => Promise<unknown>, then = done) {
    close();
    fail('');
    // The dialog gives the focus back to what had it.
    box.current?.querySelector('summary')?.focus();
    try {
      if (await act()) then();
    } catch (cause) {
      fail(cause instanceof TypeError ? t('pages.Library.couldnt_open_this_reload_and') : (cause as Error).message);
      box.current!.open = true;
    }
  }
  const actions = (): Promise<PageActions> => {
    const url = './pageAddress.js';
    return import.meta.env.DEV ? import('./PageAddress') : import(/* @vite-ignore */ url);
  };
  const ref = { id: page.id, name: page.name, slug: page.slug, siteId: siteId || undefined };
  return <details class="card-menu" ref={box} onKeyDown={event => {
    if (event.key !== 'Escape' || !box.current?.open) return;
    close();
    box.current.querySelector('summary')?.focus();
  }}>
    <summary aria-label={t('pages.Library.more_actions_for', { name: page.name })}>{t('pages.Library.more')}</summary>
    <div>
      <button type="button" onClick={() => void run(async () => (await actions()).renamePage(ref))}>{t('pages.Library.rename_or_change_address')}</button>
      {page.slug && <button type="button" onClick={() => void run(async () => (await actions()).makeHomePage(ref))}>{t('pages.Library.make_home_page')}</button>}
      <button type="button" class="danger" onClick={() => void run(async () => (await loadTrash()).moveToTrash(ref), trashed)}>{t('pages.Library.move_to_trash')}</button>
      {failed && <p role="alert">{failed}</p>}
    </div>
  </details>;
}

const icons: Record<string, string> = {
  Inbox: 'M3 5h18v14H3z M3 13h5l2 3h4l2-3h5',
  Analytics: 'M4 12h3v9H4z M11 3h3v18h-3z M18 8h3v13h-3z',
  Plugins: 'M3 4h7a3 3 0 1 1 5 0h6v6a3 3 0 1 0 0 5v6h-7a3 3 0 1 0-5 0H3z',
  Integrations: 'M8 2v6 M16 2v6 M5 8h14v4a7 7 0 0 1-14 0z M12 19v3',
  Components: 'M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5 M12 12v10',
  Themes: 'M12 3a9 9 0 1 0 0 18c4 0-2-6 4-6h1c7 0 4-12-5-12z M7 11h1 M10 7h1 M15 8h1',
  Navigation: 'M9 3h6v5H9z M2 16h6v5H2z M16 16h6v5h-6z M12 8v4 M5 16v-4h14v4',
  Forms: 'M5 4h14v17H5z M8 8h8 M8 12h8 M8 16h4',
  Import: 'M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4',
  Overview: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  Pages: 'M5 3h9l5 5v13H5z M14 3v6h5 M8 13h8 M8 17h6',
  Calendar: 'M4 6h16v15H4z M4 10h16 M8 3v5 M16 3v5 M8 14h2 M13 14h3 M8 17h2',
  Collections: 'M3 7l9-5 9 5-9 5z M3 12l9 5 9-5 M3 17l9 5 9-5',
  Activity: 'M3 11a9 9 0 1 1 2 7 M3 5v6h6 M12 7v6l4 2',
  Marketplace: 'M3 3h7v7H3z M14 14h7v7h-7z M3 14h7v7H3z M14 6h7 M17.5 2.5v7',
  'AI settings': 'M10 4Q10 12 2 13Q10 14 10 22Q11 14 19 13Q11 12 10 4Z M18 2v7 M15 5.5h6',
  'Site settings': 'M2 7h4m6 0h10M2 17h10m6 0h4 M12 7a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M18 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  Team: 'M3 21v-2a6 5 0 0 1 12 0v2 M13 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M16 4a4 4 0 0 1 0 7 M17 14q5 1 4 7',
  Account: 'M4 21a8 7 0 0 1 16 0 M16 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0',
};

/** Every collection below Collections, while somebody works there. */
function CollectionLinks({ siteId, done }: { siteId: string; done: () => void }) {
  const [all, set] = useState<{ id: string; name: string }[]>([]);
  const [changes, again] = useState(0);
  const open = new URLSearchParams(useSearch()).get('collection');
  useEffect(() => {
    const change = () => again(n => n + 1);
    addEventListener('gesso:collections', change);
    return () => removeEventListener('gesso:collections', change);
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    void read<{ collections: typeof all }>(`sites/${encodeURIComponent(siteId)}/collections`, controller.signal)
      .then(result => set(result.collections), () => {});
    return () => controller.abort();
  }, [siteId, changes]);
  return <>{all.map(c => <a key={c.id} class="nav-label" href={'?collection=' + encodeURIComponent(c.id)} title={c.name}
    aria-current={open === c.id ? 'page' : undefined} onClick={e => { follow(e); done(); }}>{c.name}</a>)}</>;
}

/** Edits to items that an earlier tab left on this device are sent from any screen. Those that need a decision are named. */
function LeftEdits() {
  const search = useSearch();
  const [desk, set] = useState<Pick<typeof import('../collections/ItemEditor'), 'stuck'>>();
  useEffect(() => {
    let left = false;
    try { left = Object.keys(localStorage).some(key => key.startsWith('gesso:qi:')); } catch { /* No storage, no edits. */ }
    if (!left) return;
    const url = './item.js';
    void (import.meta.env.DEV ? import('../collections/ItemEditor') : import(/* @vite-ignore */ url) as Promise<typeof import('../collections/ItemEditor')>)
      .then(async mod => { await mod.sweepItems(); set(mod); }).catch(() => {});
  }, []);
  // The writing screen says it by itself.
  const items = desk && !new URLSearchParams(search).has('item') ? desk.stuck('') : [];
  return items.length ? <p role="alert" class="left-edits">{t('pages.Library.your_changes_are_not_saved')} {items.map(({ page, name }, i) =>
    <>{i > 0 && ', '}<a key={page} href={'?item=' + encodeURIComponent(page)} onClick={follow}>{name || t('pages.Library.untitled')}</a></>)}</p> : null;
}

export type SiteTools = {
  site: { name: string; id: string; domain?: string };
  rename: (name: string) => void;
  useLayout: (layout: string) => void;
};

/** What people read above each group of the menu. */
const GROUPS: Record<string, string> = { Content: t('pages.Library.content'), Appearance: t('pages.Library.appearance'), Extensions: t('pages.Library.extensions'), Workspace: t('pages.Library.workspace') };

export function Library({ media, inbox, tab, select, name, ...tools }: SiteTools & {
  media: ComponentChildren; inbox: ComponentChildren; tab: string; select: (tab: string) => boolean; name: string;
}) {
  const { site } = tools;
  const [expanded, expand] = useState(false);
  const [Workspace, setWorkspace] = useState<typeof import('./Workspace').Workspace | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [preview, setPreview] = useState<Card>();
  const team = can('manageTeam');
  const writer = can('edit');
  const groups = {
    Content: [t('pages.Library.pages'), ...(site.id ? [t('pages.Library.collections'), t('pages.Library.calendar')] : []), t('pages.Library.media'), ...(site.id ? [t('pages.Library.forms')] : []),
      ...(site.id && writer && can('manageSchema') ? [t('pages.Library.import')] : [])],
    ...(site.id ? { Appearance: [t('pages.Library.themes'), t('pages.Library.components'), t('pages.Library.navigation')] } : {}),
    Extensions: [t('pages.Library.marketplace'), ...(site.id ? [t('pages.Library.plugins'),t('pages.Library.integrations')] : []), ...(writer ? [t('pages.Library.ai_settings')] : [])],
    Workspace: [...(team ? [t('pages.Library.team')] : []), t('pages.Library.activity')],
  };
  const [Overview, setOverview] = useState<typeof import('./Overview').Overview | null>(null);
  useEffect(() => {
    const url = './overview.js';
    void (import.meta.env.DEV ? import('./Overview') : import(/* @vite-ignore */ url))
      .then(mod => setOverview(() => mod.Overview), () => setLoadError(true));
  }, []);
  const [Calendar, setCalendar] = useState<typeof import('./Calendar').Calendar | null>(null);
  const [calendarFailed, failCalendar] = useState(false);
  useEffect(() => {
    if (tab !== 'Calendar' || Calendar) return;
    const url = './calendar.js';
    failCalendar(false);
    void (import.meta.env.DEV ? import('./Calendar') : import(/* @vite-ignore */ url))
      .then(mod => setCalendar(() => mod.Calendar), () => failCalendar(true));
  }, [tab, Calendar]);
  const extra = ![t('pages.Library.overview'), t('pages.Library.pages'), t('pages.Library.activity'), t('pages.Library.team'), t('pages.Library.calendar'), t('pages.Library.inbox')].includes(tab);
  useEffect(() => {
    if (!extra || Workspace) return;
    const url = './workspace.js';
    setLoadError(false);
    void (import.meta.env.DEV ? import('./Workspace') : import(/* @vite-ignore */ url))
      .then(mod => setWorkspace(() => mod.Workspace), () => setLoadError(true));
  }, [extra, Workspace, tab]);
  const [page, setPage] = useState<Card>();
  const [Team, setTeam] = useState<typeof import('./Team').Team | null>(null);
  const [teamFailed, setTeamFailed] = useState(false);
  const [data, setData] = useState<Batch>();
  const [query, search] = useState('');
  const [status, filter] = useState('');
  const [offset, move] = useState(0);
  const [Templates, setTemplates] = useState<typeof import('./Templates').Templates | null>(null);
  useEffect(() => {
    if (tab !== 'Pages' || !site.id || Templates) return;
    const url = './templates.js';
    // Pages work without their group of item templates.
    void (import.meta.env.DEV ? import('./Templates') : import(/* @vite-ignore */ url)).then(mod => setTemplates(() => mod.Templates), () => {});
  }, [tab, site.id]);
  const [failed, fail] = useState(false);
  const [changes, refresh] = useState(0);
  const [compact, toggle] = useState(false);
  const [Trash, setTrash] = useState<typeof import('./Trash').Trash>();
  const [notice, say] = useState('');
  const openTrash = () => {
    say('');
    void loadTrash().then(mod => setTrash(() => mod.Trash), () => say(t('pages.Library.couldnt_open_the_trash_reload')));
  };
  useEffect(() => {
    if (tab !== 'Team' || !team || Team) return;
    const url = './team.js?v=2';
    setTeamFailed(false);
    void (import.meta.env.DEV ? import('./Team') : import(/* @vite-ignore */ url))
      .then(mod => setTeam(() => mod.Team), () => setTeamFailed(true));
  }, [tab, team, Team]);
  useEffect(() => {
    if (tab !== 'Pages') return;
    const controller = new AbortController();
    const params = new URLSearchParams({ q: query, status, offset: String(offset) });
    fail(false);
    const timer = setTimeout(() => {
      void read<Batch>('dashboard/pages?' + params, controller.signal)
        .then(result => { if (!controller.signal.aborted) setData(result); })
        .catch(() => { if (!controller.signal.aborted) fail(true); });
    }, query ? 180 : 0);
    return () => { clearTimeout(timer); controller.abort(); };
  }, [query, status, offset, tab, changes]);
  const paginate = (n: number) => { move(n); window.scrollTo(0, 0); };
  const settingsTab = Object.hasOwn(SETTINGS_TABS, tab);
  const destination = (label: string, title = tabLabel(label)) =>
    <button key={label} title={title} aria-label={tabLabel(label)}
      aria-current={tab === label || (label === 'Site settings' && settingsTab) ? 'page' : undefined}
      onClick={() => { expand(false); if (!select(label)) return; setPage(undefined); setTrash(undefined); say(''); window.scrollTo(0, 0); }}>
      {label === 'Account' ? <span class="avatar">{name[0] || 'A'}</span> :
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
          <path d={icons[label]} />
        </svg>}
      <span class="nav-label">{title}</span>
    </button>;
  return <>
    {preview && <Preview page={preview} close={() => setPreview(undefined)} />}
    <button class="rail-toggle" aria-expanded={expanded} aria-controls="site-nav" onClick={() => expand(!expanded)}>
      <span aria-hidden="true">{expanded ? '×' : '☰'}</span> {t('pages.Library.workspace')}
    </button>
    <nav id="site-nav" class="site-nav" aria-label={t('pages.Library.workspace')} onKeyDown={e => {
      if (e.key === 'Escape') { expand(false); document.querySelector<HTMLButtonElement>('.rail-toggle')?.focus(); }
    }}>
      <div class="site-id"><b>{site.name.split(/\s+/).slice(0,2).map(n => n[0]).join('').toUpperCase() || 'G'}</b>
        <strong>{site.name || t('pages.Library.gesso')}</strong>
      </div>
      {destination(t('pages.Library.overview'))}
      {site.id && can('comment') && destination(t('pages.Library.inbox'))}
      {site.id && destination(t('pages.Library.analytics'))}
      {Object.entries(groups).map(([group, labels]) => <details open key={group}>
        <summary>{GROUPS[group]}</summary>
        {labels.map(label => label === 'Media' ? <div class="nav-media" key={label}>{media}</div>
          : label === 'Collections' && tab === label ? <div class="nav-collections" key={label}>
            {destination(label)}<CollectionLinks siteId={site.id} done={() => expand(false)} />
          </div> : destination(label))}
      </details>)}
      <div class="nav-bottom">
        {site.id && destination(t('pages.Library.site_settings'), t('pages.Library.settings'))}
        {destination(t('pages.Library.account'), name || t('pages.Library.account'))}
      </div>
    </nav>
    {writer && site.id && <LeftEdits />}
    {tab === 'Overview' ? Overview ? <Overview name={name} select={select} siteId={site.id} /> :
      <p role="status">{loadError ? t('pages.Library.couldnt_load_overview_reload_to') : t('pages.Library.opening_overview')}</p> :
    tab === 'Inbox' ? can('comment') ? inbox
      : <section class="inbox"><h1>{t('pages.Library.editorial_inbox')}</h1><p class="inbox-intro">{t('pages.Library.only_people_who_can_comment')}</p></section> :
    tab === 'Calendar' ? Calendar ? <Calendar siteId={site.id} /> :
      <p role="status">{calendarFailed ? t('pages.Library.couldnt_open_the_publishing_calendar') : t('pages.Library.opening_calendar')}</p> :
    extra ? Workspace ? <Workspace writer={writer} key={tab} {...tools} tab={tab} select={select} /> :
      <p>{loadError ? t('pages.Library.couldnt_load_tools_reload_to') : t('pages.Library.loading')}</p> :
    tab === 'Activity' ? <History key={page?.id || 'all'} page={page} close={() => setPage(undefined)} /> :
      tab === 'Team' ? <>
        <h1 class="screen-title">{t('pages.Library.team')}</h1>
        {!team ? <p>{t('pages.Library.only_owners_can_manage_the')}</p> : Team ? <Team /> :
          <p>{teamFailed ? t('pages.Library.couldnt_load_team_settings') : t('pages.Library.loading_team')}</p>}
      </> : Trash ? <Trash siteId={site.id} back={() => { setTrash(undefined); refresh(n => n + 1); }} /> :
      <>
        <div class="library-head">
          <h1 class="screen-title">{t('pages.Library.pages')}</h1>
          {site.id && <button class="quiet" onClick={openTrash}>{t('pages.Library.trash')}</button>}
        </div>
        <p role="status" class="library-notice">{notice}</p>
        <div class="library-tools">
          <svg class="search-icon" aria-hidden="true" viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6">
            <circle cx="8.5" cy="8.5" r="6"/><path d="m13 13 5 5"/>
          </svg>
          <input type="search" aria-label={t('pages.Library.search_pages')} placeholder={t('pages.Library.search_pages')} maxLength={120} value={query}
            onInput={e => { search(e.currentTarget.value); move(0); }} />
          <select aria-label={t('pages.Library.publication_status')} value={status} onChange={e => { filter(e.currentTarget.value); move(0); }}>
            <option value="">{t('pages.Library.all_statuses')}</option>
            {Object.entries(states).map(([value,label]) => <option value={value} key={value}>{label}</option>)}
          </select>
          <div class="view-toggle">{[t('pages.Library.grid'),t('pages.Library.list')].map((label,i) =>
            <button key={label} aria-label={label} title={label} aria-pressed={compact === !!i} onClick={() => toggle(!!i)}>
              <svg aria-hidden="true" width="17" height="17" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.6">
                <path d={i ? 'M2 3h14M2 9h14M2 15h14' : 'M2 2h5v5H2zM11 2h5v5h-5zM2 11h5v5H2zM11 11h5v5h-5z'}/>
              </svg>
            </button>)}</div>
        </div>
        {failed ? <p role="alert">{t('pages.Library.couldnt_load_pages')} <a href="">{t('pages.Library.reload')}</a></p> : !data ? <p>{t('pages.Library.loading_pages')}</p> :
          <div class={compact ? 'page-cards as-list' : 'page-cards'}>
            {data.pages.map(p => <article class="page-card" key={p.id + p.updatedAt}>
              <a href={href(p.id)}>
                {!compact && <Thumbnail page={p} />}
                <div class="card-meta">
                  <span class={'state ' + (p.scheduledFor ? 'scheduled' : p.status)} title={p.scheduledFor ? t('pages.Library.goes_live') + readable(Date.parse(p.scheduledFor)) : undefined}>
                    {p.scheduledFor ? t('pages.Library.scheduled_2') + shortDay(p.scheduledFor) : states[p.status]}</span>
                  <strong>{p.name}</strong><small>/{p.slug}</small>
                </div>
              </a>
              <div class="card-actions">
                <time title={readable(p.updatedAt)} dateTime={new Date(p.updatedAt).toISOString()}>
                  {t('pages.Library.edited', { updatedAt: shortDay(p.updatedAt) })}
                </time>
                {p.live && <a href={p.live} target="_blank" rel="noopener" aria-label={t('pages.Library.view_live', { name: p.name })}>{t('pages.Library.view_live_2')}</a>}
                <button onClick={() => setPreview(p)}>{t('pages.Library.preview')}</button>
                <button onClick={() => { if (!select(t('pages.Library.activity'))) return; setPage(p); window.scrollTo(0, 0); }}>{t('pages.Library.history')}</button>
                {writer && <CardMenu page={p} siteId={site.id} done={() => refresh(n => n + 1)}
                  trashed={() => { say(`“${p.name}” is in the trash.`); refresh(n => n + 1); }} />}
              </div>
            </article>)}
          </div>}
        {data && !failed && !data.pages.length && <p>{query || status ? t('pages.Library.no_pages_match_these_filters') : t('pages.Library.no_pages_yet')}</p>}
        {(offset > 0 || data?.more) && <div class="pagination">
          <button class="quiet" disabled={!offset} onClick={() => paginate(offset-12)}>{t('pages.Library.previous')}</button>
          <span>{t('pages.Library.page', { value: 1 + offset/12 })}</span>
          <button class="quiet" disabled={!data?.more} onClick={() => paginate(offset+12)}>{t('pages.Library.next')}</button>
        </div>}
        {Templates && !query && !status && <Templates siteId={site.id} Thumbnail={Thumbnail} />}
      </>}
  </>;
}
