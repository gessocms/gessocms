/** A suggestion of an app, as the server tells it, and what a person reads of it. */
import { request, RequestError } from '../api/request';
import { headers } from '../api/csrf';
import type { Choice, Content } from '../collections/model';
import type { MediaItem } from '../media/api';
import { itemUrl } from '../collections/model';
import { checksOf, goesAtOnce, isMoved, type Checks } from '../publish/checks';
import { othersText } from '../publish/others';
import type { Done } from '../publish/subject';
import type { Node, Standing } from '../state/types';
import type { Detail } from '../versions/describe';
import { t } from '../words';

export type State = 'open' | 'kept' | 'partly_kept' | 'discarded' | 'published' | 'expired';

export interface Clash {
  node: string;
  field: string | null;
  gone: boolean;
  old: unknown;
  suggested: unknown;
  current: unknown;
}

/** Something about a page that is no block of it, such as its address, or a value of the site. */
export interface Part {
  kind: string;
  name: string;
  before: unknown;
  after: unknown;
  /** What it says now, when somebody changed it since. */
  now?: unknown;
  /** What a value of the look is called. */
  title?: string;
}

/** A file that comes with a suggestion. */
export interface Brought {
  /** How the pages of the suggestion name it as long as it is not here. */
  standsFor: string;
  /** Where it is, once it is here. */
  path: string | null;
  /** Where the server loads it from when somebody keeps it. Without one the app sends it. */
  url: string | null;
}

/** One page, entry or file of a suggestion. */
export interface Doc {
  id: string;
  kind: 'page' | 'part' | 'template' | 'item' | 'media' | 'site';
  collectionId?: string;
  title: string;
  address: string;
  status: 'proposed' | 'kept' | 'undone';
  /** The suggestion made this draft. */
  draft: boolean;
  /** Who changed the same place since. */
  since: string | null;
  clashes: Clash[];
  /** There is something beside the clashes. */
  rest: boolean;
  /** Blocks or fields change, so there is a page to look at. */
  edited: boolean;
  revision: number;
  parts: Part[];
  standing?: Standing;
  /** What this person lacks to keep it. `approval`: only an owner can go ahead without one. */
  lacks?: 'design' | 'publish' | 'delete' | 'approval';
  /** Visitors see it without another step: at once, after an approval, or once an owner gives a reason. */
  atOnce?: 'online' | 'review' | 'reason';
  /** Where the menu, the look and the redirects stand that were kept. */
  stands?: 'online' | 'waiting' | 'changed';
  file?: Brought;
  /** What to look at first. */
  problems: string[];
}

export interface Lead {
  what: 'link' | 'embed' | 'picture' | 'redirect';
  url: string;
  /** Id of the page, entry or file. */
  of: string;
}

export interface Suggestion {
  id: string;
  note: string;
  app: string;
  userName: string | null;
  state: State;
  createdAt: number;
  updatedAt: number;
  expiresAt: number;
  yours: boolean;
  /** Keeping sends it back. The server refuses when the app has changed it since. */
  seen: string;
  docs: Doc[];
  outside: Lead[];
  replies: { id: string; name: string | null; body: string; createdAt: number }[];
  can: { decide: boolean; publish: boolean; reply: boolean; undo: boolean };
}

type Side = { root: Node } | Content;
/** One page or entry before and after. */
export interface Sides {
  /** `null` for a new draft. */
  before: Side | null;
  after: Side;
  refs: Choice[];
  media: MediaItem[];
}

const path = (site: string, id: string) => `/sites/${encodeURIComponent(site)}/changes/${encodeURIComponent(id)}`;

export const readSuggestion = (site: string, id: string, signal: AbortSignal) => request<Suggestion>(path(site, id), { signal });
export const readSides = (site: string, id: string, of: string, signal: AbortSignal) =>
  request<Sides>(`${path(site, id)}/of/${encodeURIComponent(of)}`, { signal });

