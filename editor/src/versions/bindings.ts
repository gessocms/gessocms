import { sourceName } from '../canvas/names';
import type { Binding, Filter, Node } from '../state/types';

const COMPARED: Record<Filter['op'], string> = {
  eq: 'is',
  ne: 'is not',
  contains: 'contains',
  gt: 'is more than',
  gte: 'is at least',
  lt: 'is less than',
  lte: 'is at most',
  empty: 'is empty',
  not_empty: 'is filled in',
};

const value = (v: Filter['value']) => (v === '$current' ? 'the item shown' : typeof v === 'boolean' ? (v ? 'yes' : 'no') : String(v ?? ''));

/**
 * What a block shows from a collection, in the words of the panel that sets it. The names of
 * collections and fields are not known here, so their keys stand for them.
 */
export function bindingFacts({ kind, binding }: Pick<Node, 'kind' | 'binding'>): [what: string, value: string][] {
  if (!binding) return [];
  const { collection, field = '', href, props = {}, list = {} } = binding;
  const image = kind === 'image';
  const listed = kind === 'collection-list';
  const facts: [string, string | number | undefined][] = [
    ['Collection', collection],
    [listed ? 'Repeats' : image ? 'Image from' : 'Shows field', sourceName(props.label ?? (image ? props.src : '') ?? field) || sourceName(field)],
    ['Image description from', props.alt && sourceName(props.alt)],
    ['Links to', sourceName(props.href ?? href ?? '')],
    ['Date from', props.datetime && sourceName(props.datetime)],
    ['Order', list.sort?.map(({ field: by, dir }) => sourceName(by) + (dir === 'desc' ? ', last to first' : ', first to last')).join(', then ')],
    ['Only items where', list.filter?.map((f) => `${sourceName(f.field)} ${COMPARED[f.op]} ${value(f.value)}`.trim()).join(' and ')],
    ['Items left out at the start', list.offset || undefined],
    ['Items shown', listed ? (list.limit ?? 'All') : undefined],
    ['Items on a page', list.per_page],
    ['Text when nothing matches', list.empty],
    ['Section when nothing matches', list.hide_empty ? 'Hidden' : undefined],
  ];
  return facts.flatMap(([what, shown]) => (shown === undefined || shown === '' ? [] : [[what, String(shown)] as [string, string]]));
}

/** The same whatever order its parts are stored in. */
const sorted = (v: unknown): unknown =>
  v && typeof v === 'object' && !Array.isArray(v)
    ? Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)]))
    : Array.isArray(v) ? v.map(sorted) : v;

export const sameBinding = (a: Binding | undefined, b: Binding | undefined): boolean => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
