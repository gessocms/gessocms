import type { Checks } from '../publish/checks';
import type { With } from '../publish/subject';
import { request, RequestError } from '../api/request';

export type State = 'reading' | 'review' | 'running' | 'cancelled' | 'failed' | 'done' | 'undoing' | 'undone';
export type Step =
  | 'collection' | 'field' | 'file' | 'aside' | 'item' | 'link' | 'page' | 'template' | 'list' | 'home' | 'redirect'
  | 'look' | 'front' | 'form';
export type Outcome = 'pending' | 'done' | 'reused' | 'skipped' | 'failed' | 'undone';

export type Progress = Record<Outcome, number> & {
  step: Step; total: number; to_publish: number; published: number;
  /** Files that failed and that another site has, not the export. */
  away?: number;
};

export interface JobRow {
  id: string;
  state: State;
  /** Name of the file, or address of the feed. */
  source: string;
  is_feed: boolean;
  format: string | null;
  problem: string | null;
  /** What it did last was taking the import back. */
  is_undo: boolean;
  by: string | null;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
}

/** What may still be left to do after an import. */
export interface Next {
  needs_address: boolean;
  /** Old addresses of feeds that lead nowhere until then. */
  feeds_wait?: number;
  /** Were public or planned at the old site, and are drafts here. */
  drafts: number;
  needs_approval: boolean;
  /** Go online on the day the old site had for them. */
  planned: number;
  has_menu: boolean; locations?: number;
  /** Minutes that people were busy with this import. */
  minutes?: number;
  /** Drafts of the site that keep visitors from what is online now. */
  hidden: { id: string; title: string; path: string }[];
}

export interface Job extends JobRow {
  progress: Progress[];
  can: Record<'run' | 'cancel' | 'resume' | 'skip_missing' | 'fetch_again' | 'publish' | 'undo' | 'delete', boolean>;
  /** Once it is done. */
  next?: Next;
}

export type CollectionChoice = 'skip' | { existing: string } | { new: { route: string } };
/** `published` is the day an entry went online. */
export type FieldChoice = 'skip' | 'new' | 'published' | { existing: string };

export interface Choices {
  collections: Record<string, CollectionChoice>;
  fields: Record<string, Record<string, FieldChoice>>;
  /** Types of new fields, where another one was chosen. */
  kinds: Record<string, Record<string, string>>;
  names: Record<string, { name: string; singular: string }>;
  /** Collections that were public, where the file does not say so. */
  public: string[];
  on_conflict: 'rename' | 'skip';
  /** What an earlier import brought in. */
  known: 'skip' | 'copy';
  menu: boolean;
  schedule: boolean;
  pages: boolean;
  redirects: boolean;
  layouts: boolean;
  /** Colors, fonts and sizes of the old site. */
  look: boolean;
  forms: boolean;
  /** What stays different at one location, by {@link Decision.id}. */
  decisions: Record<string, Answer>;
  start_page: boolean;
  publish: 'as_before' | 'drafts';
  skip_hosts: string[];
  people: Record<string, string>;
}

/** The one location keeps its own, or follows the others. */
export type Answer = 'own' | 'common';
export interface Decision {
  id: string;
  kind: 'service' | 'price' | 'text' | 'section' | 'page';
  place_name: string;
  /** What it is about: a service, a heading, a page. */
  what: string;
  /** What the location says, and what the others say. */
  own: string;
  common: string;
  answer: Answer;
}

export interface Totals { total: number; public: number; renamed: number; reused: number; known: number; skipped: number }
export interface Sample { title: string; address: string | null; status: string; action: string }
export interface Listed<T> { total: number; list: T[] }

export interface PlannedField {
  source: string;
  name: string;
  kind: string;
  /** Entries that have a value. */
  filled: number;
  target: 'skip' | 'published' | { existing: { key: string } } | { new: { key: string } };
  sample: string;
  /** Fields of the collection on this site that could take the values. */
  options: string[];
  /** Types its values can be read as. */
  kinds: string[];
  /** Values that do not fit where they go. */
  misfits: number;
  /** It can be the day of publication. */
  can_date: boolean;
}

