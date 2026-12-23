import { readable } from '../ui/time';
import { KIND_OPTIONS, type Field } from './formFields';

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
}

export interface RequestView extends RequestSummary {
  /** Names exactly what is shown here; a decision sends it back. */
  digest: string;
  changes: { path: string; before: unknown; after: unknown }[];
  moreChanges: number;
  /** The target changed since, so it can no longer be approved. */
  outdated: boolean;
  canApprove: boolean;
  conflict: 'submitted' | 'permission' | null;
  canDecline: boolean;
  canWithdraw: boolean;
}

export const STATUS_LABELS: Record<RequestSummary['status'], string> = {
  pending: 'Waiting for approval',
  approved: 'Approved',
  declined: 'Declined',
  withdrawn: 'Withdrawn',
  stale: 'Out of date',
};

const ROWS: Record<string, string> = {
  '': 'Everything',
  title: 'Title',
  name: 'Name',
  slug: 'Address',
  status: 'Status',
  live: 'On the live site',
  publishedAt: 'Published',
  trashed: 'In the trash',
  homePage: 'Home page',
  open: 'Accepts responses',
  botCheck: 'Bot check',
  botCheckKey: 'Turnstile site key',
  responseLimit: 'Maximum submissions',
  allowedOrigins: 'Allowed origins',
  fields: 'Fields',
  items: 'Items',
  publishedItems: 'Published items',
  lastChange: 'Last change',
  usedIn: 'Used in',
};
const TIMES = ['publishedAt', 'lastChange'];

/** What a changed value is called on screen. The values of an item go by the key of their field. */
export function rowName(path: string): string {
  return Object.hasOwn(ROWS, path) ? ROWS[path] : path.replace(/^data\./, '');
}

/** A value as a reviewer reads it. */
export function shown(value: unknown, path = ''): string {
  if (value === null || value === undefined || (Array.isArray(value) && !value.length)) return 'nothing';
  if (value === '') return '(empty)';
  if (typeof value === 'boolean') return value ? 'yes' : 'no';
  if (typeof value === 'number' && TIMES.includes(path)) return readable(value);
  if (Array.isArray(value) && value.every((entry) => typeof entry === 'string')) return value.join(', ');
  if (path === 'fields' && Array.isArray(value)) return (value as Field[]).map(formField).join('\n');
  return typeof value === 'string' ? value : JSON.stringify(value);
}

function formField({ label, kind, required, options }: Field): string {
  const about = [KIND_OPTIONS.find((known) => known.value === kind)?.label ?? kind];
  if (options?.length) about.push(options.join(', '));
  if (required) about.push('required');
  return `${label} (${about.join('; ')})`;
}

/** Why this person can only look, or what will happen when they approve. */
export function requestHint(view: RequestView): string {
  if (view.status !== 'pending') return '';
  if (view.outdated) return 'What this would change is different now, so it cannot be approved. Ask for it to be sent again.';
  if (view.conflict === 'submitted') return 'You sent this request, so somebody else has to approve it.';
  if (view.conflict === 'permission') return 'Neither of you may make this change. An editor or owner has to approve it.';
  return view.canApprove ? 'Approving makes this change on the site at once.' : 'This request waits for somebody who can approve it.';
}