/** What to do with a place that somebody changed since: leave theirs, or replace it as it was at this revision. */
export type Clashing = 'leave' | { replace: number };

type Headers = Record<string, string>;
const post = (site: string, id: string, verb: string, body: unknown, headers?: Headers) => request<Suggestion>(`${path(site, id)}/${verb}`, { method: 'POST', body, headers });

export const keep = (site: string, { id, seen }: Suggestion, only: Doc[], clashes: Record<string, Clashing>, headers?: Headers) =>
  post(site, id, 'keep', { seen, only: only.map((doc) => doc.id), clashes }, headers);
export const discard = (site: string, { id, seen }: Suggestion, only?: Doc[]) => post(site, id, 'discard', { seen, only: only?.map((doc) => doc.id) });
/** Suggest again what somebody discarded. */
export const reopen = (site: string, id: string, only?: Doc[]) => post(site, id, 'reopen', { only: only?.map((doc) => doc.id) });
export const takeBack = (site: string, id: string, headers?: Headers) => post(site, id, 'undo', {}, headers);
export const answer = (site: string, id: string, text: string) => post(site, id, 'reply', { text });

/** The picture behind an address, fetched by the server, as an address that needs no other computer. */
export async function loadPicture(site: string, id: string, url: string): Promise<string> {
  const res = await fetch(`/api/editor${path(site, id)}/picture`, {
    method: 'POST', headers: headers(document.cookie), body: JSON.stringify({ url }),
  });
  if (!res.ok) {
    const { message } = await res.json().catch(() => ({}));
    throw new Error(typeof message === 'string' ? message : t('suggest.outside.failed'));
  }
  const blob = await res.blob();
  return new Promise((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result));
    reader.onerror = () => fail(new Error(t('suggest.outside.failed')));
    reader.readAsDataURL(blob);
  });
}

/** The server says that this is not what somebody looked at, or that a file did not come. */
export const isStale = (cause: unknown): cause is RequestError =>
  cause instanceof RequestError && ['decided', 'moved', 'look_first', 'file'].includes(cause.code);

export const isOpen = (doc: Doc) => doc.status === 'proposed';
/** Title, address or description of a page that a person wrote over since. */
export const movedFields = ({ parts }: Doc) => parts.filter(({ kind, now }) => kind === 'field' && now !== undefined);
/** A person changed the same place since, so somebody has to say which text stays. */
export const isTouched = (doc: Doc) => doc.clashes.length > 0 || movedFields(doc).length > 0;
/** Keeping it changes nothing as long as the text of somebody else stays. */
export const onlyClashes = (doc: Doc) => isOpen(doc) && isTouched(doc) && !doc.rest;
/** What "Keep all" keeps. A text of somebody is replaced one by one, never with all others. */
export const keepable = (docs: Doc[]) => docs.filter((doc) => isOpen(doc) && !doc.lacks && !onlyClashes(doc));
/** A file that another site is asked for when this is kept. */
export const isLoaded = ({ file }: Doc) => !file || !!file.path || !file.url;
/** What can go online without another question, as far as it is known before the server is asked. */
export const mayGoOnline = (docs: Doc[]) => keepable(docs).some((doc) => doc.kind !== 'media' && !!doc.standing?.public);

/** Kept, and visitors see it: nothing of the draft waits. */
export const isOnline = ({ status, standing, stands }: Doc) => status === 'kept' && (stands === 'online' || (!!standing?.public && standing.pending === 'none'));

