export interface AuditFilter {
  category: string;
  actor: string;
  text: string;
  /** Days as `YYYY-MM-DD` in local time. Both are included. */
  from: string;
  until: string;
}

export const NO_FILTER: AuditFilter = { category: '', actor: '', text: '', from: '', until: '' };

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
  change_keep: 'Draft edited',
  change_undo: 'Edit undone',
  form_cap_reached: 'Form is full',
  'approval.bypass': 'Approval skipped',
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
