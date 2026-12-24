import { useState } from 'preact/hooks';
import { Button, Close, Input, Select } from '../ui/controls';
import { Menu } from '../ui/Menu';
import type { Filter, ListQuery, Op } from './api';
import { CROSS, FILTER, Icon, PLUS } from './Icon';
import { ItemSearch } from './ItemPicker';
import type { Choice, Collection, Names, Value } from './model';
import { filterFields, filterText, isWhole, MAX_FILTERS, opName, takesValue, type FilterField } from './table';
import { t } from '../words';

interface Person { id: string; name: string }

/** Filters above a list: what is set, and a form to change it. */
export function Filters({ collection, query, set, names, people, siteId }: {
  collection: Collection; query: ListQuery; set: (filters: Filter[]) => void; names: Names; people: Person[]; siteId: string;
}) {
  const all = filterFields(collection);
  // A filter without its value is on screen only. The list waits for the rest.
  const [half, setHalf] = useState<Filter[]>([]);
  const [picked, learn] = useState<ReadonlyMap<string, Choice>>(new Map());
  const filters = [...query.filter, ...half];
  const known: Names = { ...names, refs: new Map([...names.refs, ...picked]) };
  const persons = new Map(people.map((p) => [p.id, p.name]));
  function change(at: number, next: Filter | null) {
    const list = filters.flatMap((f, i) => (i === at ? next ?? [] : f));
    setHalf(list.filter((f) => !isWhole(f)));
    const whole = list.filter(isWhole);
    if (JSON.stringify(whole) !== JSON.stringify(query.filter)) set(whole);
  }
  const start = (field: FilterField): Filter => ({ field: field.key, op: field.ops[0], ...(field.kind === 'bool' && { value: true }) });
  return (
    <>
      <Menu panel label={<><Icon path={FILTER} /> <span>{t('collections.Filters.filter')}</span>{query.filter.length > 0 && <span class="count">{query.filter.length}</span>}</>} aria-label={t('collections.Filters.filter')} onOpen={() => {
        if (!filters.length) setHalf([start(all[0])]);
      }}>
        <div class="filters">
          {!filters.length && <p class="muted">{t('collections.Filters.show_only_items_that_match')}</p>}
          {filters.map((filter, i) => {
            const by = all.find((f) => f.key === filter.field);
            return (
              <div class="filter" key={i}>
                <Select aria-label={t('collections.Filters.field')} value={by ? filter.field : ''} onChange={(e) => change(i, start(all.find((f) => f.key === e.currentTarget.value)!))}>
                  {!by && <option value="">{t('collections.Filters.gone', { field: filter.field })}</option>}
                  {all.map((f) => <option key={f.key} value={f.key}>{f.name}</option>)}
                </Select>
                {by && (
                  <Select aria-label={t('collections.Filters.condition')} value={filter.op} onChange={(e) => {
                    const op = e.currentTarget.value as Op;
                    change(i, { field: filter.field, op, ...(takesValue(op) && filter.value !== undefined && { value: filter.value }) });
                  }}>
                    {by.ops.map((op) => <option key={op} value={op}>{opName(op, by.kind)}</option>)}
                  </Select>
                )}
                {by && takesValue(filter.op) && (
                  <FilterValue by={by} value={filter.value} people={people} siteId={siteId} names={known}
                    learn={(choice) => learn(new Map([...picked, [choice.id, choice]]))}
                    set={(value) => change(i, { ...filter, value })} />
                )}
                <Close label={t('collections.Filters.remove_this_filter')} onClick={() => change(i, null)} />
              </div>
            );
          })}
          <div class="filter-tools">
            <Button disabled={filters.length >= MAX_FILTERS} onClick={() => setHalf([...half, start(all[0])].filter((f) => {
              if (!isWhole(f)) return true;
              set([...query.filter, f]);
              return false;
            }))}><Icon path={PLUS} /> {t('collections.Filters.add_a_filter')}</Button>
            {filters.length > 0 && <Button variant="ghost" onClick={() => {
              setHalf([]);
              set([]);
            }}>{t('collections.Filters.clear')}</Button>}
            <Button variant="ghost" data-close>{t('collections.Filters.done')}</Button>
          </div>
        </div>
      </Menu>
      {query.filter.length > 0 && (
        <span class="filter-chips">
          {query.filter.map((filter, i) => {
            const text = filterText(filter, all, known, persons);
            return <span class="chosen" key={i}>{text}<button type="button" aria-label={t('collections.Filters.remove_filter', { text })} onClick={() => change(i, null)}><Icon path={CROSS} size={13} /></button></span>;
          })}
        </span>
      )}
    </>
  );
}

