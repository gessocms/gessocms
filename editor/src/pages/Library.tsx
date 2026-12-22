import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';

const states = { draft: 'Draft', published: 'Published', changed: 'Unpublished changes' };
type Card = { id: string; name: string; slug: string; status: keyof typeof states; updatedAt: number; live: string | null };
type Batch = { pages: Card[]; more: boolean };
const events = {
  'page.create': 'created', 'page.publish': 'published', 'page.unpublish': 'unpublished',
  change_keep: 'edited', change_undo: 'undid an edit on', version_save: 'saved a version of',
  version_restore: 'restored a version of', version_delete: 'deleted a version of',
};
type Change = { id: number; actor: string | null; page: string; title: string; at: number; action: keyof typeof events };
const when = (time: number) => new Date(time).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const href = (id: string) => '?page=' + encodeURIComponent(id);

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch('/api/editor/' + path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
}

// Only mount a sandbox while the card is near the viewport. The same static
// document as the editor receives the tree as data, never as HTML.
function Thumbnail({ page, large = false }: { page: Card; large?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [visible, show] = useState(false);
  const [source, setSource] = useState<{ html: string; root: unknown }>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => show(entry.isIntersecting), { rootMargin: '100px' });
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (!visible || source) return;
    const controller = new AbortController();
    const url = './frame.js';
    void Promise.all([
      import.meta.env.DEV ? import('../canvas/frame') : import(/* @vite-ignore */ url),
      read<{root: unknown}>('pages/' + encodeURIComponent(page.id), controller.signal),
    ]).then(([mod, data]) => {
      if (!controller.signal.aborted) setSource({ html: mod.FRAME_SRCDOC, root: data.root });
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [visible, source, page.id]);
  return <div class={large ? 'draft-frame' : 'thumbnail'} ref={box} aria-hidden={!large}>
    {visible && source ? <iframe title={large ? 'Draft preview' : 'Draft thumbnail'} sandbox="allow-scripts" tabIndex={large ? 0 : -1}
      referrerpolicy="no-referrer" srcDoc={source.html} onLoad={e => {
        e.currentTarget.contentWindow?.postMessage({ type: 'gesso:tree', tree: source.root, editable: false, preview: true }, '*');
      }} /> : failed ? 'Preview unavailable' : null}
  </div>;
}

function Preview({ page, close }: { page: Card; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [mobile, setMobile] = useState(false);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return <dialog class="draft-preview" aria-label="Draft preview" ref={dialog} onClose={close}>
    <header>
      <strong>{page.name}</strong>
      <div class="view-toggle">
        <button aria-pressed={!mobile} onClick={() => setMobile(false)}>Desktop</button>
        <button aria-pressed={mobile} onClick={() => setMobile(true)}>Phone</button>
      </div>
      <button class="quiet" onClick={() => dialog.current?.close()}>Close</button>
    </header>
    <div class={mobile ? 'phone-preview' : ''}><Thumbnail page={page} large /></div>
  </dialog>;
}

function History({ page, close }: { page?: Card; close: () => void }) {
  const [rows, setRows] = useState<Change[]>([]);
  const [before, setBefore] = useState('');
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(true);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    const params = new URLSearchParams();
    if (page) params.set('page', page.id);
    if (before) params.set('before', before);
    setBusy(true);
    void read<{events: Change[]; more: boolean}>('dashboard/activity?' + params, controller.signal).then(data => {
      if (controller.signal.aborted) return;
      setRows(old => old.concat(data.events));
      setMore(data.more);
      setBusy(false);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [before, page]);
  return <section class="timeline">
    {page && <button class="quiet" onClick={close}>← All activity</button>}
    <h2>{page ? page.name + ' · Edit history' : 'Recent activity'}</h2>
    {rows.map(row => <div key={row.id} class="event-row">
      <span class="initial" aria-hidden="true">{Array.from(row.actor || 'G')[0]}</span>
      <span><strong>{row.actor || 'Former member'}</strong> {events[row.action]} <a href={href(row.page)}>{row.title}</a></span>
      <time>{when(row.at)}</time>
    </div>)}
    {!rows.length && !busy && <p>No page activity yet.</p>}
    {failed ? <p role="alert">Couldn’t load history. <a href="">Reload</a></p> : busy ? <p>Loading history…</p> :
      more && <button class="quiet" onClick={() => setBefore(String(rows[rows.length - 1].id))}>Older activity</button>}
  </section>;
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

export type SiteTools = {
  site: { name: string; id: string; domain?: string };
  rename: (name: string) => void;
  useLayout: (layout: string) => void;
};

export function Library({ media, inbox, tab, select, name, ...tools }: SiteTools & {
  media: ComponentChildren; inbox: ComponentChildren; tab: string; select: (tab: string) => void; name: string;
}) {
  const { site } = tools;
  const [expanded, expand] = useState(false);
  const [Workspace, setWorkspace] = useState<typeof import('./Workspace').Workspace | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [preview, setPreview] = useState<Card>();
  const owner = globalThis.__gesso?.role === 'owner';
  const writer = owner || globalThis.__gesso?.role === 'editor';
  const groups = {
    Content: ['Pages', ...(site.id ? ['Collections', 'Calendar'] : []), 'Media', ...(site.id ? ['Forms'] : [])],
    ...(site.id ? { Appearance: ['Themes', 'Components', 'Navigation'] } : {}),
    Extensions: ['Marketplace', ...(site.id ? ['Plugins','Integrations'] : []), ...(writer ? ['AI settings'] : [])],
    Workspace: [...(owner ? ['Team'] : []), 'Activity'],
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
  const extra = !['Overview', 'Pages', 'Activity', 'Team', 'Calendar', 'Inbox'].includes(tab);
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
  const [failed, fail] = useState(false);
  const [compact, toggle] = useState(false);
  useEffect(() => {
    if (tab !== 'Team' || !owner || Team) return;
    const url = './team.js?v=2';
    setTeamFailed(false);
    void (import.meta.env.DEV ? import('./Team') : import(/* @vite-ignore */ url))
      .then(mod => setTeam(() => mod.Team), () => setTeamFailed(true));
  }, [tab, owner, Team]);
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
  }, [query, status, offset, tab]);
  const paginate = (n: number) => { move(n); window.scrollTo(0, 0); };
  const settingsTab = tab === 'Site settings' || tab === 'Webhooks' || tab === 'Backups';
  const destination = (label: string, title = label) =>
    <button key={label} title={title} aria-label={label}
      aria-current={tab === label || (label === 'Site settings' && settingsTab) ? 'page' : undefined}
      onClick={() => { expand(false); setPage(undefined); select(label); window.scrollTo(0, 0); }}>
      {label === 'Account' ? <span class="avatar">{name[0] || 'A'}</span> :
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
          <path d={icons[label]} />
        </svg>}
      <span class="nav-label">{title}</span>
    </button>;
  return <>
    {preview && <Preview page={preview} close={() => setPreview(undefined)} />}
    <button class="rail-toggle" aria-expanded={expanded} aria-controls="site-nav" onClick={() => expand(!expanded)}>
      <span aria-hidden="true">{expanded ? '×' : '☰'}</span> Workspace
    </button>
    <nav id="site-nav" class="site-nav" aria-label="Workspace" onKeyDown={e => {
      if (e.key === 'Escape') { expand(false); document.querySelector<HTMLButtonElement>('.rail-toggle')?.focus(); }
    }}>
      <div class="site-id"><b>{site.name.split(/\s+/).slice(0,2).map(n => n[0]).join('').toUpperCase() || 'G'}</b>
        <strong>{site.name || 'Gesso'}</strong>
      </div>
      {destination('Overview')}
      {site.id && writer && destination('Inbox')}
      {site.id && destination('Analytics')}
      {Object.entries(groups).map(([group, labels]) => <details open key={group}>
        <summary>{group}</summary>
        {labels.map(label => label === 'Media' ? <div class="nav-media" key={label}>{media}</div> : destination(label))}
      </details>)}
      <div class="nav-bottom">
        {site.id && destination('Site settings', 'Settings')}
        {destination('Account', name || 'Account')}
      </div>
    </nav>
    {tab === 'Overview' ? Overview ? <Overview name={name} select={select} /> :
      <p role="status">{loadError ? 'Couldn’t load overview. Reload to try again.' : 'Opening overview…'}</p> :
    tab === 'Inbox' ? inbox :
    tab === 'Calendar' ? Calendar ? <Calendar siteId={site.id} /> :
      <p role="status">{calendarFailed ? 'Couldn’t open the publishing calendar.' : 'Opening calendar…'}</p> :
    extra ? Workspace ? <Workspace writer={writer} key={tab} {...tools} tab={tab} select={select} /> :
      <p>{loadError ? 'Couldn’t load tools. Reload to try again.' : 'Loading…'}</p> :
    tab === 'Activity' ? <History key={page?.id || 'all'} page={page} close={() => setPage(undefined)} /> :
      tab === 'Team' && owner ? Team ? <Team /> : <p>{teamFailed ? 'Couldn’t load team settings.' : 'Loading team…'}</p> :
      <>
        <div class="library-tools">
          <svg class="search-icon" aria-hidden="true" viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6">
            <circle cx="8.5" cy="8.5" r="6"/><path d="m13 13 5 5"/>
          </svg>
          <input type="search" aria-label="Search pages" placeholder="Search pages" maxLength={120} value={query}
            onInput={e => { search(e.currentTarget.value); move(0); }} />
          <select aria-label="Publication status" value={status} onChange={e => { filter(e.currentTarget.value); move(0); }}>
            <option value="">All statuses</option>
            {Object.entries(states).map(([value,label]) => <option value={value} key={value}>{label}</option>)}
          </select>
          <div class="view-toggle">{['Grid','List'].map((label,i) =>
            <button key={label} aria-label={label} title={label} aria-pressed={compact === !!i} onClick={() => toggle(!!i)}>
              <svg aria-hidden="true" width="17" height="17" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.6">
                <path d={i ? 'M2 3h14M2 9h14M2 15h14' : 'M2 2h5v5H2zM11 2h5v5h-5zM2 11h5v5H2zM11 11h5v5h-5z'}/>
              </svg>
            </button>)}</div>
        </div>
        {failed ? <p role="alert">Couldn’t load pages. <a href="">Reload</a></p> : !data ? <p>Loading pages…</p> :
          <div class={compact ? 'page-cards as-list' : 'page-cards'}>
            {data.pages.map(p => <article class="page-card" key={p.id + p.updatedAt}>
              <a href={href(p.id)}>
                {!compact && <Thumbnail page={p} />}
                <div class="card-meta">
                  <span class={'state ' + p.status}>{states[p.status]}</span>
                  <strong>{p.name}</strong><small>/{p.slug}</small>
                </div>
              </a>
              <div class="card-actions">
                <time title={when(p.updatedAt)} dateTime={new Date(p.updatedAt).toISOString()}>
                  Edited {new Date(p.updatedAt).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}
                </time>
                {p.live && <a href={p.live} target="_blank" rel="noopener" aria-label={`View ${p.name} live`}>View live</a>}
                <button onClick={() => setPreview(p)}>Preview</button>
                <button onClick={() => { setPage(p); select('Activity'); window.scrollTo(0, 0); }}>History</button>
              </div>
            </article>)}
          </div>}
        {data && !failed && !data.pages.length && <p>{query || status ? 'No pages match these filters.' : 'No pages yet.'}</p>}
        {(offset > 0 || data?.more) && <div class="pagination">
          <button class="quiet" disabled={!offset} onClick={() => paginate(offset-12)}>Previous</button>
          <span>Page {1 + offset/12}</span>
          <button class="quiet" disabled={!data?.more} onClick={() => paginate(offset+12)}>Next</button>
        </div>}
      </>}
  </>;
}
