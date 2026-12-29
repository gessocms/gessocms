/** Calls for collections and items. */
export { collectionsChanged, onCollections } from './changed';
import { request } from '../api/request';
import type { Choice, Collection, Data, Field, FieldOptions, FieldType, ItemDoc, Kit, Row, Settings, Value } from './model';
import { LANGUAGE } from '../words/speak';
import type { MediaItem } from '../media/api';
import type { ApprovalState } from '../pages/Approval';
import type { Asked } from '../publish/Ask';
import type { Along, NamedDraft, Others, Planned } from '../publish/checks';
import type { Standing } from '../state/types';
import type { Done, With } from '../publish/subject';

type Extra = Record<string, string> | undefined;
const at = encodeURIComponent;
const post = <T>(path: string, body: unknown = {}, headers?: Extra) => request<T>(path, { method: 'POST', body, headers });
const patch = <T>(path: string, body: unknown, headers?: Extra) => request<T>(path, { method: 'PATCH', body, headers });
const remove = (path: string, headers?: Extra) => request<void>(path, { method: 'DELETE', headers });

export const listCollections = (site: string, signal?: AbortSignal) =>
  request<{ collections: Collection[] }>(`/sites/${at(site)}/collections`, { signal }).then((r) => r.collections);
export const getCollection = (id: string, signal?: AbortSignal) => request<Collection>(`/collections/${at(id)}`, { signal });
export const listKits = (signal?: AbortSignal) => request<{ kits: Kit[] }>(`/kits?language=${LANGUAGE}`, { signal }).then((r) => r.kits);

export interface CollectionInput {
  name: string;
  singular_name?: string;
  kit?: string;
  /** Also make the collections that fields of the kit point into. */
  related?: boolean;
  /** Also make the design of its pages and a page that lists them. */
  pages?: boolean;
}
export const createCollection = (site: string, body: CollectionInput) =>
  post<Collection>(`/sites/${at(site)}/collections`, { ...body, language: LANGUAGE });

export interface CollectionPatch {
  name?: string;
  singular_name?: string;
  description?: string;
  route?: string | null;
  template_page_id?: string | null;
  title_field?: string | null;
  /** Those that are left out stay as they are. */
  settings?: Partial<Omit<Settings, 'seo'>> & { seo?: Partial<Settings['seo']> };
}
export const patchCollection = (id: string, body: CollectionPatch, extra?: Extra) =>
  patch<Collection>(`/collections/${at(id)}`, body, extra);
export const duplicateCollection = (id: string, name?: string) => post<Collection>(`/collections/${at(id)}/duplicate`, { name });
export const deleteCollection = (id: string, extra?: Extra) => remove(`/collections/${at(id)}`, extra);
export const orderCollections = (site: string, ids: string[]) =>
  request<void>(`/sites/${at(site)}/collections/order`, { method: 'PUT', body: { ids } });

export interface FieldInput {
  name: string;
  key?: string;
  type: FieldType;
  required?: boolean;
  help?: string;
  options?: FieldOptions;
}
export const createField = (collection: string, body: FieldInput, extra?: Extra) =>
  post<Field>(`/collections/${at(collection)}/fields`, body, extra);
export const patchField = (id: string, body: Partial<FieldInput> & { accept_loss?: boolean }, extra?: Extra) =>
  patch<Field>(`/fields/${at(id)}`, body, extra);
export const deleteField = (id: string, extra?: Extra) => remove(`/fields/${at(id)}`, extra);
export const orderFields = (collection: string, ids: string[], extra?: Extra) =>
  request<Collection>(`/collections/${at(collection)}/fields/order`, { method: 'PUT', body: { ids }, headers: extra });

/** A page that draws one item of a collection. */
export interface Template {
  id: string;
  title: string;
  status?: string;
}
export const listTemplates = (collection: string, signal?: AbortSignal) =>
  request<{ templates: Template[] }>(`/collections/${at(collection)}/templates`, { signal }).then((r) => r.templates);
export const createTemplate = (collection: string, title?: string) => post<Template>(`/collections/${at(collection)}/templates`, { title, language: LANGUAGE });

