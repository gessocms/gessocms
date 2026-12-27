import { useEffect, useState } from 'preact/hooks';
import type { Filter, FilterOp, ListSettings, Node, Page } from '../../state';
import { request } from '../../api/request';
import './bind.css';
import { scopesAt } from './bind';
import type { Collection } from './collections';
import { host } from './host';
import { applyLayout, LAYOUTS } from './layouts';
import {
  chooseSource, comparesCurrent, comparisons, count, directions, filterColumns, filterValue, listSource, listSources, MAX_FILTERS, MAX_ITEMS, MAX_PER_PAGE,
  MAX_SORT, newSort, pagedList, scopeOf, setList, sortColumns, takesValue,
  type Column,
} from './lists';
import { t } from '../../words';

const CURRENT = '$current';

function openCollections(): void {
  void host().flushPersist().then(
    () => location.assign('?tab=Collections'),
    () => alert(t('panels.design.ListFields.couldnt_save_your_edits_check')),
  );
}

/** What a list shows, in which order, and how it looks. */
export function ListFields({ node, page, collections, canEdit }: { node: Node; page: Page; collections: Collection[] | null; canEdit: boolean }) {
  const { store } = host();
  const all = collections ?? [];
  const around = scopesAt(page, node.id, all);
  const nested = around.some((s) => s.listed);
  const value = listSource(node);
  const { fields, collections: whole } = listSources(around, all, nested);
  const scope = scopeOf(value, all);
  const settings: ListSettings = node.binding?.list ?? {};
  const change = (next: ListSettings) => store.apply(setList(node, next));
  const ofField = !!node.binding?.field;
  const collection = ofField ? undefined : scope?.collection;
  const paged = pagedList(page.root);
  const beside = !nested && !!collection && page.collectionId === collection.id;
  const known = [...fields, ...whole].some((s) => s.value === value);

  if (collections && !collections.length) {
    return (
      <>
        <p class="d-note">{t('panels.design.ListFields.this_site_has_no_collections')}</p>
        <button type="button" class="d-link d-go" onClick={openCollections}>{t('panels.design.ListFields.create_a_collection')}</button>
      </>
    );
  }
  return (
    <>
      <label class="d-row">
        <span>{t('panels.design.ListFields.shows')}</span>
        <select class="g-select" aria-label={t('panels.design.ListFields.collection')} data-doc-input value={value} disabled={!canEdit || !collections}
          onChange={(e) => e.currentTarget.value && store.apply(chooseSource(node, e.currentTarget.value, all))}>
          <option value="">{t('panels.design.ListFields.choose')}</option>
          {value && !known && <option value={value}>{collections ? t('panels.design.ListFields.missing', { value }) : value}</option>}
          {fields.length > 0 && <optgroup label={t('panels.design.ListFields.values_of_one_item')}>{fields.map((s) => <option key={s.value} value={s.value}>{s.name}</option>)}</optgroup>}
          {whole.length > 0 && <optgroup label={t('panels.design.ListFields.collections')}>{whole.map((s) => <option key={s.value} value={s.value}>{s.name}</option>)}</optgroup>}
        </select>
      </label>
      {nested && !fields.length && <p class="d-hint">{t('panels.design.ListFields.a_list_inside_another_list')}</p>}
      {scope && (
        <>
          <p class="list-looks-name" id="looks">{t('panels.design.ListFields.start_from_a_layout')}</p>
          <div class="list-looks" role="group" aria-labelledby="looks">
            {LAYOUTS.map(({ id, name, path }) => (
              <button type="button" key={id} disabled={!canEdit} title={t('panels.design.ListFields.replaces_the_blocks_in_this', { name })} onClick={() => store.apply(applyLayout(node, scope, id))}>
                <svg viewBox="0 0 40 24" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d={path} /></svg>
                {name}
              </button>
            ))}
          </div>
        </>
      )}
      {collection && <Sorting collection={collection} settings={settings} canEdit={canEdit} change={change} />}
      {collection && <Filters collection={collection} settings={settings} canEdit={canEdit} change={change} page={page} all={all} />}
      {node.binding && (
        <>
          <Whole label={t('panels.design.ListFields.show')} name={t('panels.design.ListFields.number_of_items')} empty={t('panels.design.ListFields.all_items')} value={settings.limit} min={1} max={MAX_ITEMS} disabled={!canEdit} set={(limit) => change({ limit })} />
          {(beside || settings.near) && (
            <label class="list-check">
              <input type="checkbox" checked={!!settings.near} disabled={!canEdit}
                onChange={(e) => change(e.currentTarget.checked ? { near: true, offset: undefined, per_page: undefined } : { near: undefined })} />
              {t('panels.design.ListFields.near')}
            </label>
          )}
          {!settings.near && (
            <>
              <Whole label={t('panels.design.ListFields.skip_first')} name={t('panels.design.ListFields.items_to_skip')} empty={t('panels.design.ListFields.none')} value={settings.offset} min={0} max={100_000} disabled={!canEdit} set={(offset) => change({ offset: offset || undefined })} />
              <label class="list-check">
                <input type="checkbox" checked={!!settings.per_page} disabled={!canEdit || (!!paged && paged.id !== node.id) || (nested && !settings.per_page)}
                  onChange={(e) => change({ per_page: e.currentTarget.checked ? 12 : undefined })} />
                {t('panels.design.ListFields.split_over_several_pages')}
              </label>
              {paged && paged.id !== node.id && <p class="d-note">{t('panels.design.ListFields.another_list_on_this_page')}</p>}
              {settings.per_page && <Whole label={t('panels.design.ListFields.per_page')} name={t('panels.design.ListFields.items_per_page')} empty="12" value={settings.per_page} min={1} max={MAX_PER_PAGE} disabled={!canEdit} set={(n) => n && change({ per_page: n })} />}
            </>
          )}
          <label class="d-row">
            <span>{t('panels.design.ListFields.if_empty')}</span>
            <input class="g-input" data-doc-input aria-label={t('panels.design.ListFields.text_when_nothing_fits')} placeholder={t('panels.design.ListFields.show_nothing')} maxLength={250} value={settings.empty ?? ''}
              disabled={!canEdit} onInput={(e) => change({ empty: e.currentTarget.value })} />
          </label>
          {!settings.empty && (
            <label class="list-check">
              <input type="checkbox" checked={!!settings.hide_empty} disabled={!canEdit} onChange={(e) => change({ hide_empty: e.currentTarget.checked || undefined })} />
              {t('panels.design.ListFields.then_hide_the_section_around')}
            </label>
          )}
        </>
      )}
      <button type="button" class="d-link d-go" onClick={openCollections}>{t('panels.design.ListFields.edit_items')}</button>
    </>
  );
}

