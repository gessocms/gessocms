import { Button, Dialog } from '../ui/controls';
import { can } from '../state/role';
import { useEffect, useRef, useState } from 'preact/hooks';
import { forgetUnsaved, useUnsaved } from '../ui/unsaved';
import { activityLine } from './activity';
import './overview.css';

type Page = { id: string; name: string; status: string; updatedAt: number };
type Batch = { pages: Page[]; more: boolean };
type Change = { id: number; actor: string | null; kind: string; page: string; title: string; at: number; action: string; open: boolean };
type Summary = { total: number; draft: number; published: number; changed: number };
const href = (id: string, kind = 'page') => `?${kind}=` + encodeURIComponent(id);

function ago(at: number) {
  const minutes = Math.floor((Date.now() - at) / 60000);
  if (minutes < 1) return 'Just now';
  if (minutes < 60) return minutes + ' min ago';
  if (minutes < 1440) return Math.floor(minutes / 60) + ' hr ago';
  return Math.floor(minutes / 1440) === 1 ? '1 day ago' : Math.floor(minutes / 1440) + ' days ago';
}

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const response = await fetch('/api/editor/dashboard/' + path, { signal });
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
      {batch?.pages.map(p => <Button variant="ghost" key={p.id} onClick={() => open(p.id)}>{p.name}<span>{p.status}</span></Button>)}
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

export function Overview({ select, name }: { select: (tab: string) => void; name: string }) {
  const [data, setData] = useState<{ events: Change[]; drafts: Page[]; summary: Summary }>();
  const [recent, showRecent] = useState(true);
  const [error, fail] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void Promise.all([
      read<{events: Change[]}>('activity', signal),
      read<Batch>('pages?status=draft', signal),
      read<Summary>('summary', signal),
    ]).then(([activity, drafts, summary]) => {
      setData({ events: activity.events.slice(0, 6), drafts: drafts.pages.slice(0, 6), summary });
    }).catch(() => { if (!signal.aborted) fail(true); });
    return () => controller.abort();
  }, []);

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
          }) : data.drafts.map(p => <a key={p.id} class="overview-event" href={href(p.id)}>
            <span class="draft-icon">▤</span><span><b>{p.name}</b><small>Draft · edited {ago(p.updatedAt)}</small></span>→
          </a>)}
          {recent && !data.events.length && <p>No recent activity.</p>}
          {!recent && !counts.draft && <p>No drafts yet.</p>}
        </section>
        <section class="overview-card site-overview">
          <header><h2>Site overview</h2><button onClick={() => select('Pages')}>Pages ↗</button></header>
          <div class="overview-muted">Total pages</div>
          <strong class="overview-count">{counts.total}</strong>
          <progress aria-label="Published pages including pending changes" value={counts.total-counts.draft} max={counts.total || 1} />
          <div class="overview-rule" />
          <h3>Publishing status</h3>
          {([['Published', counts.published], ['Unpublished changes', counts.changed], ['Drafts', counts.draft]] as const).map(([label, count]) =>
            <div key={label} class="status-total"><span>{label}</span><b>{count}</b></div>)}
        </section>
      </div>}
  </section>;
}
