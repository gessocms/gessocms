import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { MediaButton } from '../media/Trigger';
import { canEdit } from '../state/role';
import { postCreate } from './api';
import { NewPageDialog, PageActions } from './entry';
import { titleError } from './flow';
import { knowZone } from '../publish/siteZone';
import { HERE } from '../collections/zones';
import { tabLabel, tabOf, tabUrl } from './settingsTabs';
import { go, onRoute } from '../ui/route';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { t } from '../words';

/** The files in `templates/`, in the order people choose from. */
export const starters = [
  { id: 'local-business', name: t('pages.Dashboard.local_business'), detail: t('pages.Dashboard.a_shop_a_cafe_or') },
  { id: 'north-studio', name: t('pages.Dashboard.north_studio'), detail: t('pages.Dashboard.architecture_or_design_practice_selected') },
  { id: 'product-launch', name: t('pages.Dashboard.product_launch'), detail: t('pages.Dashboard.one_page_for_a_product') },
  { id: 'blog', name: t('pages.Dashboard.blog'), detail: t('pages.Dashboard.posts_with_authors_and_tags') },
  { id: 'journal', name: t('pages.Dashboard.journal'), detail: t('pages.Dashboard.essays_and_notes_by_one') },
  { id: 'portfolio', name: t('pages.Dashboard.portfolio'), detail: t('pages.Dashboard.selected_work_for_one_person') },
  { id: 'changelog', name: t('pages.Dashboard.changelog'), detail: t('pages.Dashboard.release_notes_and_a_short') },
  { id: 'blank', name: t('pages.Dashboard.blank'), detail: t('pages.Dashboard.one_heading_nothing_else') },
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
    if (invalid) return errors.fail(fieldProblem('title', invalid.replace(t('pages.Dashboard.title'), t('pages.Dashboard.site_name'))));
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
          <h1>{t('pages.Dashboard.create_your_first_site')}</h1>
          <p>
            {t('pages.Dashboard.start_with_a_draft_you', { button: <button type="button" class="link" disabled={busy} onClick={(e) => void create(e, true)}>{t('pages.Dashboard.import_your_content')}</button> })}
          </p>
          <label class="site-name">{t('pages.Dashboard.site_name')}
            <input required disabled={busy} value={name} placeholder={t('pages.Dashboard.eg_north_studio')} onInput={e => setName(e.currentTarget.value)} {...errors.at('title')} />
            {errors.note('title')}
          </label>
        </div>
        <div aria-hidden="true">{ring && <ring.RingPanel code={name.trim() ? ring.ringCode(name.trim()) : undefined} />}</div>
      </div>
      <fieldset disabled={busy}>
        <legend>{t('pages.Dashboard.choose_a_starting_point')}</legend>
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
        <span>{t('pages.Dashboard.next_edit_your_homepage_and', { b: <b>{t('pages.Dashboard.publish')}</b> })}</span>
        <button disabled={busy} type="submit">{busy ? t('pages.Dashboard.creating') : t('pages.Dashboard.create_site')} <span aria-hidden="true">→</span></button>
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
  useEffect(() => { if (tab !== 'Collections') document.title = tabLabel(tab) + ' · gesso.'; }, [tab]);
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
    : <p role="status">{collaborationFailed ? t('pages.Dashboard.couldnt_open_the_inbox_reload') : t('pages.Dashboard.opening_inbox')}</p>;
  return (
    <div class={Library ? 'dashboard studio' + (collapsed ? ' folded' : '') : 'dashboard'}>
      <header class={firstSite ? "dash-bar onboarding" : "dash-bar"}>
        <span class="wordmark">{t('pages.Dashboard.gesso')}<i /></span>
        {Library && <>
          <button class="fold" aria-label={collapsed ? t('pages.Dashboard.expand_sidebar') : t('pages.Dashboard.collapse_sidebar')} onClick={() => collapse(!collapsed)}>{collapsed ? '›' : '‹'}</button>
          <strong class="current-section">{tabLabel(tab)}</strong>
          <button class="page-search" aria-label={t('pages.Dashboard.search_and_commands')} aria-keyshortcuts={t('pages.Dashboard.metak_controlk')} onClick={openSearch}>
            <svg aria-hidden="true" width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="8" cy="8" r="6"/><path d="m13 13 5 5"/></svg>
            <span>{t('pages.Dashboard.search')}</span> <kbd>{/Mac|iP/.test(navigator.platform) ? '⌘ K' : t('pages.Dashboard.ctrl_k')}</kbd>
          </button>
        </>}
        {collaboration && <collaboration.NotificationCenter />}
        {firstSite && <MediaButton />}
        <PageActions dashboard />
      </header>
      <main class={Library ? 'workspace' : ''}>
        {failed ? <p role="alert">{t('pages.Dashboard.couldnt_open_the_dashboard')} <a href="">{t('pages.Dashboard.reload')}</a></p>
          : firstSite ? <FirstSite /> : Library && site
            ? <Library tab={tab} select={select} name={name} media={<MediaButton />} inbox={inbox} site={site}
                rename={name => setSite({ ...site, name })} useLayout={setLayout} /> : <p role="status">{t('pages.Dashboard.opening_dashboard')}</p>}
      </main>
      {searching && Palette && site && <Palette siteId={site.id} close={() => search(false)} newPage={() => setLayout('blank')} />}
      {layout && <NewPageDialog dashboard initialLayout={layout} onClose={() => setLayout('')} />}
    </div>
  );
}
