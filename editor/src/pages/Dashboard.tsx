import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { MediaButton } from '../media/Trigger';
import { canEdit } from '../state/role';
import { postCreate } from './api';
import { NewPageDialog, PageActions } from './entry';
import { titleError } from './flow';
import { tabOf, tabUrl } from './settingsTabs';
import { onBack } from '../ui/back';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { mayLeave, useUnsaved } from '../ui/unsaved';

const starters = [
  { id: 'north-studio', name: 'North Studio', detail: 'Editorial studio landing: quiet materials, clear type, a small journal of work.' },
  { id: 'product-launch', name: 'Product Launch', detail: 'A crisp SaaS page with hero, features, pricing, and FAQ.' },
  { id: 'journal', name: 'Editorial Journal', detail: 'Typography-first publication home with a Posts collection.' },
  { id: 'portfolio', name: 'Personal Portfolio', detail: 'Restrained work showcase and a booking embed.' },
  { id: 'changelog', name: 'Changelog & Docs', detail: 'Product updates plus a clean documentation starter.' },
  { id: 'blank', name: 'Blank page', detail: 'Just a heading. Build the rest your way.' },
];

function FirstSite() {
  const [name, setName] = useState('');
  const [selected, select] = useState('north-studio');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const unsaved = useUnsaved(!!name.trim());
  const create = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    const invalid = titleError(name);
    if (invalid) return errors.fail(fieldProblem('title', invalid.replace('Title', 'Site name')));
    setBusy(true);
    errors.clear();
    try {
      const page = await postCreate(name.trim(), '', undefined, document.cookie, fetch, globalThis.__gesso!.isNode, selected);
      unsaved.done();
      location.assign('?page=' + encodeURIComponent(page.id));
    } catch (err) {
      errors.fail(err);
      setBusy(false);
    }
  };
  return (
    <form onSubmit={create}>
      <h1>Create your first site</h1>
      <p>Start with a draft. You decide when to publish.</p>
      <label class="site-name">Site name
        <input required disabled={busy} value={name} placeholder="e.g. North Studio" onInput={e => setName(e.currentTarget.value)} {...errors.at('title')} />
        {errors.note('title')}
      </label>
      <fieldset disabled={busy}>
        <legend>Choose a starting point</legend>
        <div class="starters">
          {starters.map(s => (
            <label key={s.id} class={'starter ' + s.id}>
              <input type="radio" name="starter" checked={selected === s.id} onChange={() => select(s.id)} />
              <span class="sample" aria-hidden="true">
                <span><b>{name.trim() || 'North Studio'}</b><i /><i /><i /></span>
              </span>
              <strong>{s.name}</strong>
              <small>{s.detail}</small>
            </label>
          ))}
        </div>
      </fieldset>
      {errors.rest()}
      <footer>
        <span>Next, edit your homepage and choose <b>Publish</b> when it’s ready.</span>
        <button disabled={busy} type="submit">{busy ? 'Creating…' : 'Create site'} <span aria-hidden="true">→</span></button>
      </footer>
    </form>
  );
}

export function Dashboard() {
  const [Library, setLibrary] = useState<typeof import('./Library').Library | null>(null);
  const [collaborationFailed, failCollaboration] = useState(false);
  const [collaboration, setCollaboration] = useState<typeof import('./Inbox')>();
  const [site, setSite] = useState<{ id: string; name: string; domain?: string }>();
  const [tab, setTab] = useState(() => tabOf(location.search));
  const current = useRef(tab);
  current.current = tab;
  // One function for good: panels reload their data when it changes.
  const select = useCallback((next: string) => {
    if (next === current.current) return true;
    if (!mayLeave()) return false;
    history.pushState(null, '', tabUrl(next));
    setTab(next);
    return true;
  }, []);
  useEffect(() => onBack(() => setTab(tabOf(location.search))), []);
  useEffect(() => { document.title = tab + ' · gesso.'; }, [tab]);
  const [name, setName] = useState('');
  const [collapsed, collapse] = useState(false);
  const [layout, setLayout] = useState('');
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const url = './library.js?v=6';
    void fetch('/api/auth/account').then(res => res.json()).then(user => {
      if (typeof user.displayName === 'string') setName(user.displayName.trim().split(/\s+/)[0]);
    }).catch(() => {});
    void fetch('/api/editor/sites').then(async res => {
      if (!res.ok) throw new Error();
      const body = await res.json();
      if (!Array.isArray(body.sites)) throw new Error();
      const name = body.sites[0]?.name ?? '';
      if (name || !canEdit()) {
        const mod = import.meta.env.DEV ? await import('./Library') : await import(/* @vite-ignore */ url);
        setLibrary(() => mod.Library);
      }
      setSite(body.sites[0] ?? { id: '', name: '' });
    }).catch(() => setFailed(true));
  }, []);
  useEffect(() => {
    if (!site?.id) return;
    const url = './inbox.js';
    void (import.meta.env.DEV ? import('./Inbox') : import(/* @vite-ignore */ url))
      .then(setCollaboration, () => failCollaboration(true));
  }, [site?.id]);
  function findPages() {
    if (!select('Pages')) return;
    requestAnimationFrame(() => document.querySelector<HTMLInputElement>('.library-tools input')?.focus());
  }
  useEffect(() => {
    if (!Library) return;
    function keydown(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && !document.querySelector('dialog[open]')) {
        e.preventDefault();
        findPages();
      }
    }
    window.addEventListener('keydown', keydown);
    return () => window.removeEventListener('keydown', keydown);
  }, [Library]);
  const firstSite = site?.name === '' && canEdit();
  const inbox = collaboration && site
    ? <collaboration.Inbox key={site.id} siteId={site.id} />
    : <p role="status">{collaborationFailed ? 'Couldn’t open the inbox. Reload to try again.' : 'Opening inbox…'}</p>;
  return (
    <div class={Library ? 'dashboard studio' + (collapsed ? ' folded' : '') : 'dashboard'}>
      <header class={firstSite ? "dash-bar onboarding" : "dash-bar"}>
        <span class="wordmark">gesso<i /></span>
        {Library && <>
          <button class="fold" aria-label={collapsed ? 'Expand sidebar' : 'Collapse sidebar'} onClick={() => collapse(!collapsed)}>{collapsed ? '›' : '‹'}</button>
          <strong class="current-section">{tab}</strong>
          <button class="page-search" onClick={findPages}>
            <svg aria-hidden="true" width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="8" cy="8" r="6"/><path d="m13 13 5 5"/></svg>
            Search pages <kbd>⌘ K</kbd>
          </button>
        </>}
        {collaboration && <collaboration.NotificationCenter />}
        {firstSite && <MediaButton />}
        <PageActions dashboard />
      </header>
      <main class={Library ? 'workspace' : ''}>
        {failed ? <p role="alert">Couldn’t open the dashboard. <a href="">Reload</a></p>
          : firstSite ? <FirstSite /> : Library && site
            ? <Library tab={tab} select={select} name={name} media={<MediaButton />} inbox={inbox} site={site}
                rename={name => setSite({ ...site, name })} useLayout={setLayout} /> : <p role="status">Opening dashboard…</p>}
      </main>
      {layout && <NewPageDialog dashboard initialLayout={layout} onClose={() => setLayout('')} />}
    </div>
  );
}
