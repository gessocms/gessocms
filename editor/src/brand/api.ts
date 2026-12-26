import { request } from '../api/request';
import { tabUrl } from '../pages/settingsTabs';
import type { Tone } from '../ui/kit';

/** Where something is: everywhere except at those named, or only there. */
export interface Audience {
  only: boolean;
  groups?: string[];
  locations?: string[];
  /** Of the groups, those that are not meant. */
  but?: string[];
}
export const EVERYWHERE: Audience = { only: false };
export const isAll = (a: Audience) => !a.only && !a.groups?.length && !a.locations?.length;

export type Sharing = 'fixed' | 'free' | 'own';
export interface Rules {
  fields?: string[];
  adds?: boolean;
  blocks?: string[];
  approve?: boolean;
}

export type Values = Record<string, string>;
export type Standing = 'none' | 'silent' | 'trouble' | 'waits' | 'behind' | 'live';

export interface Location {
  id: string;
  name: string;
  state: 'invited' | 'joined' | 'left';
  address: string | null;
  groups: string[];
  values: Values;
  trusted: boolean;
  /** The clock that a change begins by there. */
  zone: string;
  version: string | null;
  contactAt: number | null;
  standing: Standing;
  trouble: string | null;
  own: number;
  codeUntil: number | null;
}
export interface Group { id: string; name: string }

export interface Shared {
  id: string;
  kind: string;
  title: string;
  of: string | null;
  /** What it is a translation of, and into which language. */
  original: string | null;
  lang: string | null;
  sharing: Sharing;
  rules: Rules;
  state: 'new' | 'changed' | 'same' | 'gone';
  fields: { key: string; name: string }[];
  audience: Audience;
  /** Locations with something of their own in it. */
  own?: string[];
}

export interface Checked {
  things: {
    id: string; kind: string; title: string; state: string; along: boolean;
    /** Whose changes would go out with it that nobody has published, and what was shown of them. */
    by?: string[]; review?: boolean; seen?: string;
  }[];
  locations: { id: string; name: string; state: string; missing: string[]; own: string[]; places: string[]; silent: boolean }[];
  unknown: string[];
  count: number;
  /** Texts that still are those of the example. */
  samples?: { id: string; title: string; text: string }[];
  /** Links that show a value of the location and call or write to somebody fixed. */
  links?: { id: string; title: string; text: string; href: string }[];
  /** When it begins on the clocks of the locations. */
  clocks?: { zone: string; at: number | null; count: number; names: string[] }[];
}

export interface Change {
  id: string;
  title: string;
  createdAt: number;
  starts: string | null;
  ends: string | null;
  takenBackAt: number | null;
  all: boolean;
  reach: Audience;
  count: number;
  live: number;
  liveAt: number | null;
  open: { id: string; name: string; why: 'invited' | 'starts' | 'trouble' | 'silent' | 'waits' | 'behind'; detail: string | null; nextAt: number | null }[];
}

export interface Asked {
  id: string;
  kind: 'on' | 'off' | 'content';
  thing: string;
  title: string;
  reason: string;
  day: string | null;
  state: 'open' | 'due' | 'yes' | 'no' | 'over';
  answer: string;
  createdAt: number;
  location?: string;
  says?: string;
}

export interface Service { id: string; title: string; of: string; type: string; on: boolean }
export interface Place { asks: boolean; filled: boolean; agreed: boolean; request: Asked | null; blocks: string[] | null }
export interface Thing {
  id: string;
  kind: string;
  title: string;
  of: string | null;
  sharing: Sharing;
  fixed: string[];
  adds: boolean;
  own: boolean;
  trouble: string | null;
  place: Place | null;
}
export interface HomeState {
  name: string;
  address: string;
  joinedAt: number;
  contactAt: number | null;
  trouble: string | null;
  asking: boolean;
  connected: boolean;
  first: boolean;
  update: { title: string; kind: string; what: 'new' | 'changed' | 'gone' }[] | null;
  back: boolean;
  ownUpdates: boolean;
  trusted: boolean;
  values: Values | null;
  requests: Asked[] | null;
  things: Thing[];
  services: Service[];
}
export interface Office { name: string; ownUpdates: boolean; keys: string[] }
export interface Overview { on: boolean; office: Office | null; home: HomeState | null; manages: boolean }

export interface Table {
  types: { id: string; name: string; entries: { id: string; title: string; state: string; audience: Audience; on: string }[] }[];
  locations: { id: string; name: string; state: string; groups: string[] }[];
  groups: Group[];
}

/** What is no longer on the websites once a change is taken back. */
export interface Gone { id: string; kind: string; title: string; count: number }

/** Everything of this screen is below one address. */
export const brand = (site: string) => {
  const base = `/sites/${encodeURIComponent(site)}/brand`;
  return {
    base,
    get: <T>(path = '', signal?: AbortSignal) => request<T>(base + path, { signal }),
    post: <T = unknown>(path: string, body: unknown = {}) => request<T>(base + path, { method: 'POST', body }),
    put: <T = unknown>(path: string, body: unknown) => request<T>(base + path, { method: 'PUT', body }),
    drop: <T = unknown>(path: string) => request<T>(base + path, { method: 'DELETE' }),
  };
};
export type Brand = ReturnType<typeof brand>;

export const TONES: Record<Standing, Tone> = { none: 'plain', silent: 'warn', trouble: 'bad', waits: 'plan', behind: 'plan', live: 'good' };

/** The other side has another menu, so all of it is drawn anew. */
export const startOver = (tab: string) => location.assign(tabUrl(tab));

/** Whom a rule means, among these. */
export function reached(rule: Audience, all: { id: string; groups: string[] }[], groups: Group[]): string[] {
  const names = new Set(groups.filter(({ id }) => rule.groups?.includes(id)).flatMap(({ id, name }) => [id, name]));
  const named = (one: { id: string; groups: string[] }) =>
    !!rule.locations?.includes(one.id) || (one.groups.some((group) => names.has(group)) && !rule.but?.includes(one.id));
  return all.filter((one) => named(one) === rule.only).map(({ id }) => id);
}
