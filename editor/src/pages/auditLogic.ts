export interface AuditFilter {
  category: string;
  actor: string;
  text: string;
  /** Days as `YYYY-MM-DD` in local time. Both are included. */
  from: string;
  until: string;
  /** Also show every single edit of a page draft. */
  edits: boolean;
}

export const NO_FILTER: AuditFilter = { category: '', actor: '', text: '', from: '', until: '', edits: false };

function dayStart(day: string, plus = 0): number | undefined {
  const [year, month, date] = day.split('-').map(Number);
  if (!year || !month || !date) return undefined;
  return new Date(year, month - 1, date + plus).getTime();
}

/** The query that the log and its CSV export share. */
export function auditQuery(filter: AuditFilter, before?: number): string {
  const query = new URLSearchParams();
  if (filter.category) query.set('category', filter.category);
  if (filter.actor) query.set('actor', filter.actor);
  if (filter.text.trim()) query.set('text', filter.text.trim());
  if (!filter.edits) query.set('edits', 'false');
  const from = dayStart(filter.from);
  // The end of the range is exclusive, so it is the next day's start.
  const until = dayStart(filter.until, 1);
  if (from !== undefined) query.set('from', String(from));
  if (until !== undefined) query.set('until', String(until));
  if (before !== undefined) query.set('before', String(before));
  const text = query.toString();
  return text && '?' + text;
}

const NAMES: Record<string, string> = {
  login: 'Signed in',
  login_failed: 'Sign-in failed',
  password_login: 'Signed in with a password',
  logout: 'Signed out',
  logout_others: 'Signed out other sessions',
  recovery_failed: 'Recovery failed',
  password_recovered: 'Password reset',
  reset_link_created: 'Reset link created',
  two_factor_on: 'Two-step sign-in turned on',
  two_factor_off: 'Two-step sign-in turned off',
  two_factor_codes: 'New recovery codes',
  two_factor_policy: 'Two-step sign-in requirement changed',
  bootstrap: 'First owner created',
  change_record: 'Draft edit received',
  change_keep: 'Draft edited',
  change_undo: 'Edit undone',
  form_cap_reached: 'Form is full',
  'approval.bypass': 'Approval skipped',
  'media.update': 'Image description changed',
  'page.approval.approve': 'Page approved',
  'page.approval.request_changes': 'Page changes requested',
  'page.approval.submit': 'Page sent for review',
  'page.approval.withdraw': 'Page review withdrawn',
  'page.create': 'Page created',
  'page.publish': 'Page published',
  'page.seo': 'Search settings changed',
  'page.trash': 'Page moved to trash',
  'page.unpublish': 'Page taken offline',
  'page.update': 'Page renamed or moved',
  'site.rename': 'Site renamed',
  'page.home': 'Home page changed',
  'site.settings': 'Site address or language changed',
};

/** `page.schedule.cancel` reads as `Page schedule cancel`. */
export function eventName(event: string): string {
  const known = NAMES[event];
  if (known) return known;
  const words = event.replace(/[._]/g, ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Names that the server gives to its records. They tell a reader nothing. */
const ID = /^(?:[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f]{64}|[0-9a-f-]{36})$/;
const ISO = /\b\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z/g;
const PAGE_FIELDS: Record<string, string> = { title: 'title', slug: 'address' };
const time = (at: number) => new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const upper = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** What the change was made to; empty when only the record's own id is known. */
export function subjectName(entry: { label: string | null; subject: string | null }): string {
  return entry.label ?? (entry.subject && !ID.test(entry.subject) ? entry.subject : '');
}

export interface AuditDetail {
  event: string;
  detail: string | null;
  /** One row can stand for the many saves of somebody at work. */
  edits?: number;
  since?: number | null;
}

/** The detail as a reader needs it. The export has every row as it was recorded. */
export function detailText({ event, detail, edits = 1, since }: AuditDetail): string {
  const text = detail?.trim() ?? '';
  if (edits > 1 && since) return `${edits} saves since ${time(since)}`;
  if (!text || ID.test(text)) return '';
  const both = /\bfrom (none|").* to (none|")/s.test(text);
  if (both) return upper(text);
  if (event === 'page.update') {
    return 'Changed: ' + text.split(', ').map((field) => PAGE_FIELDS[field] ?? field).join(', ');
  }
  // Rows from before both values were recorded name only the old one.
  if (event === 'site.settings' || event === 'site.rename') return 'Before: ' + text;
  if (event.startsWith('review.')) return eventName(text);
  if (event === 'approval.bypass') {
    return text.replace(/^([a-z]+\.[a-z._]+): /, (_, action: string) => eventName(action) + ': ');
  }
  const file = /^image\/(\w+)\S* (\d+)B \d+ variants$/.exec(text);
  if (file) return `${file[1]!.toUpperCase()}, ${Math.max(1, Math.round(Number(file[2]) / 1024))} KB`;
  // A role or a state on its own reads like a code in lower case.
  if (/^[a-z]+$/.test(text)) return upper(text);
  return text.replace(ISO, (at) => time(Date.parse(at)));
}