function Whole({ label, name, empty, value, min, max, disabled, set }: {
  label: string; name: string; empty: string; value?: number; min: number; max: number; disabled: boolean; set: (value: number | undefined) => void;
}) {
  return (
    <label class="d-row">
      <span>{label}</span>
      <input class="g-input" type="number" min={min} max={max} data-doc-input aria-label={name} placeholder={empty} value={value ?? ''} disabled={disabled}
        onInput={(e) => set(count(e.currentTarget.value, min, max))} />
    </label>
  );
}

type RuleProps = { collection: Collection; settings: ListSettings; canEdit: boolean; change: (next: ListSettings) => void };

function Sorting({ collection, settings, canEdit, change }: RuleProps) {
  const columns = sortColumns(collection);
  const sort = settings.sort ?? [];
  const put = (i: number, next?: { field: string; dir?: 'asc' | 'desc' }) => change({ sort: sort.flatMap((s, at) => (at === i ? (next ?? []) : s)) });
  return (
    <fieldset class="list-rules" disabled={!canEdit}>
      <legend>{t('panels.design.ListFields.order')}</legend>
      {!sort.length && <p class="d-note">{t('panels.design.ListFields.as_set_for_the_collection')}</p>}
      {sort.map((s, i) => {
        const same = (c: Column) => c.source === s.field || (c.source === '$title' && s.field === collection.titleField);
        const column = columns.find(same);
        const [asc, desc] = directions(column?.type);
        return (
          <div class="list-rule" key={i}>
            <select class="g-select" aria-label={t('panels.design.ListFields.sort_by', { value: i + 1 })} value={column?.source ?? s.field} onChange={(e) => put(i, newSort(columns.find((c) => c.source === e.currentTarget.value)!))}>
              {!column && <option value={s.field}>{t('panels.design.ListFields.missing_2', { field: s.field })}</option>}
              {columns.map((c) => <option key={c.source} value={c.source}>{c.name}</option>)}
            </select>
            <select class="g-select" aria-label={t('panels.design.ListFields.direction', { value: i + 1 })} value={s.dir ?? 'asc'} onChange={(e) => put(i, { ...s, dir: e.currentTarget.value as 'asc' | 'desc' })}>
              <option value="asc">{asc}</option>
              <option value="desc">{desc}</option>
            </select>
            <button type="button" class="d-unplug" aria-label={t('panels.design.ListFields.remove_sorting', { value: i + 1 })} onClick={() => put(i)}>×</button>
          </div>
        );
      })}
      {sort.length < MAX_SORT && (
        <button type="button" class="d-link d-go" onClick={() => {
          const next = columns.find((c) => !sort.some((s) => s.field === c.source))!;
          change({ sort: [...sort, newSort(sort.length ? next : columns.find((c) => c.type === 'date') ?? columns[1])] });
        }}>{sort.length ? t('panels.design.ListFields.then_sort_by') : t('panels.design.ListFields.sort_by_2')}</button>
      )}
    </fieldset>
  );
}

