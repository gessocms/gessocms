import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { anchorOf, type Anchor } from '../panels/design/anchor';
import { knownCollections, loadCollections } from '../panels/design/collections';
import { host } from '../panels/design/host';
import { useBuildMode } from '../pages/mode';
import { can } from '../state/role';
import { loadUses, type PartUse } from '../parts/uses';
import { Popover } from '../panels/design/Popover';
import type { Trial } from './bound';
import './template-bar.css';
import { t } from '../words';

type Item = { id: string; title: string; slug: string; state: 'draft' | 'published' | 'changed' | 'trashed' };
type Batch = { items: Item[]; next: string | null };

const VALUES: { value: Trial['values']; label: string; title: string }[] = [
  { value: undefined, label: t('canvas.TemplateBar.real'), title: t('canvas.TemplateBar.the_values_of_this_item') },
  { value: 'long', label: t('canvas.TemplateBar.long'), title: t('canvas.TemplateBar.every_value_much_longer_than') },
  { value: 'short', label: t('canvas.TemplateBar.short'), title: t('canvas.TemplateBar.every_value_as_short_as') },
  { value: 'empty', label: t('canvas.TemplateBar.empty'), title: t('canvas.TemplateBar.nothing_but_what_an_item') },
];
const nameOf = (item: { title: string; slug: string }) => item.title || item.slug || t('canvas.TemplateBar.untitled');

/** Which item an item template is shown with, and how full its fields are. */
export function TemplateBar() {
  const { store, useDoc } = host();
  const page = useDoc((s) => s.page);
  const sample = useDoc((s) => s.bound?.item);
  const asked = useDoc((s) => !!s.bound);
  const trial = useDoc((s) => s.trial) ?? {};
  const [all, setAll] = useState(() => knownCollections(page?.siteId));
  const [open, setOpen] = useState<Anchor | null>(null);
  const [list, setList] = useState<Batch | null>(null);
  const collection = all?.find((c) => c.id === page?.collectionId);
  const siteId = page?.siteId ?? '';

  useEffect(() => {
    let live = true;
    loadCollections(siteId).then((next) => live && setAll(next), () => {});
    return () => {
      live = false;
    };
  }, [siteId]);
  const slug = collection?.slug;
  useEffect(() => {
    if (!slug) return;
    const wait = new AbortController();
    readItems(siteId, slug, '', null, wait.signal).then(setList, () => {});
    return () => wait.abort();
  }, [slug]);

  const show = (item: string) => store.set({ trial: { ...trial, item } });
  const at = list?.items.findIndex((item) => item.id === sample?.id) ?? -1;
  const step = async (by: number) => {
    if (!list || !slug) return;
    let { items } = list;
    if (at + by >= items.length && list.next) {
      const more = await readItems(siteId, slug, '', list.next).catch(() => null);
      if (!more) return;
      items = [...items, ...more.items];
      setList({ items, next: more.next });
    }
    const next = items[at < 0 ? 0 : at + by];
    if (next) show(next.id);
  };
  const one = collection?.singular.toLowerCase() ?? t('collections.model.item');
  return (
    <div class="sample-bar" role="toolbar" aria-label={t('canvas.TemplateBar.preview_of_the_page', { one })}>
      {!sample && asked ? (
        <p>{t('canvas.TemplateBar.there_is_no_yet_to', { one, a: <a href="?tab=Collections" onClick={leave}>{t('canvas.TemplateBar.write_one')}</a> })}</p>
      ) : (
        <>
          <span class="sample-label">{t('canvas.TemplateBar.shown_with')}</span>
          <span class="sample-item">
            <button type="button" aria-label={t('canvas.TemplateBar.previous', { one })} disabled={at < 1} onClick={() => void step(-1)}>‹</button>
            <button type="button" class="sample-name" aria-haspopup="dialog" aria-label={t('canvas.TemplateBar.choose_the_to_show_now', { one, value: sample ? nameOf(sample) : t('canvas.TemplateBar.loading') }) + (sample && !sample.live ? `, ${t('canvas.TemplateBar.draft')}` : '')} disabled={!slug}
              onClick={(e) => setOpen(anchorOf(e.currentTarget))}>
              <span>{sample ? nameOf(sample) : t('canvas.TemplateBar.loading_2')}</span>
              {sample && !sample.live && <small>{t('canvas.TemplateBar.draft')}</small>}
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m2 3.5 3 3 3-3" /></svg>
            </button>
            <button type="button" aria-label={t('canvas.TemplateBar.next', { one })} disabled={!list || (at === list.items.length - 1 && !list.next)} onClick={() => void step(1)}>›</button>
          </span>
          {sample && <a class="sample-edit" href={'?item=' + encodeURIComponent(sample.id)} onClick={leave}>{t('canvas.TemplateBar.edit', { one })}</a>}
          <span class="sample-values" role="group" aria-label={t('canvas.TemplateBar.length_of_the_values')}>
            {VALUES.map(({ value, label, title }) => (
              <button type="button" key={label} title={title} aria-pressed={trial.values === value} onClick={() => store.set({ trial: { ...trial, values: value } })}>{label}</button>
            ))}
          </span>
        </>
      )}
      {open && slug && (
        <Chooser siteId={siteId} slug={slug} one={one} anchor={open} current={sample?.id} first={list}
          choose={(id) => { show(id); setOpen(null); }} close={() => setOpen(null)} />
      )}
    </div>
  );
}

