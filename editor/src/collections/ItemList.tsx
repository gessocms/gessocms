import { tone } from '../publish/standing';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { JSX } from 'preact';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { thumbnail } from '../media/api';
import { can, everywhere } from '../state/role';
import { withApproval } from '../pages/approvals';
import { Button } from '../ui/controls';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { StillOpen } from '../pages/StillOpen';
import { Screen } from '../ui/Screen';
import { Skeleton } from '../ui/kit';
import { follow, go, stay, useSearch } from '../ui/route';
import { createTemplate, csvUrl, getCollection, listParams, listViews, onCollections, orderItems, type ListQuery, type View } from './api';
import { BulkBar } from './Bulk';
import { Filters } from './Filters';
import { newItemUrl } from './newItem';
import { COLUMNS, GRIP, Icon, MORE, PLUS, SEARCH } from './Icon';
import { rememberList } from './lastList';
import { collectionUrl, countText, designUrl, itemUrl, lower, momentText, plural, singular, type Collection, type Row } from './model';
import { announce } from '../ui/notice';
import { store, stored } from './remember';
import { useRows, type RowSource } from './rows';
import {
  bulkActions, cellText, choose, chosenColumns, chosenCount, columnsOf, countOf, fromView, isChosen, isNarrowed, nextSort, NONE, NO_QUERY,
  queryOf, sortOf, statusOf, TABS, usualColumns, visibleRows, type Column, type Selection,
} from './table';
import { Views } from './Views';
import './list.css';
import { t } from '../words';

/** When a filter finds nothing. */
function noneText(state: string, one: string): string {
  switch (state) {
    case 'draft': return t('publish.states.none.draft', { one });
    case 'live': return t('publish.states.none.live', { one });
    case 'changed': return t('publish.states.none.changed', { one });
    case 'scheduled': return t('publish.states.none.scheduled', { one });
    case 'trashed': return t('publish.states.none.trashed');
    default: return t('collections.ItemList.no_here', { one });
  }
}

export function ItemList({ siteId, id }: { siteId: string; id: string }) {
  // Only the answer that there is none means that it is gone.
  const missing = (cause: unknown) => { if (cause instanceof RequestError && cause.status === 404) return null; throw cause; };
  const { value: collection, error, reload } = useLoaded((signal) => getCollection(id, signal).catch(missing), [id]);
  if (collection === null) return <Problem>{t('collections.ItemList.couldnt_open_this_collection_it')}</Problem>;
  if (error) return <LoadError retry={reload}>{t('collections.ItemList.list_did_not_load')}</LoadError>;
  if (!collection) return <p role="status">{t('collections.ItemList.opening')}</p>;
  return <List siteId={siteId} collection={collection} />;
}

/** Where the list was when somebody left it, by its address. */
const spots = new Map<string, { active: number; top: number }>();

function useNarrow(): boolean {
  const query = useMemo(() => matchMedia('(max-width: 700px)'), []);
  const [narrow, set] = useState(query.matches);
  useEffect(() => {
    const change = () => set(query.matches);
    query.addEventListener('change', change);
    return () => query.removeEventListener('change', change);
  }, [query]);
  return narrow;
}