interface Draft { source: string; op: FilterOp; typed: string }

function Filters({ collection, settings, canEdit, change, page, all }: RuleProps & { page: Page; all: Collection[] }) {
  const columns = filterColumns(collection);
  const stored = settings.filter ?? [];
  const read = (): Draft[] => stored.map((f) => ({ source: f.field, op: f.op, typed: f.value === undefined || f.value === null ? '' : String(f.value) }));
  // A filter without its value is kept here only: the list is not narrowed until it is complete.
  const [drafts, setDrafts] = useState(read);
  const complete = (rows: Draft[]) =>
    rows.flatMap((d): Filter[] => {
      const column = columns.find((c) => c.source === d.source);
      const kept = column ? filterValue(column, d.op, d.typed) : stored.find((f) => f.field === d.source && f.op === d.op);
      return kept ? [kept] : [];
    });
  const outside = JSON.stringify(stored);
  useEffect(() => {
    if (JSON.stringify(complete(drafts)) !== outside) setDrafts(read());
  }, [outside]);
  const set = (rows: Draft[]) => {
    setDrafts(rows);
    change({ filter: complete(rows) });
  };
  const put = (i: number, next?: Partial<Draft>) => set(drafts.flatMap((d, at) => (at === i ? (next ? { ...d, ...next } : []) : d)));
  const start = (column: Column): Draft => {
    const current = comparesCurrent(column, page, all);
    return { source: column.source, op: comparisons(column.type)[0][0], typed: current ? CURRENT : column.type === 'bool' ? 'true' : '' };
  };
  return (
    <fieldset class="list-rules" disabled={!canEdit}>
      <legend>{t('panels.design.ListFields.only_items_where')}</legend>
      {!drafts.length && <p class="d-note">{t('panels.design.ListFields.every_published_item')}</p>}
      {drafts.map((d, i) => {
        const column = columns.find((c) => c.source === d.source);
        const ops = comparisons(column?.type ?? '');
        return (
          <div class="list-rule" key={i}>
            <select class="g-select" aria-label={t('panels.design.ListFields.field_filter', { value: i + 1 })} value={d.source} onChange={(e) => put(i, start(columns.find((c) => c.source === e.currentTarget.value)!))}>
              {!column && <option value={d.source}>{t('panels.design.ListFields.missing_3', { source: d.source })}</option>}
              {columns.map((c) => <option key={c.source} value={c.source}>{c.name}</option>)}
            </select>
            <button type="button" class="d-unplug" aria-label={t('panels.design.ListFields.remove_filter', { value: i + 1 })} onClick={() => put(i)}>×</button>
            <select class="g-select" aria-label={t('panels.design.ListFields.comparison_filter', { value: i + 1 })} value={d.op} onChange={(e) => put(i, { op: e.currentTarget.value as FilterOp })}>
              {ops.map(([op, name]) => <option key={op} value={op}>{name}</option>)}
            </select>
            {column && takesValue(d.op) && (
              <FilterInput column={column} op={d.op} label={t('panels.design.ListFields.value_filter', { value: i + 1 })} value={d.typed} current={comparesCurrent(column, page, all)} siteId={page.siteId} all={all} set={(typed) => put(i, { typed })} />
            )}
          </div>
        );
      })}
      {drafts.length < MAX_FILTERS && (
        <button type="button" class="d-link d-go" onClick={() => {
          const current = page.collectionId === collection.id ? columns.find((c) => c.source === '$slug') : columns.find((c) => comparesCurrent(c, page, all));
          set([...drafts, start((!drafts.length && current) || columns[0])]);
        }}>{t('panels.design.ListFields.add_a_filter')}</button>
      )}
    </fieldset>
  );
}

