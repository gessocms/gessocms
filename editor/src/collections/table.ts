/** What the list of items shows: its address, columns, filters and selection. */
import { besideIt, stateLine } from '../publish/standing';
import { FILTERS } from '../publish/filters';
import { can, everywhere } from '../state/role';
import type { Counts, Filter, ListQuery, Op, View, ViewQuery } from './api';
import {
  dayText, isEmpty, momentText, NO_NAMES, sinceText, titleField, valueText,
  type Collection, type Field, type FieldType, type Names, type Row, type Value,
} from './model';
import type { Choice } from './model';
import { t } from '../words';

export const NO_QUERY: ListQuery = { q: '', state: '', sort: '', filter: [] };
export const LIST_KEYS = ['q', 'state', 'sort', 'filter'] as const;

const OPS: Op[] = ['eq', 'ne', 'contains', 'gt', 'gte', 'lt', 'lte', 'empty', 'not_empty'];

function filtersOf(raw: string | null): Filter[] {
  try {
    const list: unknown = JSON.parse(raw ?? '[]');
    if (!Array.isArray(list)) return [];
    return list.filter((f): f is Filter => !!f && typeof f.field === 'string' && OPS.includes(f.op)).slice(0, MAX_FILTERS);
  } catch {
    return [];
  }
}
/** The most the server takes. */
export const MAX_FILTERS = 5;

/** The list that an address asks for. */
export function queryOf(search: string): ListQuery {
  const params = new URLSearchParams(search);
  const text = (key: string) => params.get(key) ?? '';
  return { q: text('q'), state: stateOf(text('state')), sort: text('sort'), filter: filtersOf(params.get('filter')) };
}

export const isNarrowed = (query: ListQuery) => !!(query.q || query.filter.length);

/** The same query as in a saved view, without what is empty. */
export function viewQuery(query: ListQuery, columns: string[]): ViewQuery {
  const out: ViewQuery = { columns };
  if (query.q) out.q = query.q;
  if (query.state) out.state = query.state;
  if (query.sort) out.sort = query.sort;
  if (query.filter.length) out.filter = query.filter;
  return out;
}
export const fromView = ({ query }: View): ListQuery => ({
  q: query.q ?? '',
  state: stateOf(query.state ?? ''),
  sort: query.sort ?? '',
  filter: query.filter ?? [],
});

/** A column: a field, or something every item has. */
export interface Column {
  key: string;
  name: string;
  /** For `grid-template-columns`, and the least it takes. */
  width: string;
  least: number;
  sorts: boolean;
  field?: Field;
}

const UNSORTED: FieldType[] = ['richtext', 'image', 'gallery', 'file', 'multiref', 'repeater', 'json'];
const FIXED: Partial<Record<FieldType, number>> = { bool: 110, number: 110, date: 130, datetime: 190, image: 84, color: 110 };

const own = (key: string, name: string, least: number, sorts = true): Column => ({ key, name, width: `${least}px`, least, sorts });
const OWN: Column[] = [
  own('$status', t('collections.table.status'), 236, false),
  own('$updated_at', t('collections.table.edited'), 120),
  own('$published_at', t('collections.table.publication_date'), 150),
  own('$created_at', t('collections.table.created'), 120),
  own('$author', t('collections.table.created_by'), 150, false),
  own('$slug', t('collections.table.address'), 180),
];

/** Every column that can be shown beside the title. */
export function columnsOf(collection: Collection): Column[] {
  const title = titleField(collection);
  const fields = collection.fields
    .filter((field) => field !== title)
    .map((field): Column => {
      const fixed = FIXED[field.type];
      const least = Math.max(fixed ?? 150, Math.min(field.name.length * 8 + 48, 220));
      return { key: field.key, name: field.name, width: fixed ? `${least}px` : `minmax(${least}px, 1fr)`, least, sorts: !UNSORTED.includes(field.type), field };
    });
  return [OWN[0], ...fields, ...OWN.slice(1)];
}

/** What says most in a table, before anybody chose. */
const TELLING: FieldType[] = ['ref', 'select', 'date', 'datetime', 'multiref', 'number', 'image', 'bool', 'text', 'email', 'url'];
export function usualColumns(collection: Collection): string[] {
  const title = titleField(collection);
  const best = collection.fields
    .filter((f) => f !== title && TELLING.includes(f.type))
    .sort((a, b) => TELLING.indexOf(a.type) - TELLING.indexOf(b.type))
    .slice(0, 3);
  return ['$status', ...collection.fields.filter((f) => best.includes(f)).map((f) => f.key), '$updated_at'];
}