/** Where a suggestion stands that nobody has to decide about any more. */
export function whereItStands({ state, docs }: Pick<Suggestion, 'state' | 'docs'>): string {
  if (state === 'expired') return t('suggest.over.expired');
  if (state === 'discarded') return t('suggest.over.discarded');
  const online = docs.filter(({ status, standing }) => status === 'kept' && standing).every(isOnline);
  if (docs.some(({ stands }) => stands === 'waiting')) return online ? t('suggest.over.waiting') : t('suggest.over.both_wait');
  if (docs.every(({ status, kind, stands }) => status !== 'kept' || (kind === 'site' && stands === 'changed'))) return t('suggest.over.changed');
  if (!online && docs.some(({ stands }) => stands === 'online')) return t('suggest.over.mixed');
  return state === 'partly_kept' ? (online ? t('suggest.over.partly_online') : t('suggest.over.partly_kept'))
    : online || state === 'published' ? t('suggest.over.published') : t('suggest.over.kept');
}

/** Where the draft is edited. */
export const editUrl = ({ id, kind }: Doc): string | undefined =>
  kind === 'item' ? itemUrl(id) : kind === 'media' || kind === 'site' ? undefined : '?page=' + encodeURIComponent(id);

/** What happened to a page after "Keep and publish". */
export interface Outcome {
  online: boolean;
  /** Why it is not online. */
  why?: string;
}

function why({ review, waiting, findings, standing }: Checks): string {
  if (review) return t('suggest.publish.review');
  if (waiting.length) return othersText(waiting);
  const worst = findings.find((f) => !f.known && f.level === 'stop') ?? findings.find((f) => !f.known && f.level === 'warn');
  if (worst) return worst.message;
  return standing.public ? t('suggest.publish.ask') : t('suggest.publish.first');
}

/** Publish what was kept, where that needs no question. What does need one stays a draft and says why. */
export async function publishKept(docs: Doc[]): Promise<Record<string, Outcome>> {
  const out: Record<string, Outcome> = {};
  for (const { id, kind, status } of docs) {
    if (status !== 'kept' || kind === 'media' || kind === 'site') continue;
    const target = kind === 'item' ? 'item' : 'page';
    try {
      const checks = await checksOf(target, id);
      if (!goesAtOnce(checks)) {
        out[id] = { online: false, why: why(checks) };
        continue;
      }
      const done = await request<Done>(`/${target}s/${encodeURIComponent(id)}/publish`, { method: 'POST', body: { seen: checks.seen } });
      out[id] = done.standing?.pending === 'planned' ? { online: false, why: t('suggest.publish.planned') } : { online: true };
    } catch (cause) {
      out[id] = { online: false, why: isMoved(cause) || !(cause instanceof RequestError) ? t('suggest.publish.failed') : cause.message };
    }
  }
  return out;
}

const FIELDS: Record<string, string> = {
  title: t('versions.describe.page_title'),
  slug: t('versions.describe.address'),
  search_title: t('versions.describe.search_title'),
  description: t('versions.describe.short_description'),
  social_title: t('versions.describe.social_title'),
  social_description: t('versions.describe.social_description'),
};
const KINDS: Record<string, string> = {
  alt: t('suggest.part.alt'),
  menu: t('suggest.part.menu'),
  redirect: t('suggest.part.redirect'),
  redirects: t('suggest.part.redirect'),
  design: t('suggest.part.design'),
};

/** A value that is no text of a page, one line for each thing in it. */
export function plain(value: unknown): string {
  if (value === null || value === undefined || value === '') return '';
  if (Array.isArray(value)) return value.map(plain).filter(Boolean).join('\n');
  if (typeof value !== 'object') return String(value);
  const { from, to, label, href, children, under, ...others } = value as Record<string, unknown>;
  if (from !== undefined && to !== undefined) return `${plain(from)} → ${plain(to)}`;
  if (label !== undefined) return [[(under ? '    ' : '') + plain(label), plain(href ?? to)].filter(Boolean).join(' → '), plain(children)].filter(Boolean).join('\n');
  return Object.entries(others).map(([key, one]) => (plain(one) ? `${key}: ${plain(one)}` : '')).filter(Boolean).join('\n');
}