function List({ siteId, collection }: { siteId: string; collection: Collection }) {
  const search = useSearch();
  const params = new URLSearchParams(search);
  const query = queryOf(search);
  const all = useMemo(() => columnsOf(collection), [collection]);
  const columnKey = 'gesso:columns:' + collection.id;
  const asked = params.get('cols');
  const keys = asked !== null ? asked.split(',').filter(Boolean) : rememberedColumns(columnKey) ?? usualColumns(collection);
  const columns = chosenColumns(all, keys);
  const fields = columns.flatMap((c) => (c.field ? [c.key] : []));
  const source = useRows(collection.id, query, fields);
  const [selection, select] = useState<Selection>(NONE);
  const views = useLoaded((signal) => listViews(collection.id, signal), [collection.id]);
  const { value: people } = useLoaded(
    (signal) => (can('comment') ? request<{ people: { id: string; name: string }[] }>('/people', { signal }).then((r) => r.people) : Promise.resolve([])),
    [],
  );
  const narrow = useNarrow();
  const one = lower(singular(collection));
  const searchBox = useRef<HTMLInputElement>(null);
  const manual = sortOf(query.sort).key === '$position';
  const writes = can('edit') && collection.adds !== false;

  useEffect(() => {
    document.title = `${collection.name} · gesso.`;
  }, [collection.name]);
  useEffect(() => rememberList(collection.id, search), [search]);

  /** Show the list with something changed. The address says all of it, so it can be shared and kept. */
  function show(next: Partial<ListQuery>, more: { cols?: string[] | null; view?: string | null } = {}) {
    const out = new URLSearchParams({ collection: collection.id });
    listParams({ ...query, ...next }).forEach((value, key) => out.set(key, value));
    const cols = more.cols === undefined ? asked : more.cols?.join(',') ?? null;
    if (cols !== null) out.set('cols', cols);
    const view = more.view === undefined ? params.get('view') : more.view;
    if (view) out.set('view', view);
    select(NONE);
    stay('?' + out);
  }
  function setColumns(next: string[]) {
    store(columnKey, next);
    show({}, { cols: next });
  }
  function open(view: View) {
    show(fromView(view), { cols: view.query.columns ?? null, view: view.id });
  }

  // Another tab or person may have changed something meanwhile.
  const { reload } = source;
  const refresh = useRef(reload);
  refresh.current = reload;
  useEffect(() => {
    const back = () => void (document.hidden || refresh.current());
    document.addEventListener('visibilitychange', back);
    const stop = onCollections(back);
    return () => {
      document.removeEventListener('visibilitychange', back);
      stop();
    };
  }, []);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      const at = event.target as HTMLElement;
      if (event.key !== '/' || event.metaKey || event.ctrlKey || at.closest('input, textarea, select, dialog, [contenteditable=true]')) return;
      event.preventDefault();
      searchBox.current?.focus();
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  }, []);

  async function design() {
    try {
      location.assign(designUrl((await createTemplate(collection.id)).id));
    } catch (cause) {
      announce(messageOf(cause));
    }
  }
  const empty = source.total === 0;
  const nothing = empty && !isNarrowed(query);
  const never = nothing && !query.state && countOf(source.counts, '') === 0;
  const gone = countOf(source.counts, 'trashed') ?? 0;
  const actions = bulkActions(query.state);
  return (
    <Screen class="item-list" title={collection.name} actions={<>
          <Menu variant="ghost" aria-label={t('collections.ItemList.more_for', { name: collection.name })} label={<Icon path={MORE} size={18} />}>
            <a href={csvUrl(collection.id, query)} download>{t('collections.ItemList.export_as_csv', { value: isNarrowed(query) || query.state ? t('collections.ItemList.this_list') : t('collections.ItemList.all') })}</a>
            <button type="button" onClick={() => show({ sort: manual ? '' : '$position' })}>{manual ? t('collections.ItemList.leave_the_order_by_hand') : t('collections.ItemList.show_the_order_by_hand')}</button>
            <hr />
            {can('manageSchema') && (collection.template_page_id
              ? <a href={designUrl(collection.template_page_id)}>{t('collections.ItemList.edit_the_page_design', { one })}</a>
              : collection.route !== null && <button type="button" onClick={() => void design()}>{t('collections.ItemList.design_the_page', { one })}</button>)}
            <a href={collectionUrl(collection.id, 'fields')} onClick={follow}>{t('collections.ItemList.fields')}</a>
            <a href={collectionUrl(collection.id, 'settings')} onClick={follow}>{t('collections.ItemList.settings')}</a>
          </Menu>
          {writes && <Button variant="primary" onClick={() => go(newItemUrl(collection.id))}><Icon path={PLUS} /> {t('collections.ItemList.new', { one })}</Button>}
    </>}>
      {can('publish') && everywhere() && !!collection.route && <StillOpen siteId={siteId} list={collection.route} />}
      <div class="view-toggle" role="group" aria-label={t('collections.ItemList.status')}>
        {TABS.map(({ state, name }) => {
          const n = countOf(source.counts, state);
          // Few teams have reviews, and most of the time nothing waits.
          if (state === 'approved' && !n && query.state !== state) return null;
          return (
            <button type="button" key={state} aria-pressed={query.state === state} onClick={() => show({ state }, { view: null })}>
              {name}{n !== undefined && <> <span>{n.toLocaleString()}</span></>}
            </button>
          );
        })}
      </div>
      <div class="list-tools">
        <SearchInput input={searchBox} value={query.q} set={(q) => show({ q })} label={t('collections.ItemList.search', { name: lower(collection.name) })} />
        <Filters collection={collection} query={query} set={(filter) => show({ filter })} names={source.names} people={people ?? []} siteId={siteId} />
        <ColumnMenu all={all} keys={columns.map((c) => c.key)} set={setColumns} reset={() => setColumns(usualColumns(collection))} />
        <Views collection={collection} views={views.value ?? []} reload={views.reload} active={params.get('view') ?? ''} query={query} columns={columns.map((c) => c.key)}
          open={open} close={() => show(NO_QUERY, { view: null, cols: null })} mark={(view) => show({}, { view })} />
      </div>
      {manual && can('edit') && !isNarrowed(query) && !query.state && <p class="list-hint">{t('collections.ItemList.drag_a_row_by_the', { icon: <Icon path={GRIP} /> })}</p>}
      {source.error && <LoadError retry={reload}>{t('collections.ItemList.couldnt_load_the_list')}</LoadError>}
      {source.busy && <Skeleton rows label={t('collections.ItemList.loading', { collection: plural(collection) })} />}
      {empty && !source.error && (
        <div class="list-empty">
          {never && gone > 0 ? (
            <>
              <h2>{t('collections.ItemList.no_right_now', { collection: plural(collection) })}</h2>
              <p>{gone === 1 ? t('collections.ItemList.one_is_in_the_trash') : t('collections.ItemList.are_in_the_trash_you', { gone })}</p>
              <Button onClick={() => show({ state: 'trashed' }, { view: null })}>{t('collections.ItemList.look_in_the_trash')}</Button>
            </>
          ) : never ? (
            <>
              <h2>{t('collections.ItemList.no_yet', { collection: plural(collection) })}</h2>
              <p>{writes ? t('collections.ItemList.write_the_first_it_stays', { one }) : t('collections.ItemList.nobody_has_written_one_yet')}</p>
              {writes && <Button variant="primary" onClick={() => go(newItemUrl(collection.id))}>{t('collections.ItemList.write_the_first', { one })}</Button>}
              {can('manageSchema') && <a class="g-button g-button--ghost" href={collectionUrl(collection.id, 'fields')} onClick={follow}>{t('collections.ItemList.change_the_fields_first')}</a>}
            </>
          ) : nothing ? (
            <p>{noneText(query.state, one)}</p>
          ) : (
            <>
              <p>{t('collections.ItemList.no_matches', { one })}</p>
              <Button onClick={() => show({ q: '', filter: [] })}>{t('collections.ItemList.clear_the_search_and_filters')}</Button>
            </>
          )}
        </div>
      )}
      {!!source.total && (
        <Table
          key={collection.id} collection={collection} source={source} total={source.total} columns={columns} query={query} narrow={narrow}
          spot={search} selection={selection} select={select} pick={actions.length > 0}
          sort={(key) => show({ sort: nextSort(query.sort, key) })}
          manual={manual && !isNarrowed(query) && !query.state && can('edit')}
        />
      )}
      {!source.stale && chosenCount(selection, source.total ?? 0) > 0 && (
        <BulkBar
          collection={collection} siteId={siteId} actions={actions} selection={selection} total={source.total ?? 0} source={source}
          clear={() => select(NONE)}
          done={() => {
            select(NONE);
            reload();
          }}
        />
      )}
    </Screen>
  );
}