export interface PlannedCollection {
  source: string;
  name: string;
  singular: string;
  /** The file does not say which entries were public. */
  is_silent: boolean;
  kind: 'posts' | 'terms' | 'authors' | 'other';
  target: 'skip' | { existing: string } | { new: string };
  route: string | null;
  counts: Totals;
  samples: Sample[];
  fields: PlannedField[];
  missing_required: string[];
}

export interface SiteCollection { key: string; name: string; route: string | null; fields: { key: string; name: string }[] }

export interface Place { title: string; kind: Step | null; id: string | null }
export type NoteKind = 'shortcode' | 'block' | 'element' | 'style' | 'embed' | 'content_type' | 'field' | 'visibility'
  | 'address' | 'media' | 'comments' | 'reference' | 'words' | 'file';
export interface Note { kind: NoteKind; name: string; detail: string; count: number; items: Place[] }
export interface Menu { name: string; items: { label: string; href: string; depth: number }[] }
export interface SiteMenu { name: string | null; links: { label: string; href: string; depth: number }[]; left_out: string[] }
export interface PlannedList { collection: string; path: string; place: 'new' | 'taken' | { page: string } }
export interface Lost { address: string; reason: string; to: string }
export interface Comments { total: number; approved: number }

export interface Plan {
  site: { title: string; description: string; url: string | null };
  counts: { items: number; pages: number; published: number };
  choices: Choices;
  collections: PlannedCollection[];
  site_collections: SiteCollection[];
  pages: { counts: Totals; list: Sample[] };
  lists: PlannedList[];
  /** Path of a new start page with the newest posts. */
  home: string | null;
  /** Whether it has a start page for this site, or could make one. */
  can_start: boolean;
  front: boolean;
  /** Title of the start page the site has. */
  site_front: string | null;
  conflicts: Listed<{ wanted: string; given: string | null; origin: { title: string } }>;
  redirects: Listed<{ from: string; to: string }>;
  /** Those of them that are for feeds, which a site only has once it has an address. */
  feeds_wait: number;
  lost: Listed<Lost>;
  links: { updated: number; broken: number; list: { href: string; origin: { title: string } }[] };
  files: { total: number; download: number; unused: number; hosts: { name: string; files: number }[] };
  people: { slug: string; name: string; items: number }[];
  members: { id: string; name: string }[];
  menus: Menu[];
  menu: SiteMenu & { can: boolean; reason: 'permission' | 'approval' | null; is_first: boolean };
  look: { can: boolean; reason: 'permission' | 'approval' | null; colours: string[]; fonts: string[]; sizes: number };
  forms: Listed<{ title: string; fields: number; uses: number }> & { reason: string | null };
  decisions: Listed<Decision>;
  /** Pages that become locations, and whether the add-on for them is on. */
  locations?: { count: number; on: boolean } | null;
  known: { entries: number; at: number } | null;
  /** Addresses of drafts of the site that move. */
  aside: Listed<string>;
  /** Entries that wait for their day. */
  scheduled: number;
  comments: Comments;
  notes: Note[];
  publish: { allowed: boolean; reason: 'permission' | 'approval' | null };
  problems: string[];
}

export interface Report {
  site: string;
  site_url: string | null;
  drafts_because: 'permission' | 'approval' | 'choice' | null;
  notes: Note[];
  lost: Lost[];
  links: { updated: number; broken: number; list: { href: string; place: Place }[] };
  comments: Comments;
  menu: SiteMenu | null;
  /** Menus of the old site that are not in use here. */
  menus: Menu[];
  unused_files: number;
  /** The colors and fonts came along. Reports from before that say nothing. */
  look?: boolean;
  pages?: PageBeside[];
}

/** A page of the old site and what it became. */
export interface PageBeside {
  id: string;
  kind: 'page' | 'item';
  title: string;
  /** Full address at the old site. */
  old?: string;
  path: string;
  missing: string[];
  /** Links on it that lead nowhere here. */
  broken: number;
  /** Parts of it that were left out or became something else. */
  changed: number;
}

export interface Weight { bytes: number; files: number; unknown: number }
export interface Compared {
  old: { url: string; problem?: string; lines: { text: string; is_missing: boolean }[]; missing: number; weight: Weight | null } | null;
  weight: Weight;
}

