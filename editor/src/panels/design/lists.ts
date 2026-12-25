import type { Binding, Filter, FilterOp, ListSettings, Node, Op, Page, SortKey } from '../../state';
import { bindPart, describeSource, partsOf, partSource, sourcesFor, type Scope } from './bind';
import type { Collection, Field } from './collections';
import { applyLayout } from './layouts';
import { t } from '../../words';

/** Most items one list may show, as in gesso-core. */
export const MAX_ITEMS = 1000;
export const MAX_PER_PAGE = 200;
export const MAX_SORT = 3;
export const MAX_FILTERS = 5;

// --- where a list gets its entries --------------------------------------------

/** Fields with several values, which a list can go through. */
export const SEVERAL = ['multiref', 'gallery', 'repeater'];

export interface ListSource {
  /** `posts` for a collection, `posts.tags` for a field of the item around the list. */
  value: string;
  name: string;
}

/** What a list can repeat at its place: a collection, or values of the item around it. */
export function listSources(scopes: readonly Scope[], all: readonly Collection[], nested: boolean): { fields: ListSource[]; collections: ListSource[] } {
  const fields = scopes.flatMap(({ collection, row }) =>
    collection.fields.flatMap((f) =>
      SEVERAL.includes(f.type) && f !== row
        ? [{ value: `${collection.slug}.${f.key}`, name: t('panels.design.lists.of_this', { name: f.name, singular: collection.singular.toLowerCase() }) }]
        : [],
    ),
  );
  // A whole collection inside another list would repeat for every item, so it is not published.
  return { fields, collections: nested ? [] : all.map((c) => ({ value: c.slug, name: c.name })) };
}

export const listSource = ({ binding }: Pick<Node, 'binding'>): string =>
  binding ? binding.collection + (binding.field ? '.' + binding.field : '') : '';

/** The item the blocks in a list read, once the list repeats `value`. */
export function scopeOf(value: string, all: readonly Collection[]): Scope | undefined {
  const [slug, key] = value.split('.');
  const collection = all.find((c) => c.slug === slug);
  const row = collection?.fields.find((f) => f.key === key);
  if (row?.type === 'multiref') {
    const target = all.find((c) => c.slug === row.options.collection);
    return target && { collection: target, listed: true };
  }
  return collection && { collection, listed: true, ...(row && { row }) };
}

/** Point a list at other entries. Blocks inside keep the fields that are there as well. */
export function chooseSource(list: Node, value: string, all: readonly Collection[]): Op[] {
  const scope = scopeOf(value, all);
  if (!scope) return [];
  const [slug, field] = value.split('.');
  const next = scope.collection;
  const before = list.binding?.list;
  const settings: ListSettings = { ...before };
  // How items are chosen and sorted depends on their fields.
  if (list.binding?.collection !== slug || field) delete settings.sort, delete settings.filter;
  const binding: Binding = { collection: slug, ...(field && { field }), ...(Object.keys(settings).length && { list: settings }) };
  const ops: Op[] = [{ op: 'set_binding', id: list.id, binding }];
  const visit = (node: Node) => {
    // The blocks of a list inside this one belong to that one.
    if (node.kind === 'collection-list') return;
    if (node.binding) {
      let kept: Node = { ...node, binding: undefined } as Node;
      for (const part of partsOf(node.kind)) {
        const source = partSource(node, part);
        const found = source && sourcesFor(part, node.kind, scope, all).flatMap((g) => g.sources)
          .find((s) => s.source === source || (source === next.titleField && s.source === '$title'));
        if (!found) continue;
        const op = bindPart(kept, part, next.slug, found)[0];
        if (op.op === 'set_binding') kept = { ...kept, binding: op.binding ?? undefined } as Node;
      }
      ops.push({ op: 'set_binding', id: node.id, binding: kept.binding ?? null });
    }
    node.children.forEach(visit);
  };
  list.children.forEach(visit);
  if (!list.children.length) ops.push(...applyLayout({ ...list, binding }, scope));
  return ops;
}

// --- settings -------------------------------------------------------------------

/** Change some settings of a list. Undefined, and nothing in a sort or filter, removes one. */
export function setList(list: Node, change: ListSettings): Op[] {
  if (!list.binding) return [];
  const { list: before, ...binding } = list.binding;
  const next = Object.fromEntries(
    Object.entries({ ...before, ...change }).filter(([, v]) => v !== undefined && v !== '' && !(Array.isArray(v) && !v.length)),
  ) as ListSettings;
  if (JSON.stringify(next) === JSON.stringify(before ?? {})) return [];
  return [{ op: 'set_binding', id: list.id, binding: Object.keys(next).length ? { ...binding, list: next } : binding }];
}

/** A whole number from a field that may be empty. */
export function count(value: string, min: number, max: number): number | undefined {
  const n = Math.round(Number(value));
  return value.trim() && Number.isFinite(n) ? Math.min(Math.max(n, min), max) : undefined;
}

/** The list that is already spread over pages. A page can have one. */
export function pagedList(root: Node): Node | undefined {
  if (root.binding?.list?.per_page) return root;
  for (const child of root.children) {
    const found = pagedList(child);
    if (found) return found;
  }
  return undefined;
}

