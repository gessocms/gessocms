import { readable } from '../ui/time';
import { t } from '../words';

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
  login: t('pages.auditLogic.signed_in'),
  login_failed: t('pages.auditLogic.sign_in_failed'),
  password_login: t('pages.auditLogic.signed_in_with_a_password'),
  logout: t('pages.auditLogic.signed_out'),
  logout_others: t('pages.auditLogic.signed_out_other_sessions'),
  logout_everywhere: t('pages.auditLogic.signed_out_everywhere'),
  session_ended_by_owner: t('pages.auditLogic.sessions_ended_by_an_owner'),
  session_lifetime: t('pages.auditLogic.length_of_sessions_changed'),
  login_new_browser: t('pages.auditLogic.signed_in_from_a_new'),
  login_new_browser_answered: t('pages.auditLogic.new_browser_answered_for'),
  sso_login: t('pages.auditLogic.signed_in_with_the_identity'),
  sso_failed: t('pages.auditLogic.sign_in_with_the_identity'),
  sso_connected: t('pages.auditLogic.identity_provider_connected'),
  sso_disconnected: t('pages.auditLogic.identity_provider_disconnected'),
  sso_saved: t('pages.auditLogic.identity_provider_set_up'),
  sso_removed: t('pages.auditLogic.identity_provider_removed'),
  sso_required: t('pages.auditLogic.identity_provider_required'),
  sso_optional: t('pages.auditLogic.identity_provider_no_longer_required'),
  sso_let_in: t('pages.auditLogic.removed_person_let_in_again'),
  user_joined: t('pages.auditLogic.account_made_by_the_identity'),
  recovery_failed: t('pages.auditLogic.recovery_failed'),
  password_recovered: t('pages.auditLogic.password_reset'),
  reset_link_created: t('pages.auditLogic.reset_link_created'),
  reset_link_ended: t('pages.auditLogic.reset_link_ended'),
  two_factor_on: t('pages.auditLogic.two_step_sign_in_turned'),
  two_factor_off: t('pages.auditLogic.two_step_sign_in_turned_2'),
  two_factor_codes: t('pages.auditLogic.new_recovery_codes'),
  two_factor_policy: t('pages.auditLogic.two_step_sign_in_requirement'),
  bootstrap: t('pages.auditLogic.first_owner_created'),
  change_record: t('pages.auditLogic.draft_edit_received'),
  change_keep: t('pages.auditLogic.draft_edited'),
  change_undo: t('pages.auditLogic.edit_undone'),
  back_to_live: t('pages.auditLogic.draft_set_back_to_what'),
  role_changed: t('pages.auditLogic.access_changed'),
  form_cap_reached: t('pages.auditLogic.form_is_full'),
  'appearance.follow_theme': t('pages.auditLogic.pages_set_to_follow_the'),
  'approval.bypass': t('pages.auditLogic.approval_skipped'),
  'item.update': t('pages.auditLogic.item_changed'),
  'media.update': t('pages.auditLogic.image_description_changed'),
  'page.approval.approve': t('pages.auditLogic.page_approved'),
  'page.approval.request_changes': t('pages.auditLogic.page_changes_requested'),
  'page.approval.submit': t('pages.auditLogic.page_sent_for_review'),
  'page.approval.withdraw': t('pages.auditLogic.page_review_withdrawn'),
  'page.schedule': t('pages.auditLogic.page_scheduled'),
  'page.schedule.failed': t('pages.auditLogic.scheduled_publish_failed'),
  'page.schedule.stale': t('pages.auditLogic.scheduled_publish_stopped'),
  'page.seo': t('pages.auditLogic.search_settings_changed'),
  'page.trash': t('pages.auditLogic.page_moved_to_trash'),
  'page.unpublish': t('pages.auditLogic.page_taken_offline'),
  'page.update': t('pages.auditLogic.page_renamed_or_moved'),
  'comment.delete': t('pages.auditLogic.comment_of_a_guest_deleted'),
  'preview_link.create': t('pages.auditLogic.preview_link_made'),
  'preview_link.delete': t('pages.auditLogic.preview_link_withdrawn'),
  'review.approve': t('pages.auditLogic.change_approved'),
  'review.decline': t('pages.auditLogic.change_declined'),
  'review.submit': t('pages.auditLogic.change_sent_for_review'),
  'site.rename': t('pages.auditLogic.site_renamed'),
  'page.home': t('pages.auditLogic.home_page_changed'),
  'page.put_back': t('pages.auditLogic.page_put_back_to_the'),
  'site.metrics': t('pages.auditLogic.page_view_counting_changed'),
  'site.policy': t('pages.auditLogic.approval_rule_changed'),
  'site.facts': t('pages.auditLogic.details_put_in'),
  'site.facts.undo': t('pages.auditLogic.details_taken_out'),
  'site.settings': t('pages.auditLogic.site_address_language_or_time'),
  'webhook.redeliver': t('pages.auditLogic.webhook_sent_again'),
  'webhook.test': t('pages.auditLogic.webhook_test_sent'),
  ai_prompt: t('pages.auditLogic.ai_asked'),
  'connection.create': t('pages.auditLogic.ai_app_or_key_connected'),
  'connection.replace': t('pages.auditLogic.ai_app_replaced'),
  'connection.end': t('pages.auditLogic.ai_app_or_key_disconnected'),
  'connection.end_reuse': t('pages.auditLogic.ai_app_disconnected_its_token'),
  'connection.limits': t('pages.auditLogic.limits_for_ai_apps_changed'),
};
/** The last word of an event that has no name of its own. */
const DONE: Record<string, string> = {
  approve: t('pages.auditLogic.done_approved'), cancel: t('pages.auditLogic.done_cancelled'), close: t('pages.auditLogic.done_closed'), config: t('pages.auditLogic.settings_changed'), configure: t('pages.auditLogic.settings_changed'),
  create: t('pages.auditLogic.done_created'), decline: t('pages.auditLogic.done_declined'), delete: t('pages.auditLogic.done_deleted'), disable: t('pages.auditLogic.turned_off'), download: t('pages.auditLogic.done_downloaded'),
  duplicate: t('pages.auditLogic.done_duplicated'), order: t('pages.auditLogic.order_changed'),
  enable: t('pages.auditLogic.turned_on'), expire: t('pages.auditLogic.done_expired'),
  export: t('pages.auditLogic.done_exported'), import: t('pages.auditLogic.done_imported'), install: t('pages.auditLogic.done_installed'), mail: t('pages.auditLogic.mail_settings_changed'), open: t('pages.auditLogic.done_opened'),
  publish: t('pages.auditLogic.done_published'), replace: t('pages.auditLogic.done_replaced'), restore: t('pages.auditLogic.done_restored'), run: t('pages.auditLogic.done_started'), save: t('pages.auditLogic.done_saved'), settings: t('pages.auditLogic.settings_changed'),
  submit: t('pages.auditLogic.sent_for_review'), success: t('pages.auditLogic.done_finished'), uninstall: t('pages.auditLogic.done_removed'), update: t('pages.auditLogic.done_changed'), upload: t('pages.auditLogic.done_uploaded'), withdraw: t('pages.auditLogic.done_withdrawn'),
};

