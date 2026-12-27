import { sourceName } from '../canvas/names';
import type { Binding, Filter, Node } from '../state/types';
import { t } from '../words';

const COMPARED: Record<Filter['op'], string> = {
  eq: t('versions.bindings.is'),
  ne: t('versions.bindings.is_not'),
  contains: t('versions.bindings.contains'),
  gt: t('versions.bindings.is_more_than'),
  gte: t('versions.bindings.is_at_least'),
  lt: t('versions.bindings.is_less_than'),
  lte: t('versions.bindings.is_at_most'),
  empty: t('versions.bindings.is_empty'),
  not_empty: t('versions.bindings.is_filled_in'),
};

const value = (v: Filter['value']) => (v === '$current' ? t('versions.bindings.the_item_shown') : typeof v === 'boolean' ? (v ? t('pages.requestLogic.yes') : t('pages.requestLogic.no')) : String(v ?? ''));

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
    [t('versions.bindings.collection'), collection],
    [listed ? t('versions.bindings.repeats') : image ? t('versions.bindings.image_from') : t('versions.bindings.shows_field'), sourceName(props.label ?? (image ? props.src : '') ?? field) || sourceName(field)],
    [t('versions.bindings.image_description_from'), props.alt && sourceName(props.alt)],
    [t('versions.bindings.links_to'), sourceName(props.href ?? href ?? '')],
    [t('versions.bindings.date_from'), props.datetime && sourceName(props.datetime)],
    [t('versions.bindings.left_out_while_this_is'), props.shown && sourceName(props.shown)],
    [t('versions.bindings.order'), list.sort?.map(({ field: by, dir }) => sourceName(by) + (dir === 'desc' ? t('versions.bindings.last_to_first') : t('versions.bindings.first_to_last'))).join(t('versions.bindings.then'))],
    [t('versions.bindings.only_items_where'), list.filter?.map((f) => `${sourceName(f.field)} ${COMPARED[f.op]} ${value(f.value)}`.trim()).join(t('versions.bindings.and'))],
    [t('versions.bindings.items_left_out_at_the'), list.offset || undefined],
    [t('versions.bindings.items_shown'), listed ? (list.limit ?? t('versions.bindings.all')) : undefined],
    [t('versions.bindings.items_on_a_page'), list.per_page],
    [t('versions.bindings.near'), list.near ? t('versions.bindings.next_to_this_one') : undefined],
    [t('versions.bindings.text_when_nothing_matches'), list.empty],
    [t('versions.bindings.section_when_nothing_matches'), list.hide_empty ? t('versions.bindings.hidden') : undefined],
  ];
  return facts.flatMap(([what, shown]) => (shown === undefined || shown === '' ? [] : [[what, String(shown)] as [string, string]]));
}

/** The same whatever order its parts are stored in. */
const sorted = (v: unknown): unknown =>
  v && typeof v === 'object' && !Array.isArray(v)
    ? Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)]))
    : Array.isArray(v) ? v.map(sorted) : v;

export const sameBinding = (a: Binding | undefined, b: Binding | undefined): boolean => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
