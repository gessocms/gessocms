import { readable } from '../ui/time';
import type { Others } from '../publish/checks';
import type { Person } from '../publish/Ask';
import type { Shown } from '../ui/Frames';
import type { Look, NewChange, Where } from '../locations/model';
import { collectionUrl, itemUrl, type Field as OfList } from '../collections/model';
import { KIND_OPTIONS, type Field } from './formFields';
import { t } from '../words';

/** A change without a draft that waits, or waited, for an approval. */
export interface RequestSummary {
  id: string;
  siteId: string;
  kind: string;
  targetId: string;
  title: string;
  status: 'pending' | 'approved' | 'declined' | 'withdrawn' | 'stale';
  message: string;
  note: string;
  requestedBy: string | null;
  requestedAt: number;
  reviewedBy: string | null;
  reviewedAt: number | null;
  /** The day it is needed by. */
  dueOn?: string | null;
  /** Whoever asked for it still has to say what becomes of it. */
  cameBack?: boolean;
}

/** What whoever sent it was shown, besides the differences. */
export interface Seen extends Partial<Look> {
  frames?: Shown[];
  /** Of a change for many locations. */
  change?: { act: NewChange['act']; where: ToWhom; few: string[] | null; from: string | null; until: string | null };
  field?: OfList | null;
  /** The service whose price it is. */
  entry?: string | null;
}

/** Which locations, by name. */
export interface ToWhom { how: Where['how']; names: string[] }

export interface RequestView extends RequestSummary {
  /** Names exactly what is shown here; a decision sends it back. */
  digest: string;
  changes: { path: string; before: unknown; after: unknown }[];
  moreChanges: number;
  /** Text by others that goes online with it, though whoever asks did not write it. */
  waiting: Others[];
  /** Text by others that waits in the draft, where the request writes something else. */
  replaces: { path: string; text: unknown; by: Others[] }[];
  /** The target changed since, so it can no longer be approved. */
  outdated: boolean;
  canApprove: boolean;
  conflict: 'submitted' | 'permission' | 'design' | null;
  canDecline: boolean;
  canWithdraw: boolean;
  /** Whom somebody asked. Nobody means everybody who may approve. */
  asked?: Person[];
  look?: Seen | null;
  /** What was sent, for whoever sent it. */
  change?: unknown;
}

export const STATUS_LABELS: Record<RequestSummary['status'], string> = {
  pending: t('pages.requestLogic.waiting_for_approval'),
  approved: t('pages.requestLogic.approved'),
  declined: t('pages.review.state.changes_requested'),
  withdrawn: t('pages.requestLogic.withdrawn'),
  stale: t('pages.requestLogic.out_of_date'),
};

const ROWS: Record<string, string> = {
  '': t('pages.requestLogic.everything'),
  title: t('pages.requestLogic.title'),
  name: t('pages.requestLogic.name'),
  slug: t('pages.requestLogic.address'),
  status: t('pages.requestLogic.status'),
  live: t('pages.requestLogic.on_the_live_site'),
  publishedAt: t('pages.requestLogic.published'),
  planned: t('pages.requestLogic.planned_for'),
  trashed: t('pages.requestLogic.in_the_trash'),
  homePage: t('pages.requestLogic.home_page'),
  open: t('pages.requestLogic.accepts_responses'),
  botCheck: t('pages.requestLogic.bot_check'),
  botCheckKey: t('pages.requestLogic.turnstile_site_key'),
  responseLimit: t('pages.requestLogic.maximum_submissions'),
  allowedOrigins: t('pages.requestLogic.allowed_origins'),
  fields: t('pages.requestLogic.fields'),
  items: t('pages.requestLogic.items'),
  publishedItems: t('pages.requestLogic.published_items'),
  lastChange: t('pages.requestLogic.last_change'),
  usedIn: t('pages.requestLogic.used_in'),
};
const TIMES = ['publishedAt', 'lastChange'];

/** What a changed value is called on screen. The values of an item go by the key of their field. */
export function rowName(path: string): string {
  return Object.hasOwn(ROWS, path) ? ROWS[path] : path.replace(/^data\./, '');
}

/** A value as a reviewer reads it. */
export function shown(value: unknown, path = ''): string {
  if (value === null || value === undefined || (Array.isArray(value) && !value.length)) return t('pages.requestLogic.nothing');
  if (value === '') return t('pages.requestLogic.empty');
  if (typeof value === 'boolean') return value ? t('pages.requestLogic.yes') : t('pages.requestLogic.no');
  if (typeof value === 'string' && path === 'planned') return readable(Date.parse(value));
  if (typeof value === 'number' && TIMES.includes(path)) return readable(value);
  if (Array.isArray(value) && value.every((entry) => typeof entry === 'string')) return value.join(', ');
  if (path === 'fields' && Array.isArray(value)) return (value as Field[]).map(formField).join('\n');
  return typeof value === 'string' ? value : JSON.stringify(value);
}

function formField({ label, kind, required, options }: Field): string {
  const about = [KIND_OPTIONS.find((known) => known.value === kind)?.label ?? kind];
  if (options?.length) about.push(options.join(', '));
  if (required) about.push(t('pages.requestLogic.required'));
  return `${label} (${about.join('; ')})`;
}

/** Why this person can only look, or what will happen when they approve. */
export function requestHint(view: RequestView): string {
  if (view.status !== 'pending') return '';
  if (view.outdated) return t('pages.requestLogic.what_this_would_change_is');
  if (view.conflict === 'submitted') return t('pages.requestLogic.you_sent_this_request_so');
  if (view.conflict === 'design') return t('pages.requestLogic.neither_of_you_may_design');
  if (view.conflict === 'permission') return t('pages.requestLogic.neither_of_you_may_make');
  return view.canApprove ? t('pages.requestLogic.approving_makes_this_change_on') : t('pages.requestLogic.this_request_waits_for_somebody');
}
