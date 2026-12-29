/** What the server says about the locations of a site, and what head office changes there. */
import { request } from '../api/request';
import type { Field, Value } from '../collections/model';
import { withApproval, type Change as Asked, type ChangeKind } from '../pages/approvals';
import { announce } from '../ui/notice';
import { t } from '../words';

export interface Where {
  how: 'all' | 'except' | 'only';
  groups?: string[];
  places?: string[];
}
export const ALL: Where = { how: 'all' };

export interface Row {
  id: string;
  name: string;
  address: string;
  town: string;
  path: string | null;
  groups: string[];
  state: 'live' | 'waiting' | 'draft';
  own: number;
  added: number;
  pages: number;
}
export interface Group { id: string; name: string; count: number }
export interface List { collection: string; name: string; one: string; kind: 'services' | 'offers' | 'pages'; own_pages: boolean }
export interface Rules { ask: boolean; own_services: boolean; own_pages: boolean; own_prices: boolean }
export interface Overview {
  on: boolean;
  head: boolean;
  collection: { id: string; name: string; singular_name: string; template: string | null } | null;
  fields: Field[];
  rules: Rules;
  lists: List[];
  groups: Group[];
  rows: Row[];
  own_in: Record<string, number>;
  requests: number;
  trial: string[] | null;
}

export type Kind = 'text' | 'picture' | 'both' | 'button' | 'notice';
export interface Section {
  id: string;
  at?: string;
  kind: Kind;
  title?: string;
  text?: string;
  src?: string;
  alt?: string;
  label?: string;
  href?: string;
}
export interface Parts {
  own?: Record<string, Record<string, string>>;
  added?: Section[];
  pages?: { slug: string; title: string; sections: Section[] }[];
}

export type Mode = 'keep' | 'replace' | 'add';
export type Act =
  | { does: 'field'; field: string; value: Value | null; mode: Mode }
  | { does: 'price'; entry: string; price: string; mode: Mode }
  | { does: 'section'; section: Section }
  | { does: 'same'; blocks: string[] };

export interface NewChange {
  title: string;
  act: Act;
  where: Where;
  few?: string[] | null;
  from?: string | null;
  until?: string | null;
  /** Texts with names in braces that no location knows, on purpose. */
  as_it_is?: boolean;
}
export interface Change extends NewChange {
  id: string;
  /** `hidden`: the place of its section is gone, so nobody sees it. */
  state: 'few' | 'planned' | 'online' | 'hidden' | 'ended' | 'back';
  live: number;
  /** Those that get it, of the `reach` that it was made for. */
  of: number;
  reach: number;
  own: number;
  by: string | null;
  at: number;
}
export interface Look {
  of: number;
  names: string[];
  own: { id: string; name: string; value: Value }[];
  own_count: number;
  keeps: boolean;
  show: { id: string; name: string }[];
  /** Values that a text names and some of them do not have. */
  lacks?: { name: string; count: number; names: string[] }[];
  /** Names in braces that no location has, and the one that was meant. */
  unknown?: { name: string; near: string | null }[];
  /** The page of the service itself, for a new price. */
  page?: { path: string; price: string; changes: boolean } | null;
  /** No page that visitors have shows this field. */
  nowhere?: boolean;
  /** Somebody else has to approve it. */
  review?: boolean;
}

export interface Offered {
  id: string;
  title: string;
  kind: List['kind'];
  collection: string;
  owner: string | null;
  where: Where;
  live: boolean;
  price: string;
}
export interface Offer { offered?: boolean | null; from_day?: string | null; price?: string | null; note?: string | null }
export interface Offers { entries: Offered[]; offers: Record<string, Record<string, Offer>> }

export interface Question {
  id: string;
  location: string;
  location_id: string;
  title: string | null;
  offered: boolean;
  reason: string;
  from_day: string | null;
  status: 'open' | 'approved' | 'declined';
  asked_name: string | null;
  asked_at: number;
  answer: string;
}

