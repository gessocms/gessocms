import { request, RequestError } from '../api/request';
import { csrfFromCookie } from '../api/csrf';
import { sendForm, type Upload } from '../api/upload';
import { isRecord } from '../state/guards';

export type State = 'reading' | 'review' | 'running' | 'cancelled' | 'failed' | 'done' | 'undoing' | 'undone';
export type Step =
  | 'collection' | 'field' | 'file' | 'item' | 'link' | 'page' | 'template' | 'list' | 'home' | 'redirect' | 'front';
export type Outcome = 'pending' | 'done' | 'reused' | 'skipped' | 'failed' | 'undone';

export type Progress = Record<Outcome, number> & { step: Step; total: number; to_publish: number; published: number };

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

export interface Job extends JobRow {
  progress: Progress[];
  can: Record<'run' | 'cancel' | 'resume' | 'skip_missing' | 'undo' | 'delete', boolean>;
}

export type CollectionChoice = 'skip' | { existing: string } | { new: { route: string } };
export type FieldChoice = 'skip' | 'new' | { existing: string };

export interface Choices {
  collections: Record<string, CollectionChoice>;
  fields: Record<string, Record<string, FieldChoice>>;
  on_conflict: 'rename' | 'skip';
  pages: boolean;
  redirects: boolean;
  layouts: boolean;
  start_page: boolean;
  publish: 'as_before' | 'drafts';
  skip_hosts: string[];
  people: Record<string, string>;
}

export interface Totals { total: number; public: number; renamed: number; reused: number; skipped: number }
export interface Sample { title: string; address: string | null; status: string; action: string }
export interface Listed<T> { total: number; list: T[] }

export interface PlannedField {
  source: string;
  name: string;
  kind: string;
  /** Entries that have a value. */
  filled: number;
  target: 'skip' | { existing: { key: string } } | { new: { key: string } };
  sample: string;
  /** Fields of the collection on this site that could take the values. */
  options: string[];
}

export interface PlannedCollection {
  source: string;
  name: string;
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
  | 'address' | 'media' | 'comments' | 'reference' | 'file';
export interface Note { kind: NoteKind; name: string; detail: string; count: number; items: Place[] }
export interface Menu { name: string; items: { label: string; href: string; depth: number }[] }
export interface Lost { address: string; reason: string; to: string }
export interface Comments { total: number; approved: number }

export interface Plan {
  site: { title: string; description: string; url: string | null };
  counts: { items: number; pages: number; published: number };
  choices: Choices;
  collections: PlannedCollection[];
  site_collections: SiteCollection[];
  pages: { counts: Totals; list: Sample[] };
  /** Path of a new start page with the newest posts. */
  home: string | null;
  /** Whether it has a start page for this site, or could make one. */
  can_start: boolean;
  front: boolean;
  /** Title of the start page the site has. */
  site_front: string | null;
  conflicts: Listed<{ wanted: string; given: string | null; origin: { title: string } }>;
  redirects: Listed<{ from: string; to: string }>;
  lost: Listed<Lost>;
  links: { updated: number; broken: number; list: { href: string; origin: { title: string } }[] };
  files: { total: number; download: number; unused: number; hosts: { name: string; files: number }[] };
  people: { slug: string; name: string; items: number }[];
  members: { id: string; name: string }[];
  menus: Menu[];
  comments: Comments;
  notes: Note[];
  publish: { allowed: boolean; reason: 'permission' | 'approval' | null };
  problems: string[];
}

export interface Report {
  site: string;
  drafts_because: 'permission' | 'approval' | 'choice' | null;
  notes: Note[];
  lost: Lost[];
  links: { updated: number; broken: number; list: { href: string; place: Place }[] };
  comments: Comments;
  menus: Menu[];
  unused_files: number;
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

export interface Blocker { reason: 'edited' | 'added' | 'value' | 'refers'; kind: string; id: string; title: string; trashed: boolean }

const ofSite = (site: string) => `/sites/${encodeURIComponent(site)}/imports`;
const of = (id: string) => `/imports/${encodeURIComponent(id)}`;

export const listJobs = async (site: string, signal?: AbortSignal) =>
  (await request<{ imports: JobRow[] }>(ofSite(site), { signal })).imports;

export const getJob = (id: string, signal?: AbortSignal) => request<Job>(of(id), { signal });

export const startFeed = (site: string, url: string) =>
  request<Job>(ofSite(site) + '/feed', { method: 'POST', body: { url } });

export async function startFile(site: string, file: File, address: string, upload: Upload): Promise<Job> {
  const body = new FormData();
  if (address.trim()) body.set('site_url', address.trim());
  body.set('file', file, file.name);
  const res = await sendForm(ofSite(site), body, { 'x-csrf-token': csrfFromCookie(document.cookie) }, upload);
  const answer: unknown = await res.json().catch(() => null);
  if (res.ok && isRecord(answer) && typeof answer.id === 'string') return answer as unknown as Job;
  const text = (key: string) => (isRecord(answer) && typeof answer[key] === 'string' ? answer[key] : '');
  throw new RequestError(text('message') || 'The file could not be sent. Please try again.', res.status, text('error'), text('field'));
}

export const getPlan = (id: string, signal?: AbortSignal) => request<Plan>(of(id) + '/plan', { signal });

export const choose = (id: string, choices: Choices, signal?: AbortSignal) =>
  request<Plan>(of(id) + '/choices', { method: 'PUT', body: choices, signal });

export const runJob = (id: string) => request<Job>(of(id) + '/run', { method: 'POST' });
export const cancelJob = (id: string) => request<Job>(of(id) + '/cancel', { method: 'POST' });
export const resumeJob = (id: string, skip_missing = false) =>
  request<Job>(of(id) + '/resume', { method: 'POST', body: { skip_missing } });

/** People have worked with what the import made, so it stays. */
export class UndoBlocked extends Error {
  constructor(message: string, readonly total: number, readonly blockers: Blocker[]) {
    super(message);
  }
}

export async function undoJob(id: string, headers?: Record<string, string>): Promise<Job> {
  const res = await fetch('/api/editor' + of(id) + '/undo', {
    method: 'POST',
    headers: { 'x-csrf-token': csrfFromCookie(document.cookie), ...headers },
  });
  const answer: unknown = await res.json().catch(() => null);
  if (res.ok) return answer as Job;
  const text = (key: string) => (isRecord(answer) && typeof answer[key] === 'string' ? answer[key] : '');
  if (isRecord(answer) && answer.error === 'undo_blocked') {
    throw new UndoBlocked(text('message'), Number(answer.total), answer.blockers as Blocker[]);
  }
  throw new RequestError(text('message') || 'This did not work. Please try again.', res.status, text('error'));
}
export const deleteJob = (id: string) => request<void>(of(id), { method: 'DELETE' });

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
