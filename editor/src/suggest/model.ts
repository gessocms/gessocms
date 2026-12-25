/** A suggestion of an app, as the server tells it, and what a person reads of it. */
import { called } from '../look/called';
import { request, RequestError } from '../api/request';
import { headers } from '../api/csrf';
import type { Choice, Content } from '../collections/model';
import type { MediaItem } from '../media/api';
import { itemUrl } from '../collections/model';
import { checksOf, goesAtOnce, goesBack, isMoved, type Checks } from '../publish/checks';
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
  lacks?: 'design' | 'publish' | 'delete' | 'approval' | 'room';
  /** Visitors see it without another step: at once, after an approval, or once an owner gives a reason. */
  atOnce?: 'online' | 'review' | 'reason';
  /** Where the menu, the look and the redirects stand that were kept. */
  stands?: 'online' | 'waiting' | 'changed';
  file?: Brought;
  /** What to look at first. */
  problems: string[];
  /** How many blocks, fields and values change. */
  changes: number;
  /** It was taken back in the draft, and visitors go on reading it. */
  still: boolean;
  /** What waits in the same draft and is not of the suggestion. */
  others: { name: string | null; you: boolean; edits: number; at: number }[];
  /** The site asks for an approval before this page goes online. */
  approval: boolean;
  /** A person has moved it to the trash since. Nothing of it can be kept there. */
  trashed?: boolean;
  /** What can be decided about by itself: each place, and the name that its decision goes by. */
  places?: Record<string, string>;
  /** This was kept, and can be taken back without the rest. */
  undo?: boolean;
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
  /** A person typed it, and no app. */
  byPerson?: boolean;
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
  can: { decide: boolean; /** Take back what this person suggested. */ withdraw?: boolean; publish: boolean; reply: boolean; undo: boolean; reopen: boolean };
}

type Side = { root: Node } | Content;
/** One page or entry before and after. */
export interface Sides {
  /** `null` for a new draft. */
  before: Side | null;
  after: Side;
  refs: Choice[];
  media: MediaItem[];
  /** Names of the looks of the shared parts on it, by id. */
  looks?: Record<string, string>;
}

const path = (site: string, id: string) => `/sites/${encodeURIComponent(site)}/changes/${encodeURIComponent(id)}`;

export const readSuggestion = (site: string, id: string, signal: AbortSignal) => request<Suggestion>(path(site, id), { signal });
/** What is open of a page, or what somebody has decided about it. */
export const readSides = (site: string, id: string, { id: of, status }: Doc, signal: AbortSignal) =>
  request<Sides>(`${path(site, id)}/of/${encodeURIComponent(of)}${status === 'proposed' ? '' : `?status=${status}`}`, { signal });

/** What to do with a place that somebody changed since: leave theirs, or replace it as it was at this revision. */
export type Clashing = 'leave' | { replace: number };

type Headers = Record<string, string>;
const post = (site: string, id: string, verb: string, body: unknown, headers?: Headers) => request<Suggestion>(`${path(site, id)}/${verb}`, { method: 'POST', body, headers });

export const keep = (site: string, { id, seen }: Suggestion, only: Doc[], clashes: Record<string, Clashing>, headers?: Headers) =>
  post(site, id, 'keep', { seen, only: only.map((doc) => doc.id), clashes }, headers);
export const discard = (site: string, { id, seen }: Suggestion, only?: Doc[]) => post(site, id, 'discard', { seen, only: only?.map((doc) => doc.id) });
/** Discard some of what changes on this page, and leave the rest to decide about. */
export const leaveOut = (site: string, { id, seen }: Suggestion, doc: Doc, places: string[]) => post(site, id, 'discard', { seen, only: [doc.id], places });
/** Suggest again what somebody discarded or took back. */
export const reopen = (site: string, id: string, only?: Doc[]) => post(site, id, 'reopen', { only: only?.map((doc) => doc.id) });
export const takeBack = (site: string, id: string, only?: Doc[], headers?: Headers) => post(site, id, 'undo', { only: only?.map((doc) => doc.id) }, headers);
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
export const keepable = (docs: Doc[]) => docs.filter((doc) => isOpen(doc) && !doc.trashed && !doc.lacks && !onlyClashes(doc));
/** A file that another site is asked for when this is kept. */
export const isLoaded = ({ file }: Doc) => !file || !!file.path || !file.url;
/** Pages and entries, which have a draft. Everything else is what it is as soon as somebody keeps it. */
const hasDraft = ({ kind }: Doc) => kind !== 'media' && kind !== 'site';
/** What of the same person waits in the draft, and goes online with it. */
export const yours = ({ others }: Doc) => others.filter(({ you }) => you);
const ofOthers = ({ others }: Doc) => others.filter(({ you }) => !you);