export type Op = 'eq' | 'ne' | 'contains' | 'gt' | 'gte' | 'lt' | 'lte' | 'empty' | 'not_empty';
export interface Filter {
  field: string;
  op: Op;
  value?: Value;
}
/** What a list shows, as it stands in its address. */
export interface ListQuery {
  q: string;
  state: string;
  sort: string;
  filter: Filter[];
}

export function listParams({ q, state, sort, filter }: ListQuery): URLSearchParams {
  const out = new URLSearchParams();
  if (q.trim()) out.set('q', q.trim());
  if (state) out.set('state', state);
  if (sort) out.set('sort', sort);
  if (filter.length) out.set('filter', JSON.stringify(filter));
  return out;
}

/** `live` is everything visitors see. A live item with a planned change counts as live, changed and scheduled. */
export type Counts = Record<Row['state'] | 'live' | 'approved' | 'scheduled' | 'total', number>;
export interface Rows {
  rows: Row[];
  total: number;
  counts?: Counts;
  refs: Choice[];
  media: MediaItem[];
}
export function listRows(
  collection: string,
  query: ListQuery,
  more: { offset?: number; limit?: number; counts?: boolean; fields?: string[] },
  signal?: AbortSignal,
): Promise<Rows> {
  const params = listParams(query);
  if (more.offset) params.set('offset', String(more.offset));
  if (more.limit) params.set('limit', String(more.limit));
  if (more.counts === false) params.set('counts', 'false');
  if (more.fields) params.set('fields', more.fields.join(',') || '-');
  return request<Rows>(`/collections/${at(collection)}/rows?${params}`, { signal });
}
export const csvUrl = (collection: string, query: ListQuery) =>
  `/api/editor/collections/${at(collection)}/items.csv?${listParams(query)}`;

export interface Place {
  /** Where the item is in the list, from 1. 0: it is not in it. */
  number: number;
  total: number;
  previous: Choice | null;
  next: Choice | null;
}
export function placeOf(collection: string, item: string, query: ListQuery, signal?: AbortSignal): Promise<Place> {
  const params = listParams(query);
  params.set('item', item);
  return request<Place>(`/collections/${at(collection)}/place?${params}`, { signal });
}

export interface Found {
  id: string;
  collectionId: string;
  title: string;
  slug: string;
  /** Where visitors find it, or will. Null without pages. */
  path: string | null;
  state: Row['state'];
  standing: Standing;
  updatedAt: number;
  /** What its language is called, on a site with several. */
  language?: string;
}
export const findItems = (site: string, q: string, limit: number, signal?: AbortSignal) =>
  request<{ items: Found[] }>(`/sites/${at(site)}/find?${new URLSearchParams({ q, limit: String(limit) })}`, { signal }).then(
    (r) => r.items,
  );

export interface Address {
  /** The text as an address spells it. It may be taken. */
  wanted: string;
  problem: string | null;
  /** A free one close to it. */
  slug: string;
  path: string | null;
}
export const checkAddress = (collection: string, text: string, item: string, signal?: AbortSignal) =>
  request<Address>(`/collections/${at(collection)}/address?${new URLSearchParams({ text, item })}`, { signal });

/** Items to choose from in the collection with this slug. */
export function pickItems(site: string, slug: string, q: string, after: string | null, signal?: AbortSignal) {
  const params = new URLSearchParams({ collection: slug, q, limit: '30' });
  if (after) params.set('after', after);
  return request<{ items: Choice[]; next: string | null }>(`/sites/${at(site)}/items?${params}`, { signal });
}

export const getItem = (id: string, signal?: AbortSignal) => request<ItemDoc>(`/items/${at(id)}`, { signal });
export const createItem = (collection: string, data: Data) => post<ItemDoc>(`/collections/${at(collection)}/items`, { data });
export const duplicateItem = (id: string) => post<ItemDoc>(`/items/${at(id)}/duplicate`);
/** Ask for a review of the draft, exactly as the server has it now: somebody in particular, or everybody who may approve. */
export async function sendForReview(id: string, note = '', { reviewers, due }: Asked = { reviewers: [], due: '' }): Promise<ApprovalState> {
  const path = `/items/${at(id)}/approval`;
  const { revision } = await request<ApprovalState>(path);
  return post<ApprovalState>(path, { action: 'submit', revision, note, reviewers, due_on: due || null });
}
/** Publish a draft, and the drafts in `also` in the same step, as somebody was shown them. */
export const publishItem = (id: string, { seen, also, menu, languages }: With, extra?: Extra) =>
  post<Done>(`/items/${at(id)}/publish`, { seen, with: also, menu, languages }, extra);
