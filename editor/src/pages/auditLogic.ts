export interface AuditFilter {
  category: string;
  actor: string;
  text: string;
  /** Days as `YYYY-MM-DD` in local time. Both are included. */
  from: string;
  until: string;
  /** Also show suggested changes and undone edits of page drafts. */
  steps: boolean;
}

export const NO_FILTER: AuditFilter = { category: '', actor: '', text: '', from: '', until: '', steps: false };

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
  if (!filter.steps) query.set('steps', 'false');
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
  logout_everywhere: 'Signed out everywhere',
  session_ended_by_owner: 'Sessions ended by an owner',
  session_lifetime: 'Length of sessions changed',
  login_new_browser: 'Signed in from a new browser',
  login_new_browser_answered: 'New browser answered for',
  sso_login: 'Signed in with the identity provider',
  sso_failed: 'Sign-in with the identity provider failed',
  sso_connected: 'Identity provider connected',
  sso_disconnected: 'Identity provider disconnected',
  sso_saved: 'Identity provider set up',
  sso_removed: 'Identity provider removed',
  sso_required: 'Identity provider required',
  sso_optional: 'Identity provider no longer required',
  sso_let_in: 'Removed person let in again',
  user_joined: 'Account made by the identity provider',
  recovery_failed: 'Recovery failed',
  password_recovered: 'Password reset',
  reset_link_created: 'Reset link created',
  reset_link_ended: 'Reset link ended',
  two_factor_on: 'Two-step sign-in turned on',
  two_factor_off: 'Two-step sign-in turned off',
  two_factor_codes: 'New recovery codes',
  two_factor_policy: 'Two-step sign-in requirement changed',
  bootstrap: 'First owner created',
  change_record: 'Draft edit received',
  change_keep: 'Draft edited',
  change_undo: 'Edit undone',
  form_cap_reached: 'Form is full',
  'appearance.follow_theme': 'Pages set to follow the theme',
  'approval.bypass': 'Approval skipped',
  'item.update': 'Item changed',
  'media.update': 'Image description changed',
  'page.approval.approve': 'Page approved',
  'page.approval.request_changes': 'Page changes requested',
  'page.approval.submit': 'Page sent for review',
  'page.approval.withdraw': 'Page review withdrawn',
  'page.schedule': 'Page scheduled',
  'page.schedule.failed': 'Scheduled publish failed',
  'page.schedule.stale': 'Scheduled publish stopped',
  'page.seo': 'Search settings changed',
  'page.trash': 'Page moved to trash',
  'page.unpublish': 'Page taken offline',
  'page.update': 'Page renamed or moved',
  'comment.delete': 'Comment of a guest deleted',
  'preview_link.create': 'Preview link made',
  'preview_link.delete': 'Preview link withdrawn',
  'review.approve': 'Change approved',
  'review.decline': 'Change declined',
  'review.submit': 'Change sent for review',
  'site.rename': 'Site renamed',
  'page.home': 'Home page changed',
  'site.metrics': 'Page view counting changed',
  'site.policy': 'Approval rule changed',
  'site.settings': 'Site address or language changed',
  'webhook.redeliver': 'Webhook sent again',
  'webhook.test': 'Webhook test sent',
  ai_prompt: 'AI asked',
  'connection.create': 'AI app or key connected',
  'connection.replace': 'AI app replaced',
  'connection.end': 'AI app or key disconnected',
  'connection.end_reuse': 'AI app disconnected, its token was used twice',
  'connection.limits': 'Limits for AI apps changed',
};
/** The last word of an event that has no name of its own. */
const DONE: Record<string, string> = {
  approve: 'approved', cancel: 'cancelled', close: 'closed', config: 'settings changed', configure: 'settings changed',
  create: 'created', decline: 'declined', delete: 'deleted', disable: 'turned off', download: 'downloaded',
  duplicate: 'duplicated', order: 'order changed',
  enable: 'turned on', expire: 'expired',
  export: 'exported', import: 'imported', install: 'installed', mail: 'mail settings changed', open: 'opened',
  publish: 'published', replace: 'replaced', restore: 'restored', run: 'started', save: 'saved', settings: 'settings changed',
  submit: 'sent for review', success: 'finished', uninstall: 'removed', update: 'changed', upload: 'uploaded', withdraw: 'withdrawn',
};

/** `page.schedule.cancel` reads as `Page schedule cancelled`. */
export function eventName(event: string): string {
  const known = NAMES[event] ?? NAMES[event.replace(/^item/, 'page')]?.replace('Page', 'Item');
  if (known) return known;
  const words = event.split(/[._]/);
  const last = words.pop()!;
  const text = [...words, words.length ? DONE[last] ?? last : last].join(' ');
  return upper(text).replace(/^Ai\b/, 'AI');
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
  // What strangers try is not somebody at work.
  if (edits > 1 && since && event.endsWith('_failed')) return `${upper(text)}, ${edits} times since ${time(since)}`;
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
  if (/^[a-z]+$/.test(text)) return event.startsWith('ai_') ? upper(text).replace(/ai$/, 'AI') : upper(text);
  return text.replace(ISO, (at) => time(Date.parse(at)));
}