/** The columns with these keys, in the order of the keys. Fields that are gone are left out. */
export function chosenColumns(all: Column[], keys: string[]): Column[] {
  return keys.flatMap((key) => all.find((c) => c.key === key) ?? []);
}

export interface Sort {
  key: string;
  down: boolean;
}
export const sortOf = (sort: string): Sort => ({ key: sort.replace(/^-/, ''), down: sort.startsWith('-') });
/** The next order when somebody presses the head of a column: up, down, then the usual one. */
export function nextSort(current: string, key: string): string {
  const { key: now, down } = sortOf(current);
  const first = key.endsWith('_at') ? '-' + key : key;
  if (now !== key) return first;
  const second = first === key ? '-' + key : key;
  return (down ? '-' : '') + now === first ? second : '';
}

const YES_NO: Op[] = ['eq'];
const TEXT: Op[] = ['contains', 'eq', 'ne', 'empty', 'not_empty'];
const AMOUNT: Op[] = ['eq', 'ne', 'gt', 'gte', 'lt', 'lte', 'empty', 'not_empty'];
const TIME: Op[] = ['gte', 'lt', 'empty', 'not_empty'];
const ONE_OF: Op[] = ['eq', 'ne', 'empty', 'not_empty'];
const PRESENT: Op[] = ['not_empty', 'empty'];

export type FilterKind = FieldType | 'person' | 'moment';
export interface FilterField {
  key: string;
  name: string;
  kind: FilterKind;
  ops: Op[];
  field?: Field;
}

function opsFor(type: FieldType): Op[] {
  switch (type) {
    case 'bool': return YES_NO;
    case 'number': return AMOUNT;
    case 'date': return ['eq', ...TIME];
    case 'datetime': return TIME;
    case 'select': case 'ref': case 'multiref': return ONE_OF;
    case 'text': case 'longtext': case 'url': case 'email': case 'color': return TEXT;
    default: return PRESENT;
  }
}

/** What a list can be filtered by. */
export function filterFields(collection: Collection): FilterField[] {
  return [
    ...collection.fields.map((field) => ({ key: field.key, name: field.name, kind: field.type, ops: opsFor(field.type), field })),
    { key: '$author', name: t('collections.table.created_by'), kind: 'person', ops: ['eq', 'ne'] },
    { key: '$updated_at', name: t('collections.table.edited'), kind: 'moment', ops: ['gte', 'lt'] },
    { key: '$created_at', name: t('collections.table.created'), kind: 'moment', ops: ['gte', 'lt'] },
    { key: '$published_at', name: t('collections.table.publication_date'), kind: 'moment', ops: TIME },
    { key: '$slug', name: t('collections.table.address'), kind: 'text', ops: ['contains', 'eq'] },
  ];
}

export function opName(op: Op, kind: FilterKind): string {
  const time = kind === 'date' || kind === 'datetime' || kind === 'moment';
  switch (op) {
    case 'eq': return kind === 'multiref' ? t('collections.table.includes') : t('collections.table.is');
    case 'ne': return kind === 'multiref' ? t('collections.table.does_not_include') : t('collections.table.is_not');
    case 'contains': return t('collections.table.contains');
    case 'gt': return time ? t('collections.table.is_after') : t('collections.table.is_more_than');
    case 'gte': return time ? t('collections.table.is_on_or_after') : t('collections.table.is_at_least');
    case 'lt': return time ? t('collections.table.is_before') : t('collections.table.is_less_than');
    case 'lte': return time ? t('collections.table.is_on_or_before') : t('collections.table.is_at_most');
    case 'empty': return t('collections.table.is_empty');
    case 'not_empty': return t('collections.table.is_not_empty');
  }
}
export const takesValue = (op: Op) => op !== 'empty' && op !== 'not_empty';
/** Whether the server can use it, or it still waits for a value. */
export const isWhole = ({ op, value }: Filter) => !takesValue(op) || !isEmpty(value);

/** A filter in words, for its button above the table. */
export function filterText(filter: Filter, all: FilterField[], names: Names, people: ReadonlyMap<string, string>): string {
  const by = all.find((f) => f.key === filter.field);
  if (!by) return t('collections.table.this_field_is_gone', { field: filter.field });
  const start = `${by.name} ${opName(filter.op, by.kind)}`;
  if (!takesValue(filter.op)) return start;
  const { value } = filter;
  const shown = by.kind === 'person' ? people.get(String(value)) ?? t('collections.table.somebody_else')
    : by.kind === 'moment' || by.kind === 'datetime' ? dayOrMoment(value)
    : by.field ? valueText(by.field, value, names) : String(value);
  return `${start} ${shown}`;
}
const dayOrMoment = (value: Value | undefined) =>
  /^\d{4}-\d\d-\d\d$/.test(String(value)) ? dayText(String(value)) : momentText(String(value));

