import { Fragment } from 'preact';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { canEdit } from '../state/role';
import { postCreate } from './api';
import { NewPageDialog, PageActions } from './entry';
import { titleError } from './flow';
import { knowZone } from '../publish/siteZone';
import { HERE } from '../collections/zones';
import { languageName, SITE_LANGUAGES, spoken } from './siteLanguages';
import { tabLabel, tabOf, tabUrl } from './settingsTabs';
import { keepTyping } from '../ui/early';
import { go, onRoute } from '../ui/route';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { store, stored } from '../collections/remember';
import './dashboard.css';
import { LoadError, startAgain, Within } from '../ui/loaded';
import { t } from '../words';
import { LANGUAGE } from '../words/speak';

/** Whoever reads the editor in another language is asked for that of the site. The examples speak it where they can. */
const ASKS = LANGUAGE !== 'en';

/** The files in `templates/`, in the order people choose from. */
export const starters = [
  { id: 'local-business', name: t('pages.Dashboard.local_business'), detail: t('pages.Dashboard.a_shop_a_cafe_or') },
  { id: 'restaurant', name: t('pages.Dashboard.restaurant'), detail: t('pages.Dashboard.an_evening_place_with_its') },
  { id: 'chain', name: t('pages.Dashboard.several_shops'), detail: t('pages.Dashboard.for_a_chain') },
  { id: 'club', name: t('pages.Dashboard.club_or_association'), detail: t('pages.Dashboard.what_you_do_together_what') },
  { id: 'event', name: t('pages.Dashboard.event'), detail: t('pages.Dashboard.a_conference_festival_or_party') },
  { id: 'north-studio', name: t('pages.Dashboard.north_studio'), detail: t('pages.Dashboard.architecture_or_design_practice_selected') },
  { id: 'product-launch', name: t('pages.Dashboard.product_launch'), detail: t('pages.Dashboard.one_page_for_a_product') },
  { id: 'blog', name: t('pages.Dashboard.blog'), detail: t('pages.Dashboard.posts_with_authors_and_tags') },
  { id: 'journal', name: t('pages.Dashboard.journal'), detail: t('pages.Dashboard.essays_and_notes_by_one') },
  { id: 'portfolio', name: t('pages.Dashboard.portfolio'), detail: t('pages.Dashboard.selected_work_for_one_person') },
  { id: 'handbook', name: t('pages.Dashboard.handbook'), detail: t('pages.Dashboard.instructions_people_can_search_articles') },
  { id: 'changelog', name: t('pages.Dashboard.changelog'), detail: t('pages.Dashboard.release_notes_and_a_short') },
  { id: 'blank', name: t('pages.Dashboard.blank'), detail: t('pages.Dashboard.one_heading_nothing_else') },
];

/** What most people come for, in this order. The rest is one button away. */
const FIRST = ['local-business', 'restaurant', 'blog', 'portfolio', 'blank'];
const place = ({ id }: { id: string }) => FIRST.indexOf(id);
const first = starters.filter((s) => place(s) >= 0).sort((a, b) => place(a) - place(b));
const more = starters.filter((s) => place(s) < 0);

/** The first one, in the words of one's own trade. Nobody begins with those of another trade by accident. */
const SHOP = 'local-business', ANY = SHOP + '-other';
export const kinds = [
  { id: SHOP, name: t('pages.Dashboard.kind_flowers') },
  { id: SHOP + '-hair', name: t('pages.Dashboard.kind_hair') },
  { id: SHOP + '-food', name: t('pages.Dashboard.kind_food') },
  { id: SHOP + '-repairs', name: t('pages.Dashboard.kind_repairs') },
  { id: ANY, name: t('pages.Dashboard.kind_other') },
];