export interface Free { id: string; kind: string; says: Record<string, string>; under: string | null }
export interface Place { id: string; name: string | null }
export interface One {
  id: string;
  name: string;
  path: string | null;
  free: Free[];
  places: Place[];
  offered: { id: string; title: string; kind: List['kind']; summary: string; price: string; on: boolean; own: Offer | null; asked: Question | null }[];
  own: { id: string; title: string; kind: List['kind']; state: Row['state'] }[];
  lists: { collection: string; kind: List['kind']; name: string; one: string }[];
  /** Those that reach it, also when their time has not come yet. */
  changes: { id: string; title: string; counts: boolean }[];
  rules: Rules;
  may: { edit: boolean; publish: boolean; delete: boolean };
}

const path = (site: string, rest = '') => `/sites/${encodeURIComponent(site)}/locations${rest}`;
export const read = <T>(site: string, rest = '', signal?: AbortSignal) => request<T>(path(site, rest), { signal });

type Asks = Partial<Pick<Asked, 'targetId' | 'drafts' | 'corrects' | 'sent'>>;

/** What somebody else can approve of it. The rules and the setup are for owners. */
function asks(siteId: string, method: string, rest: string, body: unknown, more: Asks): Asked | null {
  const [, what, id] = rest.split('/');
  const of = (kind: ChangeKind, targetId?: string): Asked => ({ siteId, kind, targetId: targetId && decodeURIComponent(targetId), change: body, ...more });
  if (what === 'changes') return method === 'DELETE' ? of('location.change.back', id) : of('location.change', id);
  if (what === 'trial') return of(method === 'DELETE' ? 'location.trial.end' : 'location.trial');
  if (what === 'services') return id ? of('location.where', id) : of('location.offers');
  return what === 'requests' ? of('location.answer') : null;
}

/** Something visitors see right away. Nothing when it was sent for review, or when somebody gave up on it. */
export async function live<T>(site: string, method: string, rest: string, body?: unknown, more: Asks = {}): Promise<T | undefined> {
  const send = (headers?: Record<string, string>) => request<T & { staticExport?: string }>(path(site, rest), { method, body, headers });
  const done = await withApproval('publish', asks(site, method, rest, body, more), send);
  if (done?.value?.staticExport === 'failed') announce(t('locations.model.not_online'));
  return done?.value;
}
export const send = <T>(site: string, method: string, rest: string, body?: unknown) => request<T>(path(site, rest), { method, body });
export const tableUrl = (site: string) => `/api/editor${path(site, '/table.csv')}`;

/** Whether a change or a service is for a location. The server decides the same way. */
export function has(where: Where, row: Pick<Row, 'id' | 'groups'>): boolean {
  if (where.how === 'all') return true;
  const named = !!where.places?.includes(row.id) || row.groups.some((group) => where.groups?.includes(group));
  return named === (where.how === 'only');
}

/** Whether a location offers an entry today. */
export function offers(all: Offers, entry: Offered, row: Pick<Row, 'id' | 'groups'>, today: string): boolean {
  if (entry.owner) return entry.owner === row.id;
  const own = all.offers[row.id]?.[entry.id];
  if (own && typeof own.offered === 'boolean' && (!own.from_day || own.from_day <= today)) return own.offered;
  return has(entry.where, row);
}

/** `All locations except Texas and Hill Street`. */
export function inWords(where: Where, groups: Group[], rows: Pick<Row, 'id' | 'name'>[]): string {
  if (where.how === 'all') return t('locations.model.all');
  const names = [
    ...(where.groups ?? []).map((id) => groups.find((group) => group.id === id)?.name ?? id.replace(/^\w+:/, '')),
    ...(where.places ?? []).map((id) => rows.find((row) => row.id === id)?.name ?? '?'),
  ];
  if (!names.length) return t('locations.model.nobody');
  const shown = names.slice(0, 3).join(', ') + (names.length > 3 ? ' ' + t('locations.model.more', { count: names.length - 3 }) : '');
  return where.how === 'only' ? t('locations.model.only', { names: shown }) : t('locations.model.except', { names: shown });
}

export const today = () => {
  const now = new Date();
  return new Date(now.getTime() - now.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
