import { messageOf } from '../api/message';
import { useEffect, useRef, useState } from 'preact/hooks';
import { besideIt, stateLine, tone } from '../publish/standing';
import { FILTERS } from '../publish/filters';
import { can, everywhere } from '../state/role';
import { addsPages } from './desk';
import type { Standing } from '../state/types';
import { Icon, MORE, PLUS, SEARCH } from '../collections/Icon';
import { Button, Close } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { Screen } from '../ui/Screen';
import { follow } from '../ui/route';
import { readable, shortDay } from '../ui/time';
import { editorHref as href } from './activity';
import { historyUrl } from './Timeline';
import { PageFrame, Thumbnail } from './Thumbnail';
import { t } from '../words';

const CHOICES = ['live', 'changed', 'approved', 'scheduled', 'draft'] as const;
type Card = { id: string; name: string; slug: string; standing: Standing; updatedAt: number; live: string | null };
type PageActions = typeof import('./PageAddress');
type Batch = { pages: Card[]; more: boolean };

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch('/api/editor/' + path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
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
      <Close label={t('pages.Library.close')} onClick={() => dialog.current?.close()} />
    </header>
    <div class={mobile ? 'phone-preview' : ''}><PageFrame page={page} /></div>
  </dialog>;
}

function loadTrash(): Promise<typeof import('./Trash')> {
  const url = './trash.js';
  return import.meta.env.DEV ? import('./Trash') : import(/* @vite-ignore */ url);
}

function loadSaved(): Promise<typeof import('./SavedTemplates')> {
  const url = './savedTemplates.js';
  return import.meta.env.DEV ? import('./SavedTemplates') : import(/* @vite-ignore */ url);
}

function loadMany(): Promise<typeof import('./ManyPages')> {
  const url = './manyPages.js';
  return import.meta.env.DEV ? import('./ManyPages') : import(/* @vite-ignore */ url);
}

/** Everything that can be done with a page beyond opening it. */
function CardMenu({ page, siteId, look, done, trashed, templated, fail }: {
  page: Card; siteId: string; look: () => void; done: () => void; trashed: () => void; templated: (name: string) => void; fail: (problem: string) => void;
}) {
  async function run<T>(act: () => Promise<T>, then: (made: NonNullable<T>) => void = done) {
    fail('');
    try {
      const made = await act();
      if (made) then(made);
    } catch (cause) {
      fail(cause instanceof TypeError ? t('pages.Library.couldnt_open_this_reload_and') : messageOf(cause));
    }
  }
  const actions = (): Promise<PageActions> => {
    const url = './pageAddress.js';
    return import.meta.env.DEV ? import('./PageAddress') : import(/* @vite-ignore */ url);
  };
  const ref = { id: page.id, name: page.name, slug: page.slug, siteId: siteId || undefined };
  return (
    <Menu class="g-close card-menu" aria-label={t('pages.Library.more_actions_for', { name: page.name })} label={<Icon path={MORE} size={18} />}>
      {page.live && <a href={page.live} target="_blank" rel="noopener">{t('pages.Library.view_live_2')}</a>}
      <button type="button" onClick={look}>{t('pages.Library.preview')}</button>
      <a href={historyUrl(page.id)} onClick={follow}>{t('pages.Library.history')}</a>
      {can('edit') && <>
        <hr />
        {can('design') && everywhere() && <button type="button" onClick={() => void run(async () => (await loadSaved()).saveAsTemplate(ref), templated)}>{t('pages.SavedTemplates.save_as_template')}</button>}
        <button type="button" onClick={() => void run(async () => (await actions()).renamePage(ref))}>{t('pages.Library.rename_or_change_address')}</button>
        {page.slug && everywhere() && <button type="button" onClick={() => void run(async () => (await actions()).makeHomePage(ref))}>{t('pages.Library.make_home_page')}</button>}
        <button type="button" class="danger" onClick={() => void run(async () => (await loadTrash()).moveToTrash(ref), trashed)}>{t('pages.Library.move_to_trash')}</button>
      </>}
    </Menu>
  );
}

