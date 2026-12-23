/** What the list of items shows: its address, columns, filters and selection. */
import { can } from '../state/role';
import type { Counts, Filter, ListQuery, Op, View, ViewQuery } from './api';
import {
  dayText, isEmpty, momentText, NO_NAMES, REVIEWS, sinceText, STATES, titleField, valueText,
  type Collection, type Field, type FieldType, type Names, type Row, type Value,
} from './model';
import type { Choice } from './model';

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
  return { q: text('q'), state: text('state'), sort: text('sort'), filter: filtersOf(params.get('filter')) };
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
  state: query.state ?? '',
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
  own('$status', 'Status', 200, false),
  own('$updated_at', 'Edited', 120),
  own('$published_at', 'Publication date', 150),
  own('$created_at', 'Created', 120),
  own('$author', 'Created by', 150, false),
  own('$slug', 'Address', 180),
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
    { key: '$author', name: 'Created by', kind: 'person', ops: ['eq', 'ne'] },
    { key: '$updated_at', name: 'Edited', kind: 'moment', ops: ['gte', 'lt'] },
    { key: '$created_at', name: 'Created', kind: 'moment', ops: ['gte', 'lt'] },
    { key: '$published_at', name: 'Publication date', kind: 'moment', ops: TIME },
    { key: '$slug', name: 'Address', kind: 'text', ops: ['contains', 'eq'] },
  ];
}

export function opName(op: Op, kind: FilterKind): string {
  const time = kind === 'date' || kind === 'datetime' || kind === 'moment';
  switch (op) {
    case 'eq': return kind === 'multiref' ? 'includes' : 'is';
    case 'ne': return kind === 'multiref' ? 'does not include' : 'is not';
    case 'contains': return 'contains';
    case 'gt': return time ? 'is after' : 'is more than';
    case 'gte': return time ? 'is on or after' : 'is at least';
    case 'lt': return time ? 'is before' : 'is less than';
    case 'lte': return time ? 'is on or before' : 'is at most';
    case 'empty': return 'is empty';
    case 'not_empty': return 'is not empty';
  }
}
export const takesValue = (op: Op) => op !== 'empty' && op !== 'not_empty';
/** Whether the server can use it, or it still waits for a value. */
export const isWhole = ({ op, value }: Filter) => !takesValue(op) || !isEmpty(value);

/** A filter in words, for its button above the table. */
export function filterText(filter: Filter, all: FilterField[], names: Names, people: ReadonlyMap<string, string>): string {
  const by = all.find((f) => f.key === filter.field);
  if (!by) return `${filter.field}: this field is gone`;
  const start = `${by.name} ${opName(filter.op, by.kind)}`;
  if (!takesValue(filter.op)) return start;
  const { value } = filter;
  const shown = by.kind === 'person' ? people.get(String(value)) ?? 'somebody else'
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
    case '$author': return row.author ?? 'Deleted account';
    case '$updated_at': return atLine(sinceText(row.updated_at, now));
    case '$created_at': return atLine(sinceText(row.created_at, now));
    case '$published_at': return row.first_published_at ? atLine(sinceText(row.first_published_at, now)) : '';
    default: return '';
  }
}

/** The state of an item, and what it waits for. */
export function statusOf(row: Pick<Row, 'state' | 'review' | 'scheduled_for'>): string[] {
  const out = [row.scheduled_for ? 'Scheduled' : STATES[row.state]];
  if (row.scheduled_for) out.push(`goes live ${momentText(row.scheduled_for)}`);
  else if (row.review && row.state !== 'published') out.push(REVIEWS[row.review].toLowerCase());
  return out;
}

export const TABS: { state: string; name: string }[] = [
  { state: '', name: 'All' },
  { state: 'draft', name: 'Drafts' },
  { state: 'scheduled', name: 'Scheduled' },
  { state: 'changed', name: 'Changed' },
  { state: 'published', name: 'Published' },
  { state: 'trashed', name: 'Trash' },
];
export const countOf = (counts: Counts | undefined, state: string): number | undefined =>
  counts && (state ? counts[state as keyof Counts] : counts.draft + counts.published + counts.changed + counts.scheduled);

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

export type BulkAction = 'publish' | 'unpublish' | 'set' | 'trash' | 'restore' | 'delete';
/** What this person can do with several items at once. */
export function bulkActions(state: string): BulkAction[] {
  if (state === 'trashed') return [...(can('delete') ? ['restore' as const] : []), ...(can('purge') ? ['delete' as const] : [])];
  return [
    ...(can('publish') ? ['publish' as const, 'unpublish' as const] : []),
    ...(can('edit') ? ['set' as const] : []),
    ...(can('delete') ? ['trash' as const] : []),
  ];
}
export const BULK: Record<BulkAction, { name: string; doing: string; done: string }> = {
  publish: { name: 'Publish', doing: 'Publishing', done: 'published' },
  unpublish: { name: 'Unpublish', doing: 'Unpublishing', done: 'taken off the site' },
  set: { name: 'Change a field', doing: 'Changing', done: 'changed' },
  trash: { name: 'Move to trash', doing: 'Moving to the trash', done: 'moved to the trash' },
  restore: { name: 'Restore', doing: 'Restoring', done: 'restored as drafts' },
  delete: { name: 'Delete forever', doing: 'Deleting', done: 'deleted' },
};

export const refsById = (list: Choice[]) => new Map(list.map((ref) => [ref.id, ref]));