/** Everything of a page that is no block of it, in words. */
export const describeParts = (parts: Part[]): (Detail & { now?: string; color?: boolean })[] =>
  parts.filter(({ kind }) => !['trash', 'draft'].includes(kind)).flatMap(({ kind, name, before, after, now, title }) => {
    if (kind === 'file') {
      const alt = plain((after as { alt?: unknown } | null)?.alt);
      return alt ? [{ what: t('suggest.part.alt'), before: '', after: alt }] : [];
    }
    const said = (value: unknown) => (kind === 'field' && name === 'slug' ? '/' : '') + plain(value);
    return [{
      what: title || ((kind === 'field' ? FIELDS[name] : KINDS[kind] ?? KINDS[name]) ?? (name || kind)),
      before: said(before),
      after: said(after),
      ...(now !== undefined && { now: said(now) }),
      ...(kind === 'design' && name.startsWith('color.') && { color: true }),
    }];
  });

/** Browsers leave out what is in between, and read a backslash as a slash. */
const leaves = (url: string) => /^(https?:|\/\/)/i.test(url.replace(/[\t\n\r]/g, '').replaceAll('\\', '/').trimStart());
const FROM_ELSEWHERE = /<img\b[^>]*\bsrc="([^"]*)"[^>]*>/gi;
const decoded = (text: string) => text.replaceAll('&quot;', '"').replaceAll('&#39;', "'").replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&');
const encoded = (text: string) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');

const BOX = {
  padding: '16px', background: '#f1f1ef', color: '#474743', 'font-size': '14px', 'line-height': '1.5', border: '1px dashed #96968f',
};

const text = (url: string, file?: Brought) =>
  file && !file.url ? t('suggest.file.box_awaited') : file?.url ? t('suggest.file.box', { url: file.url }) : t('suggest.outside.box', { url });

/**
 * The page as it can be drawn without asking another computer: a picture from another site is a box
 * with its address, until somebody loaded it, and an embed says where it leads. `found` gets the
 * address of every picture that is a box. `files` come with the suggestion and are not here yet.
 */
export function withoutOutside(node: Node, loaded: Readonly<Record<string, string>>, found: Set<string>, files: Brought[] = []): Node {
  const brought = (src: string) => files.find(({ standsFor, path }) => !path && src === standsFor);
  const props: Record<string, unknown> = { ...node.props };
  let kind: string = node.kind;
  let style = node.style;
  const shown = (src: string) => {
    const file = brought(src);
    const url = file ? file.url : src;
    if (url && !loaded[url]) found.add(url);
    return url ? loaded[url] : undefined;
  };
  for (const key of ['src', 'poster']) {
    const url = props[key];
    if (typeof url !== 'string' || !(leaves(url) || brought(url))) continue;
    const data = shown(url);
    if (data) props[key] = data;
    else if (kind === 'image') {
      kind = 'text';
      style = { ...style, ...BOX } as Node['style'];
      props.text = text(url, brought(url));
      delete props[key];
    } else props[key] = '';
  }
  if (node.kind === 'embed' && typeof props.href === 'string') props.text = [props.text, props.href].filter(Boolean).join(' · ');
  if (typeof props.text === 'string' && props.text.includes('<img')) {
    props.text = props.text.replace(FROM_ELSEWHERE, (tag, src: string) => {
      const url = decoded(src);
      if (!leaves(url) && !brought(url)) return tag;
      const data = shown(url);
      return data ? tag.replace(src, () => data) : `<em>${encoded(text(url, brought(url)))}</em>`;
    });
  }
  return { ...node, kind, props, style, children: node.children.map((child) => withoutOutside(child, loaded, found, files)) } as Node;
}

/** The two texts of a place that somebody changed since, to read beside each other. */
export function clashText(value: unknown): string {
  const text = plain(value);
  return text.includes('<') ? text.replace(/<\/(p|li|h[1-6]|blockquote)>|<br\s*\/?>/gi, '\n').replace(/<[^>]*>/g, '').replace(/&(amp|lt|gt|quot|#39);/g, decoded).trim() : text;
}
