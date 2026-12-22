/** What people did to a page, as the activity lists say it. */
const LABELS: Record<string, string> = {
  'page.create': 'created',
  'page.update': 'renamed',
  'page.publish': 'published',
  'page.unpublish': 'unpublished',
  'page.home': 'made the home page',
  'page.trash': 'moved to trash',
  'page.restore': 'restored',
  'page.delete': 'permanently deleted',
  'page.schedule': 'scheduled',
  'page.schedule.cancel': 'cancelled the schedule of',
  'page.approval.submit': 'sent for review',
  'page.approval.approve': 'approved',
  'page.approval.request_changes': 'requested changes to',
  'page.approval.withdraw': 'withdrew the review of',
  change_keep: 'edited',
  change_undo: 'undid an edit on',
  version_save: 'saved a version of',
  version_restore: 'restored a version of',
  version_delete: 'deleted a version of',
};
/** Things nobody did: the scheduler ran into them. */
const OWN: Record<string, string> = {
  'page.schedule.stale': 'stopped the schedule of',
  'page.schedule.failed': 'could not publish on schedule',
};

export function activityLine(action: string, actor: string | null): { who: string; what: string } {
  const own = OWN[action];
  if (own) return { who: 'Gesso', what: own };
  return { who: actor || 'Former member', what: LABELS[action] ?? 'updated' };
}
