/** What a site says in its other languages: `content/languages.rs`, and the words of the menu and the forms. */
import { request } from '../api/request';
import type { Field } from '../pages/formFields';
import { tabUrl } from '../pages/settingsTabs';

export type State = 'missing' | 'outdated' | 'done';
export type Kind = 'page' | 'item';

export interface Own {
  id: string;
  title: string;
  /** Null for a shared part and a design. */
  path: string | null;
  live: boolean;
}

export interface Row {
  kind: Kind;
  id: string;
  title: string;
  path: string | null;
  own: Own | null;
  state: State;
  texts: number;
  missing: number;
  outdated: number;
  layout: boolean;
  /** Pictures, buttons and other blocks of the original that are not in it. */
  lacking: number;
}

export interface Overview {
  rows: Row[];
  next: string | null;
}

/** One text of the original, and what it says in the other language. */
export interface Said {
  key: string;
  kind: string;
  rich: boolean;
  text: string;
  /** Of the field, for an item. */
  name: string | null;
  lines: boolean;
  /** Goes back with what was written for it. */
  seen: string;
  now: string | null;
  state: State;
}

export interface Pair {
  lang: string;
  name: string;
  rtl: boolean;
  /** `outside` of the part of the site that whoever asks works on: they read it, and cannot open it. */
  original: { kind: Kind; id: string; title: string; path: string | null; slug: string | null; name: string; rtl: boolean; outside?: boolean };
  /** What stands in front of its address. */
  before: string;
  own: (Own & { slug: string | null; revision: number; layout: boolean }) | null;
  texts: Said[];
  /** Shared parts on it, which are translated once. */
  shared: { id: string; title: string; state: State }[];
}

/** The same page or item in one language of the site. */
export interface Version {
  lang: string;
  name: string;
  /** The one that this is about. */
  current: boolean;
  original: boolean;
  own: Own | null;
  state: State;
  texts: number;
  missing: number;
  outdated: number;
  lacking: number;
}

export type Texts = Record<string, { text: string; seen: string }>;

const id = encodeURIComponent;
/** An address as the lists of the editor write it: `/about`, and not `/about/`. */
export const shownPath = (path?: string | null) => path?.replace(/(.)\/$/, '$1');

const pathOf = (kind: Kind, at: string, lang: string) => `/${kind}s/${id(at)}/languages/${id(lang)}`;

export const readOverview = (site: string, lang: string, of: string, after: string, signal?: AbortSignal) =>
  request<Overview>(`/sites/${id(site)}/languages/${id(lang)}?${new URLSearchParams({ of, ...(after && { after }) })}`, { signal });
/** The translated pages that visitors do not see as they are. */
export const readWaiting = (site: string, lang: string, signal?: AbortSignal) =>
  request<{ pages: { id: string; title: string; state: State }[]; more: boolean }>(`/sites/${id(site)}/languages/${id(lang)}/drafts`, { signal });
export const readVersions = (kind: Kind, at: string, signal?: AbortSignal) =>
  request<{ original: string; languages: Version[] }>(`/${kind}s/${id(at)}/languages`, { signal });
export const readPair = (kind: Kind, at: string, lang: string, signal?: AbortSignal) => request<Pair>(pathOf(kind, at, lang), { signal });
export const startPair = (kind: Kind, at: string, lang: string, body: { texts: Texts; slug?: string }) =>
  request<Pair>(pathOf(kind, at, lang), { method: 'POST', body });
export const savePair = (kind: Kind, at: string, lang: string, body: { revision: number; texts: Texts; slug?: string; layout?: boolean }) =>
  request<Pair>(pathOf(kind, at, lang), { method: 'PUT', body });

export interface Link { label: string; href: string; depth: number }
export interface Button { label: string; href: string }
/** The menu, the button of the header and the text of the footer. What is absent in `own` follows the main language. */
export interface Around {
  revision: number;
  own: { links?: Link[]; button?: Button; footer?: string };
  links: Link[];
  button: Button | null;
  original: { links: Link[]; button: Button | null; footer: string | null };
}
const menuOf = (site: string, lang: string) => `/sites/${id(site)}/menu/${id(lang)}`;
export const readAround = (site: string, lang: string, signal?: AbortSignal) => request<Around>(menuOf(site, lang), { signal });
export const saveAround = (site: string, lang: string, body: { revision: number } & Around['own'], headers?: Record<string, string>) =>
  request<Around>(menuOf(site, lang), { method: 'PUT', body, headers });

export interface Words { title: string; fields: { label: string; options?: string[] }[]; old?: string[] }
export interface Form { id: string; title: string; fields: Field[]; words?: Record<string, Words> }
export const readForms = (site: string, signal?: AbortSignal) => request<{ forms: Form[] }>(`/sites/${id(site)}/forms`, { signal }).then(({ forms }) => forms);
export const saveWords = (site: string, form: string, lang: string, { title, fields }: Words, headers?: Record<string, string>) =>
  request(`/sites/${id(site)}/forms/${id(form)}/words/${id(lang)}`, { method: 'PUT', body: { title, fields }, headers });

/** The screen for a language, for a part of the site in it, or for one page or item of the main language beside its translation. */
export function placeOf(lang: string, at: { of?: string; translate?: { kind: Kind; id: string } } = {}): string {
  const { of, translate } = at;
  return `${tabUrl('Languages')}&${new URLSearchParams({ lang, ...(of && { of }), ...(translate && { translate: `${translate.kind}/${translate.id}` }) })}`;
}

/** The editor of a page or an item. */
export const editorOf = (kind: Kind, at: string) => `?${kind}=${id(at)}`;
