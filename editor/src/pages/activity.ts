import { t } from '../words';

/** What people did to a page or an item, as the activity lists say it. */
const LABELS: Record<string, string> = {
  'page.create': t('pages.activity.created'),
  'item.update': t('pages.activity.edited'),
  'item.duplicate': t('pages.activity.duplicated'),
  'page.update': t('pages.activity.renamed'),
  'page.publish': t('pages.activity.published'),
  'page.unpublish': t('pages.activity.took_offline'),
  'page.put_back': t('pages.activity.put_the_old_version_back'),
  back_to_live: t('pages.activity.went_back_to_what_is'),
  'page.home': t('pages.activity.made_the_home_page'),
  'page.trash': t('pages.activity.moved_to_trash'),
  'page.restore': t('pages.activity.restored'),
  'page.delete': t('pages.activity.permanently_deleted'),
  'page.schedule': t('pages.activity.scheduled'),
  'page.schedule.cancel': t('pages.activity.cancelled_the_schedule_of'),
  'page.approval.submit': t('pages.activity.sent_for_review'),
  'page.approval.approve': t('pages.activity.approved'),
  'page.approval.request_changes': t('pages.activity.requested_changes_to'),
  'page.approval.withdraw': t('pages.activity.withdrew_the_review_of'),
  change_keep: t('pages.activity.edited'),
  change_undo: t('pages.activity.undid_an_edit_on'),
  version_save: t('pages.activity.kept_a_version_of'),
  version_restore: t('pages.activity.restored_a_version_of'),
  version_delete: t('pages.activity.deleted_a_version_of'),
};
/** Things nobody did: the scheduler ran into them. */
const OWN: Record<string, string> = {
  'page.schedule.stale': t('pages.activity.stopped_the_schedule_of'),
  'page.schedule.failed': t('pages.activity.could_not_publish_on_schedule'),
};

/** Where the editor opens it. A shared part is edited like a page. */
export const editorHref = (id: string, kind = 'page'): string => `?${kind === 'part' ? 'page' : kind}=` + encodeURIComponent(id);

/** What somebody did with a suggestion of an app, or of the AI in the editor. */
const SUGGESTION: Record<string, (app?: string | null) => string> = {
  keep: (app) => (app ? t('pages.activity.kept_a_suggestion_by', { app }) : t('pages.activity.kept_a_suggestion')),
  discard: (app) => (app ? t('pages.activity.discarded_a_suggestion_by', { app }) : t('pages.activity.discarded_a_suggestion')),
  undo: (app) => (app ? t('pages.activity.took_back_a_suggestion_by', { app }) : t('pages.activity.took_back_a_suggestion')),
};

export function activityLine(action: string, actor: string | null, kind = 'page', app?: string | null): { who: string; what: string } {
  const decided = action.startsWith('suggestion.') && SUGGESTION[action.slice(11)];
  if (decided) return { who: actor || t('pages.activity.former_member'), what: decided(app) };
  // Most things are said of an item as of a page.
  const shared = action.replace(/^(item|part)\./, 'page.');
  const of = (what: string) => (kind === 'part' ? t('pages.activity.the_shared_part', { what }) : what);
  const own = OWN[shared];
  if (own) return { who: t('pages.activity.gesso'), what: of(own) };
  return { who: actor || t('pages.activity.former_member'), what: of(LABELS[action] ?? LABELS[shared] ?? t('pages.activity.updated')) };
}