function rememberedColumns(key: string): string[] | undefined {
  const value = stored(key);
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : undefined;
}

function SearchInput({ input, value, set, label }: { input: { current: HTMLInputElement | null }; value: string; set: (q: string) => void; label: string }) {
  const [text, type] = useState(value);
  const sent = useRef(value);
  useEffect(() => {
    if (value === sent.current) return;
    sent.current = value;
    type(value);
  }, [value]);
  useEffect(() => {
    if (text.trim() === sent.current) return;
    const timer = setTimeout(() => {
      sent.current = text.trim();
      set(text.trim());
    }, 250);
    return () => clearTimeout(timer);
  }, [text]);
  return (
    <label class="list-search">
      <Icon path={SEARCH} />
      <span class="sr-only">{label}</span>
      <input ref={input} type="search" placeholder={label} value={text} aria-keyshortcuts="/" onInput={(e) => type(e.currentTarget.value)} />
    </label>
  );
}

function ColumnMenu({ all, keys, set, reset }: { all: Column[]; keys: string[]; set: (keys: string[]) => void; reset: () => void }) {
  const move = (key: string, by: number) => {
    const next = [...keys];
    const at = next.indexOf(key);
    next.splice(at + by, 0, ...next.splice(at, 1));
    set(next);
  };
  const shown = keys.flatMap((key) => all.find((c) => c.key === key) ?? []);
  const rest = all.filter((c) => !keys.includes(c.key));
  return (
    <Menu panel class="column-menu" label={<><Icon path={COLUMNS} /> <span>{t('collections.ItemList.columns')}</span></>} aria-label={t('collections.ItemList.columns')}>
      <fieldset class="column-choice" data-stay>
        <legend>{t('collections.ItemList.columns_beside_the_title')}</legend>
        {[...shown, ...rest].map((column) => {
          const at = keys.indexOf(column.key);
          return (
            <div key={column.key}>
              <label>
                <input type="checkbox" checked={at >= 0} onChange={(e) => set(e.currentTarget.checked ? [...keys, column.key] : keys.filter((k) => k !== column.key))} />
                {column.name}
              </label>
              {at >= 0 && (
                <span>
                  <Button variant="ghost" aria-label={t('collections.ItemList.move_left', { name: column.name })} disabled={!at} onClick={() => move(column.key, -1)}>‹</Button>
                  <Button variant="ghost" aria-label={t('collections.ItemList.move_right', { name: column.name })} disabled={at === keys.length - 1} onClick={() => move(column.key, 1)}>›</Button>
                </span>
              )}
            </div>
          );
        })}
        <Button variant="ghost" onClick={reset}>{t('collections.ItemList.back_to_the_usual_columns')}</Button>
      </fieldset>
    </Menu>
  );
}