/** `page.schedule.cancel` reads as `Page schedule cancelled`. */
export function eventName(event: string): string {
  const known = NAMES[event] ?? NAMES[event.replace(/^item/, 'page')]?.replace(t('pages.auditLogic.page'), t('pages.auditLogic.item'));
  if (known) return known;
  const words = event.split(/[._]/);
  const last = words.pop()!;
  const text = [...words, words.length ? DONE[last] ?? last : last].join(' ');
  return upper(text).replace(/^Ai\b/, 'AI');
}

/** Names that the server gives to its records. They tell a reader nothing. */
const ID = /^(?:[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f]{64}|[0-9a-f-]{36})$/;
const ISO = /\b\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z/g;
const PAGE_FIELDS: Record<string, string> = { title: t('pages.auditLogic.field_title'), slug: t('canvas.names.address') };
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
  if (edits > 1 && since && event.endsWith('_failed')) return t('pages.auditLogic.times_since', { text: upper(text), edits, since: readable(since) });
  if (edits > 1 && since) return t('pages.auditLogic.saves_since', { edits, since: readable(since) });
  if (!text || ID.test(text)) return '';
  const both = /\bfrom (none|").* to (none|")/s.test(text);
  if (both) return upper(text);
  if (event === 'page.update') {
    return t('pages.auditLogic.changed', { fields: text.split(', ').map((field) => PAGE_FIELDS[field] ?? field).join(', ') });
  }
  // Rows from before both values were recorded name only the old one.
  if (event === 'site.settings' || event === 'site.rename') return t('pages.auditLogic.before', { text });
  if (event.startsWith('review.')) return eventName(text);
  if (event === 'approval.bypass') {
    return text.replace(/^([a-z]+\.[a-z._]+): /, (_, action: string) => eventName(action) + ': ');
  }
  const file = /^image\/(\w+)\S* (\d+)B \d+ variants$/.exec(text);
  if (file) return `${file[1]!.toUpperCase()}, ${Math.max(1, Math.round(Number(file[2]) / 1024))} KB`;
  // A role or a state on its own reads like a code in lower case.
  if (/^[a-z]+$/.test(text)) return event.startsWith('ai_') ? upper(text).replace(/ai$/, 'AI') : upper(text);
  return text.replace(ISO, (at) => readable(Date.parse(at)));
}