function loadMaking(): Promise<typeof import('../parts/Making')> {
  const url = './partLooks.js';
  return import.meta.env.DEV ? import('../parts/Making') : import(/* @vite-ignore */ url);
}
/** The looks of a shared part belong to its design. */
function Looks() {
  const [part, set] = useState<Awaited<ReturnType<typeof loadMaking>>>();
  useEffect(() => void loadMaking().then(set, () => {}), []);
  return part ? <part.Looks /> : null;
}

/** Above a shared part: what an edit reaches. */
export function PartBar() {
  const page = host().useDoc((s) => s.page);
  const build = useBuildMode();
  const [uses, setUses] = useState<PartUse[] | null>(null);
  const [failed, setFailed] = useState(false);
  const { siteId = '', id = '' } = page ?? {};
  useEffect(() => {
    if (!id) return;
    const wait = new AbortController();
    loadUses(siteId, id, wait.signal).then((all) => setUses(all.filter((use) => !use.trashed)), () => wait.signal.aborted || setFailed(true));
    return () => wait.abort();
  }, [siteId, id]);
  // Another shared part that holds it is no page. Its pages are counted themselves.
  const pages = uses?.filter(({ kind }) => kind !== 'part');
  const titles = (uses ?? []).map(({ title }) => title);
  const names = titles.length > 4 ? t('canvas.TemplateBar.and_more', { names: titles.slice(0, 3).join(', '), count: titles.length - 3 }) : titles.join(', ');
  return (
    <div class="sample-bar" role={build ? 'group' : 'note'} aria-label={t('canvas.TemplateBar.shared_part')}>
      <span class="sample-label">{t('canvas.TemplateBar.shared_part')}</span>
      <strong role="status">
        {failed ? t('canvas.TemplateBar.could_not_count_its_pages') : !uses ? t('canvas.TemplateBar.loading_2') : pages!.length ? t('canvas.TemplateBar.changes_on_pages', { count: pages!.length }) : t('canvas.TemplateBar.on_no_page_yet')}
      </strong>
      {names && <span class="sample-pages">{names}</span>}
      {build && can('design') && <Looks />}
    </div>
  );
}

function readItems(siteId: string, collection: string, q: string, after: string | null, signal?: AbortSignal) {
  const query = new URLSearchParams({ collection, limit: '50', ...(q && { q }), ...(after && { after }) });
  return request<Batch>(`/sites/${encodeURIComponent(siteId)}/items?${query}`, { signal });
}

/** Follow a link out of the editor once every edit is saved. */
function leave(e: MouseEvent) {
  if (e.metaKey || e.ctrlKey || e.shiftKey) return;
  e.preventDefault();
  const { href } = e.currentTarget as HTMLAnchorElement;
  void host().flushPersist().then(() => location.assign(href), (cause: unknown) => alert(messageOf(cause)));
}

function Chooser({ siteId, slug, one, anchor, current, first, choose, close }: {
  siteId: string; slug: string; one: string; anchor: Anchor; current?: string; first: Batch | null; choose: (id: string) => void; close: () => void;
}) {
  const [query, search] = useState('');
  const [found, setFound] = useState<Batch | null>(first);
  const [failed, fail] = useState(false);
  const typed = useRef(false);
  const words = query.trim();
  useEffect(() => {
    if (!typed.current && first) return;
    const wait = new AbortController();
    fail(false);
    const timer = setTimeout(() => {
      readItems(siteId, slug, words, null, wait.signal).then(setFound, () => !wait.signal.aborted && fail(true));
    }, words ? 180 : 0);
    return () => {
      clearTimeout(timer);
      wait.abort();
    };
  }, [words]);
  const more = () => {
    const after = found?.next;
    if (after) readItems(siteId, slug, words, after).then((next) => setFound({ items: [...found.items, ...next.items], next: next.next }), () => fail(true));
  };
  return (
    <Popover label={t('canvas.TemplateBar.choose_the_to_show', { one })} anchor={anchor} filled={!!found?.items.length && !typed.current} close={close}>
      <header>
        <strong>{t('canvas.TemplateBar.show_with_another', { one })}</strong>
        <button type="button" class="bind-close" aria-label={t('canvas.TemplateBar.close')} onClick={close}>×</button>
      </header>
      <input type="search" class="g-input" aria-label={t('canvas.TemplateBar.search')} placeholder={t('canvas.TemplateBar.search')} value={query}
        onInput={(e) => { typed.current = true; search(e.currentTarget.value); }} />
      <div class="bind-list">
        {failed && <p role="alert">{t('canvas.TemplateBar.couldnt_load_the_list_try')}</p>}
        {!found && !failed && <p role="status">{t('canvas.TemplateBar.loading_2')}</p>}
        {found && !found.items.length && <p role="status">{t('canvas.TemplateBar.nothing_matches', { words })}</p>}
        {found?.items.map((item) => (
          <button type="button" class="bind-option" key={item.id} aria-current={item.id === current || undefined} onClick={() => choose(item.id)}>
            <span>{nameOf(item)}</span>
            {item.state === 'draft' && <small>{t('canvas.TemplateBar.draft')}</small>}
          </button>
        ))}
        {found?.next && <button type="button" class="bind-option" onClick={more}><small>{t('canvas.TemplateBar.show_more')}</small></button>}
      </div>
    </Popover>
  );
}