/** Why "Keep and publish" would leave this as a draft, as far as it is known before the server is asked. */
export function stops(doc: Doc): string {
  const { standing, approval } = doc;
  if (!hasDraft(doc) || isTrash(doc)) return '';
  if (!standing?.public) return t('suggest.stops.new');
  if (approval) return t('suggest.publish.review');
  if (standing.pending === 'planned') return t('suggest.publish.planned');
  if (ofOthers(doc).length) return othersText(ofOthers(doc).map(({ name, edits, at }) => ({ name, agent: false, edits, at })));
  return '';
}
const isTrash = ({ parts }: Doc) => parts.some(({ kind }) => kind === 'trash');
/** What "Keep and publish" is about: every page and entry that would be a draft otherwise. */
export const publishable = (docs: Doc[]) => keepable(docs).filter((doc) => hasDraft(doc) && !isTrash(doc));

/** Why this page would stay a draft, asked with the checks of publishing. Nothing when it would go online. */
export async function forecast(site: string, id: string, doc: Doc, signal: AbortSignal): Promise<string> {
  const known = stops(doc);
  if (known) return known;
  try {
    const checks = await request<Checks>(`${path(site, id)}/of/${encodeURIComponent(doc.id)}/checks`, { signal });
    return goesAtOnce(checks) ? '' : why(checks);
  } catch (cause) {
    return cause instanceof RequestError ? cause.message : t('suggest.publish.failed');
  }
}

const SITE: Record<string, string> = { menu: t('suggest.site.menu'), design: t('suggest.site.design'), redirect: t('suggest.site.redirects'), alt: t('suggest.site.alt') };
const listed = (names: string[]) => new Intl.ListFormat('en').format([...new Set(names)]);
/** What of the menu, the design, the redirects and the files is in it, in words. */
const siteNames = (docs: Doc[]) => docs.flatMap(({ parts }) => parts.flatMap(({ kind }) => SITE[kind] ?? []));

/** "The design", for the card of what belongs to the whole site. */
export const ofSite = (doc: Doc) => capital(listed(siteNames([doc])));
const capital = (one: string) => one.charAt(0).toUpperCase() + one.slice(1);

/** What visitors see as soon as somebody keeps these: "the menu and the design". */
export function atOnce(docs: Doc[]): { names: string; count: number; gone: number } {
  const now = docs.filter((doc) => doc.atOnce === 'online');
  const names = [...new Set(siteNames(now))];
  return { names: listed(names), count: names.length, gone: now.filter(isTrash).length };
}

/** Kept, and visitors see it: nothing of the draft waits. */
export const isOnline = ({ status, standing, stands }: Doc) => status === 'kept' && (stands === 'online' || (!!standing?.public && standing.pending === 'none'));

/** An entry of the menu is not shown as long as its page is not online. */
const hidesEntry = (docs: Doc[]) => {
  const menus = docs.filter(({ status }) => status === 'kept').flatMap(({ parts }) => parts.filter(({ kind }) => kind === 'menu').map(({ after }) => JSON.stringify(after)));
  return docs.some(({ address, standing }) => standing && !standing.public && address.startsWith('/') && menus.some((menu) => menu.includes(`"${address}"`)));
};

/** Where a suggestion stands that nobody has to decide about any more. */
export function whereItStands({ state, docs, can }: Pick<Suggestion, 'state' | 'docs'> & Partial<Pick<Suggestion, 'can'>>): string {
  if (docs.some(({ still }) => still)) return t('suggest.over.still');
  if (state === 'expired') return t('suggest.over.expired');
  const kept = docs.filter(({ status }) => status === 'kept');
  if (!kept.length) return can?.reopen ? t('suggest.over.reopen') : t('suggest.over.discarded');
  if (kept.every(({ kind, stands }) => kind === 'site' && stands === 'changed')) return t('suggest.over.changed');
  const part = state === 'partly_kept';
  const waits = kept.filter(({ stands }) => stands === 'waiting');
  const online = kept.filter(isOnline);
  const drafts = kept.filter((doc) => hasDraft(doc) && !isTrash(doc) && !isOnline(doc));
  const entry = hidesEntry(docs) ? ' ' + t('suggest.over.entry') : '';
  if (!waits.length && !drafts.length) return (part ? t('suggest.over.partly_online') : t('suggest.over.published')) + entry;
  if (!waits.length && !online.length) return part ? t('suggest.over.partly_kept') : t('suggest.over.kept');
  const named = (some: Doc[]) => {
    const names = [...siteNames(some), ...some.filter(hasDraft).map(({ title }) => `“${title || t('pages.home.untitled')}”`)];
    return [listed(names), new Set(names).size] as const;
  };
  const sentences = {
    online: ([what, count]: ReturnType<typeof named>) => t('suggest.over.is_online', { what, count }),
    waiting: ([what, count]: ReturnType<typeof named>) => t('suggest.over.is_waiting', { what, count }),
    draft: ([what, count]: ReturnType<typeof named>) => t('suggest.over.is_draft', { what, count }),
  };
  const said = [part ? t('suggest.over.partly') : t('suggest.over.all')];
  if (online.length) said.push(sentences.online(named(online)));
  if (waits.length) said.push(sentences.waiting(named(waits)));
  if (drafts.length) said.push(sentences.draft(named(drafts)));
  // A sentence that begins with "the menu".
  return said.map(capital).join(' ') + entry;
}