/** The home page of a starter with the name typed so far. It is only a picture: the card says what it is. */
function Sample({ id, name, lang }: { id: string; name: string; lang: string }) {
  return (
    <span class="sample" aria-hidden="true">
      <iframe
        src={`/api/editor/templates/${id}/preview?name=${encodeURIComponent(name)}${ASKS ? `&lang=${lang}` : ''}`}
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
  // The brush of the sign-in page takes the shape this name gives it.
  const [brush, setBrush] = useState<typeof import('../auth/BrushPanel')>();
  useEffect(() => {
    const url = './brushPanel.js';
    void (import.meta.env.DEV ? import('../auth/BrushPanel') : import(/* @vite-ignore */ url)).then(setBrush, () => {});
  }, []);
  const [shown, show] = useState('');
  // Every picture is drawn again, so wait for a pause in typing.
  useEffect(() => {
    const timer = setTimeout(show, 400, name.trim());
    return () => clearTimeout(timer);
  }, [name]);
  const [selected, select] = useState(first[0].id);
  const [trade, setTrade] = useState('');
  const [lang, setLang] = useState<string>(LANGUAGE);
  const kindOf = (id: string) => (id === SHOP ? trade || ANY : id);
  const [all, showAll] = useState(false);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const unsaved = useUnsaved(!!name.trim());
  const create = async (e: Event, moving = false) => {
    e.preventDefault();
    if (busy) return;
    if (titleError(name)) return errors.fail(fieldProblem('title', name.trim() ? t('pages.Dashboard.name_wrong') : t('pages.Dashboard.name_missing')));
    if (!moving && selected === SHOP && !trade) return errors.fail(fieldProblem('kind', t('pages.Dashboard.kind_missing')));
    setBusy(true);
    errors.clear();
    try {
      await postCreate(name.trim(), '', undefined, document.cookie, fetch, globalThis.__gesso!.isNode, moving ? 'blank' : kindOf(selected), undefined, HERE, ASKS ? lang : undefined);
      unsaved.done();
      location.assign(tabUrl(moving ? 'Import' : 'Overview'));
    } catch (err) {
      errors.fail(err);
      setBusy(false);
    }
  };
  // The button that shows more is gone then, and with it the place of the keyboard.
  const starters = useRef<HTMLDivElement>(null);
  useEffect(() => { if (all) starters.current!.querySelectorAll<HTMLElement>('.starter input')[first.length]?.focus(); }, [all]);
  /** The question about a shop stands below the pictures, where many screens end. */
  const asked = useRef<HTMLFieldSetElement>(null);
  const open = selected === SHOP && !trade;
  const choose = (id: string) => {
    select(id);
    if (id === SHOP) requestAnimationFrame(() => asked.current?.scrollIntoView({ block: 'nearest' }));
  };
  return (
    <form onSubmit={create} noValidate>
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
          {ASKS && <>
            <label class="site-name">{t('pages.Dashboard.site_language')}
              <select disabled={busy} value={lang} aria-describedby={spoken(lang) ? undefined : 'examples-in'} onChange={(e) => setLang(e.currentTarget.value)}>
                {SITE_LANGUAGES.map((tag) => <option key={tag} value={tag}>{languageName(tag)}</option>)}
              </select>
            </label>
            {!spoken(lang) && <small id="examples-in">{t('pages.Dashboard.examples_in_english')}</small>}
          </>}
        </div>
        <div aria-hidden="true">{brush && <brush.BrushPanel code={name.trim() ? brush.brushCode(name.trim()) : undefined} />}</div>
      </div>
      <fieldset disabled={busy}>
        <legend>{t('pages.Dashboard.choose_a_starting_point')}</legend>
        <div class="starters" ref={starters}>
          {[...first, ...(all ? more : [])].map(s => (
            <Fragment key={s.id}>
              <label class={'starter ' + s.id}>
                <input type="radio" name="starter" checked={selected === s.id} onChange={() => choose(s.id)} />
                <Sample id={kindOf(s.id)} name={shown} lang={lang} />
                <strong>{s.name}</strong>
                <small>{s.detail}</small>
              </label>
              {s.id === SHOP && selected === SHOP && (
                <fieldset class="starter-kind" ref={asked}>
                  <legend>{t('pages.Dashboard.kind')}</legend>
                  <p id="kind-hint">{t('pages.Dashboard.kind_hint')}</p>
                  <div class="kinds">
                    {kinds.map(({ id, name }, at) => (
                      <label key={id}><input type="radio" name="kind" checked={trade === id} onChange={() => { setTrade(id); errors.clear(); }} {...(at ? {} : errors.at('kind', 'kind-hint'))} /> {name}</label>
                    ))}
                  </div>
                  {errors.note('kind')}
                </fieldset>
              )}
            </Fragment>
          ))}
        </div>
        {!all && more.length > 0 && <button type="button" class="link" onClick={() => showAll(true)}>{t('pages.Dashboard.more_starters')}</button>}
      </fieldset>
      {errors.rest()}
      <footer>
        <span>{t('pages.Dashboard.nobody_sees_it_yet')} {open && <button type="button" class="link" onClick={() => asked.current!.querySelector('input')!.focus()}>{t('pages.Dashboard.still_open')}</button>}</span>
        <button disabled={busy} type="submit">{busy ? t('pages.Dashboard.creating') : t('pages.Dashboard.create_site')} <span aria-hidden="true">→</span></button>
      </footer>
    </form>
  );
}

type Site = { id: string; name: string; domain?: string; timeZone?: string | null };

/** The site and the name of the last visit. The frame stands there with them until the server has answered. */
const FRAME = 'gesso:frame';
type Frame = { user: string; name: string; site: Site };
function lastFrame(): Frame | undefined {
  const last = stored(FRAME) as Frame | null;
  return last?.user && last.user === globalThis.__gesso?.user && last.site?.name ? last : undefined;
}

export function Dashboard() {
  const [Library, setLibrary] = useState<typeof import('./Library').Library | null>(null);
  const [last] = useState(lastFrame);
  const [site, setSite] = useState(last?.site);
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
  // Posts and their lists have names of their own.
  useEffect(() => { if (!['Collections', 'More'].includes(tab)) document.title = tabLabel(tab) + ' · gesso.'; }, [tab]);
  const [name, setName] = useState(last?.name ?? '');
  const [layout, setLayout] = useState('');
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const url = './library.js';
    const frame = async () => {
      const mod = import.meta.env.DEV ? await import('./Library') : await import(/* @vite-ignore */ url);
      setLibrary(() => mod.Library);
    };
    if (last) {
      knowZone(last.site.timeZone ?? null);
      // Asked for again below.
      frame().catch(() => {});
    }
    void fetch('/api/auth/account').then(res => res.json()).then(user => {
      if (typeof user.displayName === 'string') setName(user.displayName.trim().split(/\s+/)[0]);
    }).catch(() => {});
    void fetch('/api/editor/sites').then(async res => {
      if (!res.ok) throw new Error();
      const body = await res.json();
      if (!Array.isArray(body.sites)) throw new Error();
      const first: Site | undefined = body.sites[0];
      // Whatever is planned is told on the clock of the site.
      knowZone(first?.timeZone ?? null);
      if (first?.name || !canEdit()) await frame();
      setSite(first ?? { id: '', name: '' });
    }).catch(() => (setSite(undefined), setFailed(true)));
  }, []);
  useEffect(() => {
    const user = globalThis.__gesso?.user;
    if (user && Library && site?.name && name) store(FRAME, { user, name, site });
  }, [Library, name, site]);
  const [Palette, setPalette] = useState<typeof import('../collections/Palette').Palette | null>(null);
  const [searching, search] = useState(false);
  const typed = useRef<() => string>(undefined);
  function openSearch() {
    if (!Palette) typed.current ??= keepTyping();
    search(true);
    const url = './palette.js';
    void (import.meta.env.DEV ? import('../collections/Palette') : import(/* @vite-ignore */ url))
      .then(mod => setPalette(() => mod.Palette), () => {
        // Without it, the pages can still be searched.
        typed.current?.();
        typed.current = undefined;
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
  // Until then the page that brought this says that Gesso opens.
  const ready = Library && !firstSite;
  if (!(ready && site) && !failed && !firstSite) return null;
  const broken = <LoadError retry={startAgain}>{t('pages.Dashboard.did_not_open', { name: tabLabel(tab) })}</LoadError>;
  return (
    <div class={ready ? 'dashboard studio' : 'dashboard'}><Within at={tab} instead={<main class="workspace">{broken}</main>}>
      {ready && site ? (
        <Library key={site.id} select={select} name={name} search={openSearch} site={site} rename={name => setSite({ ...site, name })} useLayout={setLayout} />
      ) : <>
        <header class="dash-bar onboarding">
          <span class="wordmark">{t('pages.Dashboard.gesso')}<i /></span>
          {firstSite && <PageActions dashboard />}
        </header>
        <main>
          {failed ? broken : <FirstSite />}
        </main>
      </>}
      {searching && Palette && site && <Palette siteId={site.id} close={() => search(false)} typed={() => {
        const text = typed.current?.() ?? '';
        typed.current = undefined;
        return text;
      }} newPage={() => setLayout('blank')} />}
      {layout && <NewPageDialog dashboard siteId={site?.id} initialLayout={layout} onClose={() => setLayout('')} />}
    </Within></div>
  );
}