const atLine = (text: string) => text[0].toUpperCase() + text.slice(1);
/** What a row says in a column, in words. */
export function cellText(column: Column, row: Row, names: Names = NO_NAMES, now = Date.now()): string {
  if (column.field) return valueText(column.field, row.data[column.key], names).replace(/\n/g, ' · ');
  switch (column.key) {
    case '$status': return statusOf(row).join(', ');
    case '$slug': return row.slug;
    case '$author': return row.author ?? t('collections.table.deleted_account');
    case '$updated_at': return atLine(sinceText(row.updated_at, now));
    case '$created_at': return atLine(sinceText(row.created_at, now));
    case '$published_at': return row.first_published_at ? atLine(sinceText(row.first_published_at, now)) : '';
    default: return '';
  }
}

/** The state of an item, and what is said beside it. */
export const statusOf = ({ state, standing }: Pick<Row, 'state' | 'standing'>): string[] =>
  state === 'trashed' ? [t('publish.states.trashed')] : [stateLine(standing), ...besideIt(standing)];

export const TABS = (['', 'live', 'changed', 'approved', 'scheduled', 'draft', 'trashed'] as const).map((state) => ({ state: state as string, name: FILTERS[state] }));
/** Links from before said `published` for what is live. */
export const stateOf = (text: string): string => (text === 'published' ? 'live' : text);
export const countOf = (counts: Counts | undefined, state: string): number | undefined =>
  counts && counts[(state || 'total') as keyof Counts];

/** Rows that are chosen: some of them, or all that match except some. */
export interface Selection {
  all: boolean;
  ids: ReadonlySet<string>;
}
export const NONE: Selection = { all: false, ids: new Set() };
export const isChosen = ({ all, ids }: Selection, id: string) => all !== ids.has(id);
export const chosenCount = ({ all, ids }: Selection, total: number) => (all ? Math.max(0, total - ids.size) : ids.size);
export function choose(selection: Selection, ids: string[], on: boolean): Selection {
  const next = new Set(selection.ids);
  for (const id of ids) {
    if (on !== selection.all) next.add(id);
    else next.delete(id);
  }
  return { all: selection.all, ids: next };
}

/** Rows between these pixels of the table, with some around them so that scrolling shows no gaps. */
export function visibleRows(top: number, bottom: number, height: number, total: number, around = 8): [number, number] {
  const from = Math.max(0, Math.floor(top / height) - around);
  const to = Math.min(total, Math.ceil(bottom / height) + around);
  return from < to ? [from, to] : [0, 0];
}

export type BulkAction = 'publish' | 'unpublish' | 'set' | 'release' | 'trash' | 'restore' | 'delete';
/** What this person can do with several items at once. */
export function bulkActions(state: string): BulkAction[] {
  if (state === 'trashed') return [...(can('delete') ? ['restore' as const] : []), ...(can('purge') ? ['delete' as const] : [])];
  return [
    ...(can('publish') ? ['publish' as const, 'unpublish' as const] : []),
    ...(can('edit') ? ['set' as const] : []),
    ...(can('edit') && everywhere() ? ['release' as const] : []),
    ...(can('delete') ? ['trash' as const] : []),
  ];
}
export const BULK: Record<BulkAction, { name: string; doing: string; done: string }> = {
  publish: { name: t('collections.table.publish'), doing: t('collections.table.publishing'), done: t('collections.table.published') },
  unpublish: { name: t('collections.table.unpublish'), doing: t('collections.table.unpublishing'), done: t('collections.table.taken_off_the_site') },
  set: { name: t('collections.table.change_a_field'), doing: t('collections.table.changing'), done: t('collections.table.changed') },
  // Its dialog says the rest.
  release: { name: t('collections.table.put_in_a_release'), doing: '', done: '' },
  trash: { name: t('collections.table.move_to_trash'), doing: t('collections.table.moving_to_the_trash'), done: t('collections.table.moved_to_the_trash') },
  restore: { name: t('collections.table.restore'), doing: t('collections.table.restoring'), done: t('collections.table.restored_as_drafts') },
  delete: { name: t('collections.table.delete_forever'), doing: t('collections.table.deleting'), done: t('collections.table.deleted') },
};

export const refsById = (list: Choice[]) => new Map(list.map((ref) => [ref.id, ref]));