export interface Column {
  source: string;
  name: string;
  type: string;
  field?: Field;
}

const SORTS = ['text', 'longtext', 'number', 'date', 'datetime', 'bool', 'select', 'url', 'email', 'ref'];
const FILTERS = [...SORTS, 'multiref', 'image', 'gallery', 'file', 'color'];

const column = (source: string, collection: Collection): Column => {
  const { name, type } = describeSource(source, collection, [])!;
  return { source, name, type };
};

/** What the items of a collection can be sorted by. */
export function sortColumns(collection: Collection): Column[] {
  return [
    column('$title', collection),
    column('$published_at', collection),
    column('$updated_at', collection),
    { source: '$position', name: t('panels.design.lists.order_set_by_hand'), type: 'position' },
    ...collection.fields
      .filter((f) => SORTS.includes(f.type) && f.key !== collection.titleField)
      .map((f) => ({ source: f.key, name: f.name, type: f.type, field: f })),
  ];
}

export function filterColumns(collection: Collection): Column[] {
  return [
    ...collection.fields
      .filter((f) => FILTERS.includes(f.type))
      .map((f) => ({ source: f.key, name: f.name, type: f.type, field: f })),
    { source: '$published_at', name: t('panels.design.lists.date_published'), type: 'datetime' },
    { source: '$slug', name: t('panels.design.lists.the_item_itself'), type: 'item', field: { key: '$slug', name: t('panels.design.lists.item'), type: 'item', options: { collection: collection.slug } } },
  ];
}

/** The two directions, in words that suit what is sorted. */
export function directions(type: string | undefined): [asc: string, desc: string] {
  if (type === 'date' || type === 'datetime') return [t('panels.design.lists.oldest_first'), t('panels.design.lists.newest_first')];
  if (type === 'number') return [t('panels.design.lists.lowest_first'), t('panels.design.lists.highest_first')];
  if (type === 'bool') return [t('panels.design.lists.no_first'), t('panels.design.lists.yes_first')];
  if (type === 'position') return [t('panels.design.lists.first_to_last'), t('panels.design.lists.last_to_first')];
  return [t('panels.design.lists.a_to_z'), t('panels.design.lists.z_to_a')];
}

export const newSort = (column: Column): SortKey => ({
  field: column.source,
  dir: column.type === 'date' || column.type === 'datetime' ? 'desc' : 'asc',
});

const FILLED: [FilterOp, string][] = [['not_empty', t('panels.design.lists.is_filled_in')], ['empty', t('panels.design.lists.is_empty')]];

/** How a filter can compare a type of field. The first is what a new filter starts with. */
export function comparisons(type: string): [FilterOp, string][] {
  switch (type) {
    case 'text': case 'longtext': case 'url': case 'email': case 'color':
      return [['contains', t('panels.design.lists.contains')], ['eq', t('panels.design.lists.is')], ['ne', t('panels.design.lists.is_not')], ...FILLED];
    case 'number':
      return [['eq', t('panels.design.lists.is')], ['ne', t('panels.design.lists.is_not')], ['gt', t('panels.design.lists.is_more_than')], ['gte', t('panels.design.lists.is_at_least')], ['lt', t('panels.design.lists.is_less_than')], ['lte', t('panels.design.lists.is_at_most')], ...FILLED];
    case 'date': case 'datetime':
      return [['gte', t('panels.design.lists.is_on_or_after')], ['gt', t('panels.design.lists.is_after')], ['lte', t('panels.design.lists.is_on_or_before')], ['lt', t('panels.design.lists.is_before')], ...FILLED];
    case 'bool':
      return [['eq', t('panels.design.lists.is')]];
    case 'item':
      return [['ne', t('panels.design.lists.is_not')], ['eq', t('panels.design.lists.is')]];
    case 'select': case 'ref': case 'multiref':
      return [['eq', type === 'multiref' ? t('panels.design.lists.has') : t('panels.design.lists.is')], ['ne', type === 'multiref' ? t('panels.design.lists.does_not_have') : t('panels.design.lists.is_not')], ...FILLED];
    default:
      return FILLED;
  }
}

export const takesValue = (op: FilterOp): boolean => op !== 'empty' && op !== 'not_empty';

/** Whether a filter can compare with the item that a template shows. */
export function comparesCurrent({ field, type }: Column, page: Pick<Page, 'collectionId'>, all: readonly Collection[]): boolean {
  const target = all.find((c) => c.slug === field?.options.collection);
  return ['ref', 'multiref', 'item'].includes(type) && !!target && target.id === page.collectionId;
}

/** The value of a filter as it is stored. Undefined while it is not complete. */
export function filterValue(column: Column, op: FilterOp, typed: string): Filter | undefined {
  const base = { field: column.source, op };
  if (!takesValue(op)) return base;
  if (typed === '') return undefined;
  if (column.type === 'number') return Number.isFinite(Number(typed)) ? { ...base, value: Number(typed) } : undefined;
  if (column.type === 'bool') return { ...base, value: typed === 'true' };
  return { ...base, value: typed };
}