/** `plan` is the date it is planned for, as somebody was told. That ends. */
const planned = (plan?: string) => (plan ? 'plan=' + encodeURIComponent(plan) : '');
export const unpublishItem = (id: string, plan?: string, extra?: Extra) => post<Done>(`/items/${at(id)}/unpublish?${planned(plan)}`, {}, extra);
/** Make the draft what visitors see. Answers with the draft and the change that undo takes back. */
export const itemBackToLive = (id: string, seen: Record<string, unknown>) =>
  post<{ draft: ItemDoc; changeId: string | null }>(`/items/${at(id)}/back-to-live`, seen);
export const undoItemChange = (site: string, id: string, change: string, seen: Record<string, unknown>) =>
  post(`/sites/${at(site)}/items/${at(id)}/changes/${at(change)}/undo`, seen);
export const trashItem = (id: string, detach: boolean, plan?: string, extra?: Extra) =>
  remove(`/items/${at(id)}?${[detach && 'detach=true', planned(plan)].filter(Boolean).join('&')}`, extra);
export const restoreItem = (id: string) => post<ItemDoc>(`/items/${at(id)}/restore`);
export const purgeItem = (id: string) => remove(`/items/${at(id)}/permanent`);

/** An item that points at another one. */
export interface Referrer {
  id: string;
  title: string;
  collection: string;
  field: string;
  /** Its published version does so too. */
  live: boolean;
}
export const referrersOf = (id: string, signal?: AbortSignal) =>
  request<{ referrers: Referrer[] }>(`/items/${at(id)}/references`, { signal }).then((r) => r.referrers);

export type BulkAction = 'set' | 'publish' | 'unpublish' | 'trash' | 'restore' | 'delete';
export interface BulkResult {
  done: number;
  failed: number;
  results: { id: string; ok: boolean; error?: { error?: string; message?: string; plan?: string } }[];
  /** What went out with them. */
  with?: BulkResult['results'];
}
/** What to say about an item that somebody chose to publish. */
export interface Chosen {
  id: string;
  title: string;
  seen: string;
  waiting: Others[];
  plan: Planned | null;
  review: boolean;
  /** Came with the starter, and nobody has changed it. */
  sample?: boolean;
}
/** The drafts that visitors would miss when these items go live, without those that are `known`. */
export const draftsFor = (collection: string, ids: string[], known: string[] = []) =>
  post<{ drafts: NamedDraft[]; chosen: Chosen[] }>(`/collections/${at(collection)}/items/drafts`, { ids, known });
export const bulk = (
  collection: string,
  body: { action: BulkAction; ids: string[]; set?: Data; unset?: string[]; add?: Data; remove?: Data; detach?: boolean; with?: Along[]; seen?: Record<string, string>; plans?: Record<string, string> },
  extra?: Extra,
) => post<BulkResult>(`/collections/${at(collection)}/items/bulk`, body, extra);
export const orderItems = (collection: string, ids: string[], after?: string, extra?: Extra) =>
  request<void>(`/collections/${at(collection)}/items/order`, { method: 'PUT', body: { ids, after }, headers: extra });

export interface ViewQuery {
  q?: string;
  state?: string;
  sort?: string;
  filter?: Filter[];
  columns?: string[];
}
export interface View {
  id: string;
  name: string;
  shared: boolean;
  mine: boolean;
  query: ViewQuery;
}
export const listViews = (collection: string, signal?: AbortSignal) =>
  request<{ views: View[] }>(`/collections/${at(collection)}/views`, { signal }).then((r) => r.views);
export const createView = (collection: string, body: { name: string; shared: boolean; query: ViewQuery }) =>
  post<View>(`/collections/${at(collection)}/views`, body);
export const patchView = (id: string, body: { name?: string; shared?: boolean; query?: ViewQuery }) => patch<View>(`/views/${at(id)}`, body);
export const deleteView = (id: string) => remove(`/views/${at(id)}`);