type Row = { id: string; title: string; slug: string };

function FilterInput({ column, op, label, value, current, siteId, all, set }: {
  column: Column; op: FilterOp; label: string; value: string; current: boolean; siteId?: string; all: Collection[]; set: (value: string) => void;
}) {
  const target = ['ref', 'multiref', 'item'].includes(column.type) ? column.field?.options.collection : undefined;
  const [items, setItems] = useState<Row[] | null>(null);
  useEffect(() => {
    if (!target || !siteId) return;
    const wait = new AbortController();
    const query = new URLSearchParams({ collection: target, limit: '100' });
    request<{ items: Row[] }>(`/sites/${encodeURIComponent(siteId)}/items?${query}`, { signal: wait.signal }).then((r) => setItems(r.items), () => setItems([]));
    return () => wait.abort();
  }, [target, siteId]);
  if (target) {
    // An item is named by the last part of its address, which filters read as well as its id.
    const known = items?.find((item) => item.slug === value || item.id === value);
    const name = all.find((c) => c.slug === target)?.singular.toLowerCase() ?? t('collections.model.item');
    return (
      <select class="g-select" aria-label={label} value={known?.slug ?? value} onChange={(e) => set(e.currentTarget.value)}>
        <option value="">{items ? t('panels.design.ListFields.choose') : t('panels.design.ListFields.loading')}</option>
        {current && <option value={CURRENT}>{t('panels.design.ListFields.the_on_this_page', { name })}</option>}
        {value && value !== CURRENT && !known && <option value={value}>{value}</option>}
        {items?.map((item) => <option key={item.id} value={item.slug}>{item.title || item.slug}</option>)}
      </select>
    );
  }
  if (column.type === 'select') {
    return (
      <select class="g-select" aria-label={label} value={value} onChange={(e) => set(e.currentTarget.value)}>
        <option value="">{t('panels.design.ListFields.choose')}</option>
        {column.field?.options.options?.map((c) => <option key={c.value} value={c.value}>{c.label || c.value}</option>)}
      </select>
    );
  }
  if (column.type === 'bool') {
    return (
      <select class="g-select" aria-label={label} value={value} onChange={(e) => set(e.currentTarget.value)}>
        <option value="true">{t('panels.design.ListFields.yes')}</option>
        <option value="false">{t('panels.design.ListFields.no')}</option>
      </select>
    );
  }
  const common = { class: 'g-input', 'data-doc-input': true, 'aria-label': label, onInput: (e: { currentTarget: HTMLInputElement }) => set(e.currentTarget.value) };
  if (column.type === 'number') return <input {...common} type="number" step="any" value={value} />;
  if (column.type === 'date' || column.type === 'datetime') return <input {...common} type="date" value={value.slice(0, 10)} />;
  return <input {...common} type="text" maxLength={250} placeholder={op === 'contains' ? t('panels.design.ListFields.words') : undefined} value={value} />;
}