export interface Entry {
  seq: number;
  step: Step;
  title: string;
  source: string;
  outcome: Outcome;
  live: boolean;
  detail: string | null;
  id: string | null;
  /** Collection on this site, for an entry of one. */
  collection_id: string | null;
}

export interface Blocker { reason: 'edited' | 'published' | 'discussed' | 'added' | 'value' | 'refers' | 'said' | 'offered' | 'rules'; kind: string; id: string; title: string; trashed: boolean }

export const ofSite = (site: string) => `/sites/${encodeURIComponent(site)}/imports`;
const of = (id: string) => `/imports/${encodeURIComponent(id)}`;

/** `demo` is a sentence about what does not work there. */
export const listJobs = (site: string, signal?: AbortSignal) =>
  request<{ imports: JobRow[]; demo?: string }>(ofSite(site), { signal });

export const getJob = (id: string, signal?: AbortSignal) => request<Job>(of(id), { signal });

export const startFeed = (site: string, url: string) =>
  request<Job>(ofSite(site) + '/feed', { method: 'POST', body: { url } });

export const getPlan = (id: string, signal?: AbortSignal) => request<Plan>(of(id) + '/plan', { signal });

export const choose = (id: string, choices: Choices, signal?: AbortSignal) =>
  request<Plan>(of(id) + '/choices', { method: 'PUT', body: choices, signal });

export const runJob = (id: string) => request<Job>(of(id) + '/run', { method: 'POST' });
export const cancelJob = (id: string) => request<Job>(of(id) + '/cancel', { method: 'POST' });
export const resumeJob = (id: string, skip_missing = false) =>
  request<Job>(of(id) + '/resume', { method: 'POST', body: { skip_missing } });
/** Go on with taking an import back, which asks for the same as {@link undoJob}. */
export const resumeUndo = (id: string, headers?: Record<string, string>) => unlessBlocked(request<Job>(of(id) + '/resume', { method: 'POST', headers, body: {} }));
/** Ask the old site once more for the files that failed. */
export const fetchAgain = (id: string) => request<Job>(of(id) + '/files', { method: 'POST' });
/** Put online what was public at the old site, and plan what was planned there. */
export const publishRest = (id: string) => request<Job>(of(id) + '/publish', { method: 'POST' });

const page = (id: string) => `/pages/${encodeURIComponent(id)}`;
/** What a person has to know before this page goes live. */
export const checksFor = (id: string) => request<Checks>(page(id) + '/checks');
export const publishPage = (id: string, what: With) =>
  request<unknown>(page(id) + '/publish', { method: 'POST', body: { seen: what.seen, with: what.also } });

/** People have worked with what the import made, so it stays. */
export class UndoBlocked extends Error {
  constructor(message: string, readonly total: number, readonly blockers: Blocker[]) {
    super(message);
  }
}

const unlessBlocked = (answer: Promise<Job>) => answer.catch((cause: unknown) => {
  if (!(cause instanceof RequestError) || cause.code !== 'undo_blocked') throw cause;
  throw new UndoBlocked(cause.message, Number(cause.body.total), cause.body.blockers as Blocker[]);
});

export const undoJob = (id: string, headers?: Record<string, string>) => unlessBlocked(request<Job>(of(id) + '/undo', { method: 'POST', headers }));
export const deleteJob = (id: string) => request<void>(of(id), { method: 'DELETE' });

/** Ask the old site for one page and hold it beside the new one. */
export const comparePage = (id: string, page: string, signal?: AbortSignal) =>
  request<Compared>(of(id) + '/compare', { method: 'POST', body: { id: page }, signal });

export const getReport = (id: string, signal?: AbortSignal) => request<Report>(of(id) + '/report', { signal });

export function getEntries(
  id: string,
  wanted: { step?: Step | ''; outcome?: Outcome | ''; detail?: boolean; after?: number },
  signal?: AbortSignal,
) {
  const query = new URLSearchParams({
    step: wanted.step ?? '',
    outcome: wanted.outcome ?? '',
    detail: wanted.detail ? '1' : '0',
    after: String(wanted.after ?? 0),
  });
  return request<{ entries: Entry[]; total: number; next: number | null }>(`${of(id)}/entries?${query}`, { signal });
}
