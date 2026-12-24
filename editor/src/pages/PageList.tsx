import { messageOf } from '../api/request';
import { useEffect, useRef, useState } from 'preact/hooks';
import { besideIt, stateLine, tone } from '../publish/standing';
import { FILTERS } from '../publish/filters';
import { can } from '../state/role';
import type { Standing } from '../state/types';
import { Icon, PLUS, SEARCH } from '../collections/Icon';
import { Button } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { follow } from '../ui/route';
import { readable, shortDay } from '../ui/time';
import { editorHref as href } from './activity';
import { historyUrl } from './Timeline';
import { PageFrame, Thumbnail } from './Thumbnail';
import { t } from '../words';

const CHOICES = ['live', 'changed', 'scheduled', 'draft'] as const;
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
      <button class="quiet" onClick={() => dialog.current?.close()}>{t('pages.Library.close')}</button>
    </header>
    <div class={mobile ? 'phone-preview' : ''}><PageFrame page={page} /></div>
  </dialog>;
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
      fail(cause instanceof TypeError ? t('pages.Library.couldnt_open_this_reload_and') : messageOf(cause));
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

/** Every page, and the trash behind them. */
export function PageList({ siteId, newPage }: { siteId: string; newPage: () => void }) {
  const writer = can('edit');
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
  const openTrash = () => {
    say('');
    void loadTrash().then(mod => setTrash(() => mod.Trash), () => say(t('pages.Library.couldnt_open_the_trash_reload')));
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
  return <>
    {preview && <Preview page={preview} close={() => setPreview(undefined)} />}
    <div class="library-head">
      <h1 class="screen-title">{t('pages.Library.pages')}</h1>
      <div>
        <Button variant="ghost" onClick={openTrash}>{t('pages.Library.trash')}</Button>
        {writer && <Button variant="primary" onClick={newPage}><Icon path={PLUS} /> {t('pages.home.new_page')}</Button>}
      </div>
    </div>
    <p role="status" class="library-notice">{notice}</p>
    <div class="library-tools">
      <span class="search-box"><Icon path={SEARCH} size={17} />
      <input type="search" aria-label={t('pages.Library.search_pages')} placeholder={t('pages.Library.search_pages')} maxLength={120} value={query}
        onInput={e => { search(e.currentTarget.value); move(0); }} /></span>
      <select aria-label={t('pages.Library.publication_status')} value={status} onChange={e => { filter(e.currentTarget.value); move(0); }}>
        <option value="">{FILTERS['']}</option>
        {CHOICES.map(value => <option value={value} key={value}>{FILTERS[value]}</option>)}
      </select>
      <div class="view-toggle">{[t('pages.Library.grid'),t('pages.Library.list')].map((label,i) =>
        <button key={label} aria-label={label} title={label} aria-pressed={compact === !!i} onClick={() => toggle(!!i)}>
          <svg aria-hidden="true" width="17" height="17" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.6">
            <path d={i ? 'M2 3h14M2 9h14M2 15h14' : 'M2 2h5v5H2zM11 2h5v5h-5zM2 11h5v5H2zM11 11h5v5h-5z'}/>
          </svg>
        </button>)}</div>
    </div>
    {failed ? <p role="alert">{t('pages.Library.couldnt_load_pages')} <a href="">{t('pages.Library.reload')}</a></p> : !data ? <Skeleton label={t('pages.Library.loading_pages')} /> :
      <div class={compact ? 'page-cards as-list' : 'page-cards'}>
        {data.pages.map(p => <article class="page-card" key={p.id + p.updatedAt}>
          <a href={href(p.id)}>
            {!compact && <Thumbnail page={p} />}
            <div class="card-meta">
              <span class={'state ' + tone(p.standing)}>{stateLine(p.standing)}</span>
              {besideIt(p.standing).map(label => <span class="state beside" key={label}>{label}</span>)}
              <strong>{p.name}</strong><small>/{p.slug}</small>
            </div>
          </a>
          <div class="card-actions">
            <time title={readable(p.updatedAt)} dateTime={new Date(p.updatedAt).toISOString()}>
              {t('pages.Library.edited', { updatedAt: shortDay(p.updatedAt) })}
            </time>
            {p.live && <a href={p.live} target="_blank" rel="noopener" aria-label={t('pages.Library.view_live', { name: p.name })}>{t('pages.Library.view_live_2')}</a>}
            <button onClick={() => setPreview(p)}>{t('pages.Library.preview')}</button>
            <a href={historyUrl(p.id)} onClick={follow} aria-label={`${t('pages.Library.history')}: ${p.name}`}>{t('pages.Library.history')}</a>
            {writer && <CardMenu page={p} siteId={siteId} done={() => refresh(n => n + 1)}
              trashed={() => { say(t('pages.Library.is_in_the_trash', { name: p.name })); refresh(n => n + 1); }} />}
          </div>
        </article>)}
      </div>}
    {data && !failed && !data.pages.length && (query || status ? <p>{t('pages.Library.no_pages_match_these_filters')}</p> :
      <Empty title={t('pages.Library.no_pages_yet')} action={writer && <Button variant="primary" onClick={newPage}>{t('pages.home.new_page')}</Button>} />)}
    {(offset > 0 || data?.more) && <div class="pagination">
      <button class="quiet" disabled={!offset} onClick={() => paginate(offset-12)}>{t('pages.Library.previous')}</button>
      <span>{t('pages.Library.page', { value: 1 + offset/12 })}</span>
      <button class="quiet" disabled={!data?.more} onClick={() => paginate(offset+12)}>{t('pages.Library.next')}</button>
    </div>}
  </>;
}