const ROW = 46;
const CARD = 78;

function Table({ collection, source, total, columns, query, narrow, spot, selection, select, pick, sort, manual }: {
  collection: Collection;
  source: RowSource;
  total: number;
  columns: Column[];
  query: ListQuery;
  narrow: boolean;
  spot: string;
  selection: Selection;
  select: (next: Selection) => void;
  /** This person can do something with several rows at once. */
  pick: boolean;
  sort: (key: string) => void;
  manual: boolean;
}) {
  const height = narrow ? CARD : ROW;
  const box = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const kept = spots.get(spot);
  const [active, setActive] = useState(Math.min(kept?.active ?? 0, total - 1));
  const [[from, to], setRange] = useState<[number, number]>([0, Math.min(total, 30)]);
  const anchor = useRef(active);
  const [dragging, drag] = useState<{ from: number; to: number }>();

  function measure() {
    const grid = body.current;
    const frame = box.current;
    if (!grid || !frame) return;
    const { top } = grid.getBoundingClientRect();
    const view = frame.getBoundingClientRect();
    const next = visibleRows(Math.max(view.top, 0) - top, Math.min(view.bottom, innerHeight) - top, height, total);
    setRange((old) => (old[0] === next[0] && old[1] === next[1] ? old : next));
    source.ensure(...next);
  }
  const latest = useRef(measure);
  latest.current = measure;
  // The box scrolls on a desk and the page scrolls on a phone. Both tell the window.
  useEffect(() => {
    const tell = () => latest.current();
    addEventListener('scroll', tell, { capture: true, passive: true });
    addEventListener('resize', tell);
    return () => {
      removeEventListener('scroll', tell, { capture: true });
      removeEventListener('resize', tell);
    };
  }, []);
  useLayoutEffect(() => {
    if (kept && box.current) {
      if (narrow) scrollTo(0, kept.top);
      else box.current.scrollTop = kept.top;
    }
  }, []);
  // Another search or order starts at its top again.
  const list = listParams(query).toString();
  const last = useRef(list);
  useLayoutEffect(() => {
    if (last.current === list) return;
    last.current = list;
    setActive(0);
    if (box.current) box.current.scrollTop = 0;
  }, [list]);
  useLayoutEffect(() => latest.current(), [total, height, spot, columns.length]);
  useEffect(() => {
    if (active >= total) setActive(Math.max(0, total - 1));
  }, [total]);
  const keep = (at: number) => spots.set(spot, { active: at, top: narrow ? scrollY : box.current?.scrollTop ?? 0 });

  function bringUp(row: number) {
    const frame = box.current!;
    const head = narrow ? 0 : 40;
    if (narrow) {
      const { top } = body.current!.getBoundingClientRect();
      const at = top + row * height;
      if (at < 80) scrollBy(0, at - 80);
      else if (at + height > innerHeight - 80) scrollBy(0, at + height - innerHeight + 80);
      return;
    }
    const at = row * height;
    if (at < frame.scrollTop) frame.scrollTop = at;
    else if (at + height + head > frame.scrollTop + frame.clientHeight) frame.scrollTop = at + height + head - frame.clientHeight;
  }
  const chosen = useRef(selection);
  chosen.current = selection;
  const reach = useRef<AbortController | null>(null);
  useEffect(() => () => reach.current?.abort(), [list]);
  /** Choose every row from the anchor to `row`. Those in between may never have been on screen. */
  function extend(row: number) {
    const [a, b] = [Math.min(anchor.current, row), Math.max(anchor.current, row)];
    reach.current?.abort();
    const ids: string[] = [];
    for (let i = a; i <= b; i++) {
      const found = source.row(i);
      if (found) ids.push(found.id);
    }
    select(choose(selection, ids, true));
    if (ids.length > b - a) return;
    const { signal } = (reach.current = new AbortController());
    source.idsOf(a, b + 1, signal).then(
      // Whoever cleared the choice meanwhile meant this part too.
      (all) => signal.aborted || chosen.current === NONE || select(choose(chosen.current, all, true)),
      (cause) => signal.aborted || announce(messageOf(cause)),
    );
  }
  function toggle(row: number, wide = false) {
    const found = source.row(row);
    if (!found) return;
    if (wide) extend(row);
    else {
      anchor.current = row;
      select(choose(selection, [found.id], !isChosen(selection, found.id)));
    }
    setActive(row);
  }
  const sending = useRef<Promise<unknown>>(Promise.resolve());
  async function move(a: number, b: number) {
    const [moving, before] = [source.row(a), b > a ? source.row(b) : source.row(b - 1)];
    if (!moving || b < 0 || b >= total || a === b) return;
    source.shift(a, b);
    setActive(b);
    bringUp(b);
    // One after the other, and the list is read again after the last one.
    const mine = (sending.current = sending.current.then(() =>
      withApproval('edit', { siteId: collection.site_id, kind: 'item.order', targetId: collection.id, change: { ids: [moving.id], after: before?.id } }, (extra) => orderItems(collection.id, [moving.id], before?.id, extra)).catch((cause) => announce(messageOf(cause)))));
    await mine;
    if (sending.current === mine) source.reload();
  }
  const page = Math.max(1, Math.floor((box.current?.clientHeight ?? 600) / height) - 2);
  function keydown(event: KeyboardEvent) {
    if (event.target !== event.currentTarget || source.stale) return;
    const to = {
      ArrowDown: active + 1, ArrowUp: active - 1, Home: 0, End: total - 1, PageDown: active + page, PageUp: active - page,
    }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      const row = Math.max(0, Math.min(total - 1, to));
      if (event.altKey) return void (manual && move(active, row));
      setActive(row);
      bringUp(row);
      if (event.shiftKey && pick) extend(row);
      else anchor.current = row;
    } else if (event.key === 'Enter') {
      const row = source.row(active);
      if (row && row.state !== 'trashed') {
        event.preventDefault();
        keep(active);
        go(itemUrl(row.id));
      }
    } else if (event.key === ' ' && pick) {
      event.preventDefault();
      toggle(active, event.shiftKey);
    } else if (event.key === 'a' && (event.metaKey || event.ctrlKey) && pick) {
      event.preventDefault();
      select({ all: true, ids: new Set() });
    } else if (event.key === 'Escape' && chosenCount(selection, total)) {
      event.preventDefault();
      select(NONE);
    }
  }
  const count = chosenCount(selection, total);
  const { key: sorted, down } = sortOf(query.sort);
  const template = [pick && '40px', 'minmax(230px, 3fr)', ...columns.map((c) => c.width), manual && '44px'].filter(Boolean).join(' ');
  const least = (pick ? 40 : 0) + 230 + columns.reduce((sum, c) => sum + c.least, 0) + (manual ? 44 : 0);
  const head = (key: string, name: string, sorts: boolean) => (
    <span role="columnheader" key={key} aria-sort={sorted === key ? (down ? 'descending' : 'ascending') : sorts ? 'none' : undefined}>
      {sorts ? <button type="button" tabIndex={-1} onClick={() => sort(key)}>{name}{sorted === key && <span aria-hidden="true">{down ? ' ↓' : ' ↑'}</span>}</button> : name}
    </span>
  );
  const grip = (row: number): JSX.IntrinsicElements['span'] => ({
    onPointerDown(event) {
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
      drag({ from: row, to: row });
    },
    onPointerMove(event) {
      if (!dragging) return;
      const at = Math.floor((event.clientY - body.current!.getBoundingClientRect().top) / height);
      drag({ from: row, to: Math.max(0, Math.min(total - 1, at)) });
      const frame = box.current!.getBoundingClientRect();
      if (event.clientY > Math.min(frame.bottom, innerHeight) - 30) (narrow ? window : box.current!).scrollBy(0, 14);
      else if (event.clientY < frame.top + 70) (narrow ? window : box.current!).scrollBy(0, -14);
    },
    onPointerUp() {
      const done = dragging;
      drag(undefined);
      if (done && done.from !== done.to) void move(done.from, done.to);
    },
    onPointerCancel: () => drag(undefined),
  });
  return (
    <>
      <div class={`grid-box${narrow ? ' is-cards' : ''}${source.stale ? ' is-stale' : ''}`} aria-busy={source.stale} ref={box} style={{ '--columns': template, '--least': least + 'px', '--row': height + 'px' }}>
        <div
          class="grid" role="grid" tabIndex={0} aria-label={t('collections.ItemList.rows', { name: collection.name, total: total.toLocaleString() })} aria-rowcount={total + 1}
          aria-multiselectable={pick || undefined} aria-activedescendant={source.row(active) ? 'row-' + active : undefined}
          onKeyDown={keydown}
        >
          <div class="grid-head" role="row" aria-rowindex={1}>
            {pick && (
              <span role="columnheader" class="pick">
                <input type="checkbox" tabIndex={-1} aria-label={t('collections.ItemList.choose_all')} checked={count > 0 && count === total} ref={(el) => {
                  if (el) el.indeterminate = count > 0 && count < total;
                }}
                  onChange={() => select(count ? NONE : { all: true, ids: new Set() })} />
              </span>
            )}
            {head('$title', titleName(collection), true)}
            {columns.map((c) => head(c.key, c.name, c.sorts))}
            {manual && <span role="columnheader"><span class="sr-only">{t('collections.ItemList.order')}</span></span>}
          </div>
          <div ref={body} class="grid-body" role="rowgroup" style={{ height: total * height + 'px' }}>
            {Array.from({ length: Math.min(to, total) - from }, (_, i) => from + i).map((at) => {
              const row = source.row(at);
              const chosen = !!row && isChosen(selection, row.id);
              const dropping = dragging?.to === at && dragging.from !== at ? (at > dragging.from ? ' drop-below' : ' drop-above') : '';
              return (
                <div
                  key={row?.id ?? at} id={'row-' + at} role="row" aria-rowindex={at + 2} aria-selected={pick ? chosen : undefined} aria-busy={!row || undefined}
                  class={`grid-row${at === active ? ' is-active' : ''}${chosen ? ' is-chosen' : ''}${dragging?.from === at ? ' is-moving' : ''}${dropping}`}
                  style={{ top: at * height + 'px' }}
                  onClick={(event) => {
                    if ((event.target as Element).closest('a, input, button, label')) return;
                    if (event.shiftKey && pick) return toggle(at, true);
                    setActive(at);
                    anchor.current = at;
                    if (!row || row.state === 'trashed' || getSelection()?.toString()) return;
                    keep(at);
                    go(itemUrl(row.id));
                  }}
                >
                  {row ? (
                    <Cells row={row} columns={columns} names={source.names} narrow={narrow} pick={pick} chosen={chosen} toggle={(wide) => toggle(at, wide)}
                      leave={() => keep(at)} />
                  ) : <span role="gridcell" class="waiting" />}
                  {row && manual && <span role="gridcell" class="grip" title={t('collections.ItemList.drag_to_move')} {...grip(at)}><Icon path={GRIP} /></span>}
                </div>
              );
            })}
          </div>
        </div>
      </div>
      <p class="grid-foot">
        <span role="status">{source.stale ? t('collections.ItemList.looking') : countText(total, collection)}</span>
        <span class="wide-only">{t('collections.ItemList.to_move_enter_to_open', { pick: pick && t('collections.ItemList.space_to_choose') })}</span>
      </p>
    </>
  );
}