/** Every page, and the trash behind them. */
export function PageList({ siteId, newPage }: { siteId: string; newPage: () => void }) {
  const [preview, setPreview] = useState<Card>();
  const [data, setData] = useState<Batch>();
  const [query, search] = useState('');
  const [status, filter] = useState('');
  const [offset, move] = useState(0);
  const [failed, fail] = useState(false);
  const [changes, refresh] = useState(0);
  const [compact, toggle] = useState(false);
  const [Trash, setTrash] = useState<typeof import('./Trash').Trash>();
  const [notice, say] = useState('');
  const [problem, tell] = useState('');
  const [Bar, setBar] = useState<typeof import('./ManyPages').ManyBar>();
  const [picked, pick] = useState<ReadonlySet<string>>(new Set());
  const several = (can('publish') || can('delete')) && !!siteId;
  const choose = () => {
    say('');
    void loadMany().then(mod => setBar(() => mod.ManyBar), () => tell(t('pages.Library.couldnt_open_this_reload_and')));
  };
  const stopChoosing = () => { setBar(undefined); pick(new Set()); };
  const openTrash = () => {
    say('');
    void loadTrash().then(mod => setTrash(() => mod.Trash), () => tell(t('pages.Library.couldnt_open_the_trash_reload')));
  };
  useEffect(() => {
    const controller = new AbortController();
    const params = new URLSearchParams({ q: query, status, offset: String(offset) });
    fail(false);
    const timer = setTimeout(() => {
      void read<Batch>('dashboard/pages?' + params, controller.signal)
        .then(result => { if (!controller.signal.aborted) setData(result); })
        .catch(() => { if (!controller.signal.aborted) fail(true); });
    }, query ? 180 : 0);
    return () => { clearTimeout(timer); controller.abort(); };
  }, [query, status, offset, changes]);
  const paginate = (n: number) => { move(n); window.scrollTo(0, 0); };
  if (Trash) return <Trash siteId={siteId} back={() => { setTrash(undefined); refresh(n => n + 1); }} />;
  const newOne = addsPages() && <Button variant="primary" onClick={newPage}><Icon path={PLUS} /> {t('pages.home.new_page')}</Button>;
  return <Screen actions={<><Button variant="ghost" onClick={openTrash}>{t('pages.Library.trash')}</Button>{newOne}</>}>
    {preview && <Preview page={preview} close={() => setPreview(undefined)} />}
    <p role="status" class="library-notice">{notice}</p>
    {problem && <Problem>{problem}</Problem>}
    <div class="library-tools">
      <span class="search-box"><Icon path={SEARCH} size={17} />
      <input type="search" aria-label={t('pages.Library.search_pages')} placeholder={t('pages.Library.search_pages')} maxLength={120} value={query}
        onInput={e => { search(e.currentTarget.value); move(0); }} /></span>
      <select aria-label={t('pages.Library.publication_status')} value={status} onChange={e => { filter(e.currentTarget.value); move(0); }}>
        <option value="">{FILTERS['']}</option>
        {CHOICES.map(value => <option value={value} key={value}>{FILTERS[value]}</option>)}
      </select>
      {several && !Bar && !!data && (data.pages.length > 1 || data.more || offset > 0) && <Button variant="ghost" onClick={choose}>{t('pages.Library.choose_several')}</Button>}
      <div class="view-toggle">{[t('pages.Library.grid'),t('pages.Library.list')].map((label,i) =>
        <button key={label} aria-label={label} title={label} aria-pressed={compact === !!i} onClick={() => toggle(!!i)}>
          <svg aria-hidden="true" width="17" height="17" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.6">
            <path d={i ? 'M2 3h14M2 9h14M2 15h14' : 'M2 2h5v5H2zM11 2h5v5h-5zM2 11h5v5H2zM11 11h5v5h-5z'}/>
          </svg>
        </button>)}</div>
    </div>
    {failed ? <LoadError retry={() => refresh(n => n + 1)}>{t('pages.Library.couldnt_load_pages')}</LoadError> : !data ? <Skeleton rows label={t('pages.Library.loading_pages')} /> :
      <div class={compact ? 'page-cards as-list' : 'page-cards'}>
        {data.pages.map(p => <article class={picked.has(p.id) ? 'page-card picked' : 'page-card'} key={p.id + p.updatedAt}>
          {Bar && <label class="card-pick"><input type="checkbox" aria-label={t('pages.Library.choose', { name: p.name })} checked={picked.has(p.id)} onChange={e => {
            const next = new Set(picked);
            if (e.currentTarget.checked) next.add(p.id);
            else next.delete(p.id);
            pick(next);
          }} /></label>}
          <a href={href(p.id)}>
            {!compact && <Thumbnail page={p} />}
            <span class="card-meta">
              <strong>{p.name}</strong>
              <span class="card-state">
                <span class={'state ' + tone(p.standing)}>{stateLine(p.standing)}</span>
                {besideIt(p.standing).map(label => <span class="state beside" key={label}>{label}</span>)}
              </span>
              <small>/{p.slug}</small>
              <time title={readable(p.updatedAt)} dateTime={new Date(p.updatedAt).toISOString()}>{t('pages.Library.edited', { updatedAt: shortDay(p.updatedAt) })}</time>
            </span>
          </a>
          <CardMenu page={p} siteId={siteId} look={() => setPreview(p)} done={() => refresh(n => n + 1)} fail={tell}
            templated={(name) => say(t('pages.SavedTemplates.is_a_template_now', { name }))}
            trashed={() => { say(t('pages.Library.is_in_the_trash', { name: p.name })); refresh(n => n + 1); }} />
        </article>)}
      </div>}
    {data && !failed && !data.pages.length && (query || status ? <p>{t('pages.Library.no_pages_match_these_filters')}</p> :
      everywhere() ? <Empty title={t('pages.Library.no_pages_yet')} action={newOne}>{t('pages.Library.what_a_page_is')}</Empty>
        : <Empty title={t('pages.Library.none_in_your_part')} action={newOne || undefined} />)}
    {(offset > 0 || data?.more) && <div class="pagination">
      <Button disabled={!offset} onClick={() => paginate(offset-12)}>{t('pages.Library.previous')}</Button>
      <span>{t('pages.Library.page', { value: 1 + offset/12 })}</span>
      <Button disabled={!data?.more} onClick={() => paginate(offset+12)}>{t('pages.Library.next')}</Button>
    </div>}
    {Bar && <Bar siteId={siteId} ids={[...picked]} stop={stopChoosing} done={() => { stopChoosing(); refresh(n => n + 1); }} />}
  </Screen>;
}