/** How much a suggestion changes: "12 changes on 1 page". */
export function howMuch(docs: Doc[]): string {
  const changes = t('suggest.changes', { count: docs.reduce((sum, doc) => sum + doc.changes, 0) });
  return docs.every(hasDraft) ? t('suggest.on_pages', { changes, count: docs.length }) : docs.length > 1 ? t('suggest.in_places', { changes, count: docs.length }) : changes;
}

export interface Host {
  /** Nothing for mail, telephone and what is no address. */
  name: string;
  leads: (Lead & { shown: string })[];
}
/**
 * New addresses by the site they lead to, so that one more site is never hidden behind many of the same.
 * An address is written as the browser reads it: a name with foreign letters has its plain form.
 */
export function byHost(outside: Lead[]): Host[] {
  const hosts = new Map<string, Host>();
  for (const lead of outside) {
    let name = '';
    let shown = lead.url;
    if (lead.what !== 'redirect') {
      try {
        const url = new URL(lead.url, 'https://gesso.invalid');
        [name, shown] = [url.host, url.href];
      } catch { /* No address: it is shown as it is written. */ }
    }
    const key = name || shown;
    if (!hosts.has(key)) hosts.set(key, { name, leads: [] });
    hosts.get(key)!.leads.push({ ...lead, shown });
  }
  return [...hosts.values()];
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

/** Publish again what was online before something was kept. */
export const publishBack = (docs: Doc[]) => publishDrafts(docs, docs, 0, goesBack);

/** When this person last wrote something of the draft themselves. */
const lastOwn = (doc?: Doc) => Math.max(0, ...(doc ? yours(doc).map(({ at }) => at) : []));

/**
 * Publish these pages, where that needs no question. What does need one stays a draft and says why.
 * `shown` is what somebody had on screen, as it was at `at`: what they wrote since does not go along
 * unseen. Older words of theirs can count again when something is kept, so it goes by when they were written.
 * `goes` says what needs no question.
 */
export async function publishDrafts(docs: Doc[], shown: Doc[] = docs, at = 0, goes = goesAtOnce): Promise<Record<string, Outcome>> {
  const out: Record<string, Outcome> = {};
  for (const doc of docs) {
    const { id, kind } = doc;
    if (!hasDraft(doc) || isTrash(doc)) continue;
    if (lastOwn(doc) > Math.max(at, lastOwn(shown.find((one) => one.id === id)))) {
      out[id] = { online: false, why: t('suggest.publish.yours') };
      continue;
    }
    const target = kind === 'item' ? 'item' : 'page';
    try {
      const checks = await checksOf(target, id);
      if (!goes(checks)) {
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
/** Values of the whole site that have one place. The rest of its design goes by the names on it. */
const PLACES: Record<string, string> = {
  dark: t('suggest.part.dark_mode'),
  'header.button.label': t('suggest.part.header_button'),
  'header.button.to': t('suggest.part.header_button_to'),
  'header.switch': t('suggest.part.header_switch'),
  'footer.text': t('suggest.part.footer_text'),
};
const MODES: Record<string, string> = { off: t('versions.describe.no'), device: t('look.Look.when_their_device_is_set'), choice: t('look.Look.when_they_choose_it_or') };
/** How the server ends the name of a color in dark mode. */
const AT_NIGHT = /, in dark mode$/;

/** What a value of the site is called. The server says it in English. */
function placeName(name: string, title: string): string {
  if (Object.hasOwn(PLACES, name)) return PLACES[name];
  if (name.startsWith('dark.') && AT_NIGHT.test(title)) return t('suggest.part.at_night', { name: called(title.replace(AT_NIGHT, '')) });
  return called(title);
}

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
export const describeParts = (parts: Part[]): (Detail & { key: string; now?: string; color?: boolean })[] =>
  parts.filter(({ kind }) => !['trash', 'draft'].includes(kind)).flatMap(({ kind, name, before, after, now, title }) => {
    if (kind === 'file') {
      const alt = plain((after as { alt?: unknown } | null)?.alt);
      return alt ? [{ key: `${kind}:${name}`, what: t('suggest.part.alt'), before: '', after: alt }] : [];
    }
    const said = (value: unknown) => (kind === 'field' && name === 'slug' ? '/' : '') + (name === 'dark' ? MODES[plain(value)] ?? plain(value) : name === 'header.switch' && value ? t('versions.describe.yes') : plain(value));
    return [{
      key: `${kind}:${name}`,
      what: (title && placeName(name, title)) || ((kind === 'field' ? FIELDS[name] : KINDS[kind] ?? KINDS[name]) ?? (name || kind)),
      before: said(before),
      after: said(after),
      ...(now !== undefined && { now: said(now) }),
      ...(kind === 'design' && /^(color|dark)\./.test(name) && { color: true }),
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