const titleName = (collection: Collection) => collection.fields.find((f) => f.key === collection.title_field)?.name ?? t('collections.ItemList.item');

function Cells({ row, columns, names, narrow, pick, chosen, toggle, leave }: {
  row: Row; columns: Column[]; names: RowSource['names']; narrow: boolean; pick: boolean; chosen: boolean; toggle: (wide: boolean) => void; leave: () => void;
}) {
  const check = pick && (
    <span role="gridcell" class="pick">
      <input type="checkbox" tabIndex={-1} aria-label={t('collections.ItemList.choose', { title: row.title })} checked={chosen} onClick={(e) => toggle(e.shiftKey)} />
    </span>
  );
  const title = row.state === 'trashed'
    ? <span role="gridcell" class="title">{row.title}{row.language && <small class="row-language">{row.language}</small>}</span>
    : <span role="gridcell" class="title"><a href={itemUrl(row.id)} tabIndex={-1} onClick={(e) => {
      leave();
      follow(e);
    }}>{row.title}</a>{row.language && <small class="row-language">{row.language}</small>}</span>;
  if (narrow) {
    const first = columns.find((c) => c.field && c.field.type !== 'image' && cellText(c, row, names));
    return (
      <>
        {check}
        <span class="card">
          {title}
          <span role="gridcell"><Status row={row} /></span>
          <span role="gridcell" class="card-more">{[first && cellText(first, row, names), cellText({ key: '$updated_at' } as Column, row)].filter(Boolean).join(' · ')}</span>
        </span>
      </>
    );
  }
  return (
    <>
      {check}
      {title}
      {columns.map((column) => <span role="gridcell" key={column.key} class={column.field?.type === 'number' ? 'is-number' : undefined}><Cell column={column} row={row} names={names} /></span>)}
    </>
  );
}

