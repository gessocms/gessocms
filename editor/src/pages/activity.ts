/** What people did to a page or an item, as the activity lists say it. */
const LABELS: Record<string, string> = {
  'page.create': 'created',
  'item.update': 'edited',
  'item.duplicate': 'duplicated',
  'page.update': 'renamed',
  'page.publish': 'published',
  'page.unpublish': 'took offline',
  'page.put_back': 'put the old version back online of',
  back_to_live: 'went back to what is live on',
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
  version_save: 'kept a version of',
  version_restore: 'restored a version of',
  version_delete: 'deleted a version of',
};
/** Things nobody did: the scheduler ran into them. */
const OWN: Record<string, string> = {
  'page.schedule.stale': 'stopped the schedule of',
  'page.schedule.failed': 'could not publish on schedule',
};

export function activityLine(action: string, actor: string | null): { who: string; what: string } {
  // Most things are said of an item as of a page.
  const shared = action.replace(/^item\./, 'page.');
  const own = OWN[shared];
  if (own) return { who: 'Gesso', what: own };
  return { who: actor || 'Former member', what: LABELS[action] ?? LABELS[shared] ?? 'updated' };
}