function FilterValue({ by, value, set, people, siteId, names, learn }: {
  by: FilterField; value: Value | undefined; set: (value: Value | undefined) => void; people: Person[]; siteId: string; names: Names; learn: (choice: Choice) => void;
}) {
  const text = value === undefined || value === null ? '' : String(value);
  const label = t('collections.Filters.value_for', { name: by.name });
  if (by.kind === 'bool') {
    return <Select aria-label={label} value={text} onChange={(e) => set(e.currentTarget.value === 'true')}><option value="true">{t('collections.Filters.yes')}</option><option value="false">{t('collections.Filters.no')}</option></Select>;
  }
  if (by.kind === 'select') {
    return (
      <Select aria-label={label} value={text} onChange={(e) => set(e.currentTarget.value || undefined)}>
        <option value="">{t('collections.Filters.choose')}</option>
        {by.field?.options.options?.map((o) => <option key={o.value} value={o.value}>{o.label || o.value}</option>)}
      </Select>
    );
  }
  if (by.kind === 'person') {
    const me = globalThis.__gesso?.user;
    return (
      <Select aria-label={label} value={text} onChange={(e) => set(e.currentTarget.value || undefined)}>
        <option value="">{t('collections.Filters.choose')}</option>
        {people.map((p) => <option key={p.id} value={p.id}>{p.name}{p.id === me ? t('collections.Filters.you') : ''}</option>)}
      </Select>
    );
  }
  if (by.kind === 'ref' || by.kind === 'multiref') {
    const chosen = names.refs.get(text);
    return text ? <Button onClick={() => set(undefined)}>{chosen?.title ?? t('collections.Filters.chosen_item')} <Icon path={CROSS} size={13} /></Button> : (
      <ItemSearch siteId={siteId} slug={by.field?.options.collection ?? ''} label={label} creates={false} onPick={(choice) => {
        learn(choice);
        set(choice.id);
      }} />
    );
  }
  const kind = by.kind === 'date' || by.kind === 'datetime' || by.kind === 'moment' ? 'date' : by.kind === 'number' ? 'number' : 'text';
  return <TypedValue key={kind} kind={kind} label={label} value={text} set={(next) => set(next === '' ? undefined : kind === 'number' ? Number(next) : next)} />;
}

/** The list follows after a pause, not after each letter. */
function TypedValue({ kind, label, value, set }: { kind: 'date' | 'number' | 'text'; label: string; value: string; set: (value: string) => void }) {
  const [draft, type] = useState(value);
  const [timer, wait] = useState<ReturnType<typeof setTimeout>>();
  const common = {
    'aria-label': label, value: draft,
    onInput: (e: { currentTarget: HTMLInputElement }) => {
      const next = e.currentTarget.value;
      type(next);
      clearTimeout(timer);
      if (kind === 'date' && next && Number(next.slice(0, 4)) < 1000) return;
      wait(setTimeout(set, 350, next.trim()));
    },
  };
  return kind === 'date' ? <Input type="date" {...common} /> : kind === 'number' ? <Input type="number" step="any" {...common} /> : <Input type="text" {...common} />;
}