function Status({ row }: { row: Row }) {
  const [state, ...more] = statusOf(row);
  return (
    <span class="row-status" title={[state, ...more].join('. ')}>
      <span class={'state ' + (row.state === 'trashed' ? 'trashed' : tone(row.standing))}>{state}</span>
      {more.length > 0 && <small>{more.join('. ')}</small>}
    </span>
  );
}

function Cell({ column, row, names }: { column: Column; row: Row; names: RowSource['names'] }) {
  if (column.key === '$status') return <Status row={row} />;
  const value = row.data[column.key];
  const { field } = column;
  if (field?.type === 'image' || field?.type === 'gallery') {
    const file = names.media.get(String(Array.isArray(value) ? value[0] : value));
    if (!file) return null;
    return <span class="thumb"><img src={thumbnail(file)} alt={file.alt || file.name} loading="lazy" />{Array.isArray(value) && value.length > 1 && <small>+{value.length - 1}</small>}</span>;
  }
  if (field?.type === 'color' && value) return <><i class="swatch" style={{ background: /^#[0-9a-f]{3,8}$/i.test(String(value)) ? String(value) : undefined }} /> {String(value)}</>;
  const text = cellText(column, row, names);
  const exact = { $updated_at: row.updated_at, $created_at: row.created_at, $published_at: row.first_published_at }[column.key];
  return <span title={exact ? momentText(exact) : text}>{text}</span>;
}

