import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { MediaButton } from '../media/Trigger';
import { canEdit } from '../state/role';
import { postCreate } from './api';
import { NewPageDialog, PageActions } from './entry';
import { titleError } from './flow';
import { knowZone } from '../publish/siteZone';
import { HERE } from '../collections/zones';
import { tabOf, tabUrl } from './settingsTabs';
import { go, onRoute } from '../ui/route';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';

/** The files in `templates/`, in the order people choose from. */
export const starters = [
  { id: 'north-studio', name: 'North Studio', detail: 'Architecture or design practice: selected work, the studio, and how to get in touch.' },
  { id: 'product-launch', name: 'Product launch', detail: 'One page for a product: what it does, what it costs, and answers to the first questions.' },
  { id: 'blog', name: 'Blog', detail: 'Posts with authors and tags, each on a page of its own, and a feed for readers.' },
  { id: 'journal', name: 'Journal', detail: 'Essays and notes by one person, each on a quiet page of its own.' },
  { id: 'portfolio', name: 'Portfolio', detail: 'Selected work for one person or a small team, with pages about you and how to reach you.' },
  { id: 'changelog', name: 'Changelog', detail: 'Release notes and a short guide for software, on a dark page.' },
  { id: 'blank', name: 'Blank', detail: 'One heading. Nothing else.' },
];

/** The home page of a starter with the name typed so far. It is only a picture: the card says what it is. */
function Sample({ id, name }: { id: string; name: string }) {
  return (
    <span class="sample" aria-hidden="true">
      <iframe
        src={`/api/editor/templates/${id}/preview?name=${encodeURIComponent(name)}`}
        sandbox=""
        tabIndex={-1}
        scrolling="no"
        onLoad={(e) => e.currentTarget.classList.add('ready')}
      />
    </span>
  );
}

function FirstSite() {
  const [name, setName] = useState('');
  // The ring of the sign-in page takes the shape this name gives it.
  const [ring, setRing] = useState<typeof import('../auth/RingPanel')>();
  useEffect(() => {
    const url = './ringPanel.js';
    void (import.meta.env.DEV ? import('../auth/RingPanel') : import(/* @vite-ignore */ url)).then(setRing, () => {});
  }, []);
  const [shown, show] = useState('');
  // Every picture is drawn again, so wait for a pause in typing.
  useEffect(() => {
    const timer = setTimeout(show, 400, name.trim());
    return () => clearTimeout(timer);
  }, [name]);
  const [selected, select] = useState('north-studio');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const unsaved = useUnsaved(!!name.trim());
  const create = async (e: Event, moving = false) => {
    e.preventDefault();
    if (busy) return;
    const invalid = titleError(name);
    if (invalid) return errors.fail(fieldProblem('title', invalid.replace('Title', 'Site name')));
    setBusy(true);
    errors.clear();
    try {
      const page = await postCreate(name.trim(), '', undefined, document.cookie, fetch, globalThis.__gesso!.isNode, moving ? 'blank' : selected, undefined, HERE);
      unsaved.done();
      location.assign(moving ? tabUrl('Import') : '?page=' + encodeURIComponent(page.id));
    } catch (err) {
      errors.fail(err);
      setBusy(false);
    }
  };
  return (
    <form onSubmit={create}>
      <div class="first-site">
        <div>
          <h1>Create your first site</h1>
          <p>
            Start with a draft. You decide when to publish. Coming from WordPress or another system? Give your site a name and{' '}
            <button type="button" class="link" disabled={busy} onClick={(e) => void create(e, true)}>import your content</button>.
          </p>
          <label class="site-name">Site name
            <input required disabled={busy} value={name} placeholder="e.g. North Studio" onInput={e => setName(e.currentTarget.value)} {...errors.at('title')} />
            {errors.note('title')}
          </label>
        </div>
        <div aria-hidden="true">{ring && <ring.RingPanel code={name.trim() ? ring.ringCode(name.trim()) : undefined} />}</div>
      </div>
      <fieldset disabled={busy}>
        <legend>Choose a starting point</legend>
        <div class="starters">
          {starters.map(s => (
            <label key={s.id} class={'starter ' + s.id}>
              <input type="radio" name="starter" checked={selected === s.id} onChange={() => select(s.id)} />
              <Sample id={s.id} name={shown} />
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
    // Collections and Import have screens of their own behind the first one.
    if (next === current.current && (!['Collections', 'Import'].includes(next) || location.search === tabUrl(next))) return true;
    return go(tabUrl(next));
  }, []);
  useEffect(() => onRoute(() => setTab(tabOf(location.search))), []);
  useEffect(() => { if (tab !== 'Collections') document.title = tab + ' · gesso.'; }, [tab]);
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
      // Whatever is planned is told on the clock of the site.
      knowZone(body.sites[0]?.timeZone ?? null);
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
  const [Palette, setPalette] = useState<typeof import('../collections/Palette').Palette | null>(null);
  const [searching, search] = useState(false);
  function openSearch() {
    search(true);
    const url = './palette.js';
    void (import.meta.env.DEV ? import('../collections/Palette') : import(/* @vite-ignore */ url))
      .then(mod => setPalette(() => mod.Palette), () => {
        // Without it, the pages can still be searched.
        search(false);
        if (select('Pages')) requestAnimationFrame(() => document.querySelector<HTMLInputElement>('.library-tools input')?.focus());
      });
  }
  useEffect(() => {
    if (!Library) return;
    function keydown(e: KeyboardEvent) {
      // In a text, the same keys make a link.
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && !e.defaultPrevented && !document.querySelector('dialog[open]')) {
        e.preventDefault();
        openSearch();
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
          <button class="page-search" aria-label="Search and commands" aria-keyshortcuts="Meta+K Control+K" onClick={openSearch}>
            <svg aria-hidden="true" width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="8" cy="8" r="6"/><path d="m13 13 5 5"/></svg>
            <span>Search</span> <kbd>{/Mac|iP/.test(navigator.platform) ? '⌘ K' : 'Ctrl K'}</kbd>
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
      {searching && Palette && site && <Palette siteId={site.id} close={() => search(false)} newPage={() => setLayout('blank')} />}
      {layout && <NewPageDialog dashboard initialLayout={layout} onClose={() => setLayout('')} />}
    </div>
  );
}
